//! An automatically matched loan in a composition with explicit named fields.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __collect_declarations, __migration_composition, __migration_export_shares, __migration_lend,
    __private::calls::StillClock,
    call::{BindLoan, ContextOf, NoNeeds, RootMut},
    component::{ArgsOf, Build, Component, Part, PartList},
    driver::{Driver, OperationView, ScopedNeed, ScopedOperation},
    export_needs,
    id::Numbered,
    need::{Mut, Pos, View},
    nitori_hetero::{List, list},
    react::{NodeStarted, Reaction, ReactsTo},
    structure::{KeyAddress, NodeKind, Share},
};

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Legacy;

#[__migration_export_shares]
impl<L> Part<L> for Legacy {
    type Args = ();
    type Shares =
        List![Share<Root, List![Meter], List![], List![ReactsTo<NodeStarted<Root>, Start>]>];
}

#[derive(Numbered)]
struct Meter(u8);

impl<L: PartList<L>> Build<Legacy, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}

impl<L: PartList<L>> Component<Legacy, L, Root> for Meter {}

struct Start;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Start {
    type Needs = Mut<Meter>;

    fn run<P: Pos>(meter: View<'_, Self::Needs, P>, _: ()) {
        meter.0 += 1;
    }
}

struct Migrating;
struct StartBinding;

macro_rules! legacy {
    ([$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [meter: Meter] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [MeterPlan] [MeterLoan] owner [Legacy] state [Meter]
                on [Root] from [RootView<'a>] {
                    lend MeterFields { mut meter: Meter }
                }
            call [StartBinding] needs [<Start as Reaction<NodeStarted<Root>>>::Needs] on [Root] {
                |root, at, context, f| {
                    let view = <Migrating as OperationView<Root>>::view(root, at, context)?;
                    Some(__collect_declarations! {
                        [__migration_lend] [[Root] [view] [f] [] [Legacy: [Root: [meter]]] [] [Start]] [];
                        [__nitori_Reaction_Start] [__nitori_migration_shares_Legacy]
                    })
                }
            }
            scoped [ReadMeter] [&'a Meter] on [Root] {
                |root, at, context| {
                    let view = <Migrating as OperationView<Root>>::view(root, at, context)?;
                    Some(view.meter)
                }
            }
            lifecycle started [Started] [StartedLoan] on [Root] from_scoped {
                [Start] with [StartBinding]
            }
        ] }
    };
}

__migration_composition! {
    impl for Migrating: Root, List![Legacy], StillClock, u8;
    root_view RootView, RootWakers from RootStorage { [legacy]() }
    operations Operations { [legacy]() }
    component_rows Rows { RootStorage for [Root] { [legacy]() } }
    kind_tables Pack, Tables {
        root: Root [Started, ()] handler [NoNeeds] components [MeterPlan],
    }
}

fn check_bridge<P>()
where
    P: ScopedOperation<Migrating, Root>
        + BindLoan<Migrating, Root, ScopedNeed<Migrating, Root, P>>
        + 'static,
{
}

#[test]
fn an_exported_need_uses_the_legacy_storage_row() {
    check_bridge::<Started>();

    let mut driver = Driver::<Migrating>::new(StillClock, (), list![()], 0);
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| view.meter.0),
        Ok(Some(1))
    );
}

struct ReadMeterManually;

impl ScopedOperation<Migrating, Root> for ReadMeterManually {
    type View<'a> = &'a Meter;

    fn lend<R>(
        root: RootMut<'_, Migrating>,
        at: &KeyAddress<Root, Root>,
        context: &mut ContextOf<Migrating>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        let view = <Migrating as OperationView<Root>>::view(root, at, context)?;
        Some(f(view.meter))
    }
}

#[test]
fn legacy_scoped_projection_binds_through_the_bridge() {
    check_bridge::<ReadMeter>();
    let mut driver = Driver::<Migrating>::new(StillClock, (), list![()], 0);
    assert_eq!(
        driver.run_scoped::<Root, ReadMeter, _>(&KeyAddress::here(), |meter| meter.0),
        Ok(Some(1)),
    );
}

#[test]
fn handwritten_scoped_operation_binds_through_the_bridge() {
    check_bridge::<ReadMeterManually>();
    let mut driver = Driver::<Migrating>::new(StillClock, (), list![()], 0);
    assert_eq!(
        driver.run_scoped::<Root, ReadMeterManually, _>(&KeyAddress::here(), |meter| meter.0),
        Ok(Some(1)),
    );
}

mod tree {
    use core::{
        future::Future,
        pin::Pin,
        task::{Context, Waker},
    };

    use nitori_call::{LentAccess, call};
    use nitori_driver::{
        __migration_bind_loan,
        call::{CallFamily, CallKind, Composition, Declared, LoanNeeds},
        need::{At, EachChild, Fire, Members, OwnKey, Ref, SequentialNeeds, Under},
        nitori_hetero::list_pat,
        react::ReactionPoint,
        request::{HandleRequest, NodeRequest, UndeliveredReason},
        structure::SlotVec,
    };

    use super::*;

    #[derive(Numbered)]
    struct Conn;
    impl NodeKind for Conn {
        type Children = List![SlotVec<u32, Path>];
        type Request = u32;
        type Handler = AddPath;
    }

    #[derive(Numbered)]
    struct Path;
    impl NodeKind for Path {
        type Children = List![SlotVec<u32, Link>];
        type Request = (u32, u32);
        type Handler = AddLink;
    }

    #[derive(Numbered)]
    struct Link;
    impl NodeKind for Link {
        type Children = List![];
        type Start = u32;
    }

    struct AddPath;
    impl HandleRequest<Conn, ()> for AddPath {
        type Needs = List![];

        fn handle<P: nitori_driver::driver::HandlerFor<Conn, Self, ()>>(
            mut edit: nitori_driver::driver::Edit<'_, Conn, P>,
            key: u32,
        ) {
            edit.add::<Path, _>(key, ()).unwrap();
        }

        fn undelivered<R: NodeKind>(_: NodeRequest<R, Conn>, _: UndeliveredReason) {}
    }

    struct AddLink;
    impl HandleRequest<Path, ()> for AddLink {
        type Needs = List![];

        fn handle<P: nitori_driver::driver::HandlerFor<Path, Self, ()>>(
            mut edit: nitori_driver::driver::Edit<'_, Path, P>,
            (key, value): (u32, u32),
        ) {
            edit.add::<Link, _>(key, value).unwrap();
        }

        fn undelivered<R: NodeKind>(_: NodeRequest<R, Path>, _: UndeliveredReason) {}
    }

    // The old request handlers still have explicit flat bindings.
    __migration_bind_loan! {
        impl for Q;
        [Conn] [AddPath] [List![]] {
            |root, at, context, f| {
                let _ = <Q as OperationView<Conn>>::view(root, at, context)?;
                Some(f(list![]))
            }
        }
    }

    __migration_bind_loan! {
        impl for Q;
        [Path] [AddLink] [List![]] {
            |root, at, context, f| {
                let _ = <Q as OperationView<Path>>::view(root, at, context)?;
                Some(f(list![]))
            }
        }
    }

    #[derive(Numbered)]
    struct OldPart;
    impl<L> Part<L> for OldPart {
        type Args = ();
        type Shares = List![
            Share<Conn, List![RootMark, Report]>,
            Share<Path, List![PathMark], List![ChangeLinks]>,
            Share<Link, List![LinkValue], List![], List![ReactsTo<Changed, RecordChange>]>,
        ];
    }

    macro_rules! old_field {
        ($ty:ident on $kind:ident, $start:ty, $make:expr) => {
            #[derive(Numbered)]
            struct $ty(u32);
            impl<L: PartList<L>> Build<OldPart, L, $kind> for $ty {
                fn build<P: Pos>(
                    start: &mut $start,
                    _: &(),
                    _: &ArgsOf<L>,
                    _: View<'_, Self::BuildNeeds, P>,
                ) -> Self {
                    Self(($make)(start))
                }
            }
            impl<L: PartList<L>> Component<OldPart, L, $kind> for $ty {}
        };
    }
    old_field!(RootMark on Conn, (), |_| 10);
    old_field!(Report on Conn, (), |_| 0);
    old_field!(PathMark on Path, (), |_| 0);
    old_field!(LinkValue on Link, u32, |start: &mut u32| *start);

    #[derive(Numbered)]
    struct Changed;
    impl ReactionPoint for Changed {
        type Payload<'a> = ();
    }

    struct RecordChange;
    #[export_needs]
    impl Reaction<Changed> for RecordChange {
        type Needs = List![Ref<LinkValue>, Mut<Report>];

        fn run<P: Pos>(list_pat![link, report]: View<'_, Self::Needs, P>, _: ()) {
            report.0 += link.0;
        }
    }

    struct TreeBinding;

    #[export_needs]
    impl<Q: Composition> CallKind<Q, Path> for ChangeLinks {
        type Needs = SequentialNeeds<
            List![
                Under<PathMark, Ref<LinkValue>>,
                EachChild<PathMark, LinkValue, SequentialNeeds<List![
                    OwnKey<u32>, At<RootMark, Ref<RootMark>>, Mut<LinkValue>, Fire<Changed>
                ]>>,
            ],
        >;
        type Plan = Declared<TreeBinding>;
        type Op = Self;

        fn start(_: &mut ()) -> Self {
            Self::new()
        }
    }

    #[call]
    async fn change_links<W: CallFamily<C = ChangeLinks, K = Path>>(
        host: &mut impl LentAccess<Family = W>,
    ) {
        host.with(|mut view| {
            let (count, branches) = view.needs().reborrow().next(|links| links.len());
            assert_eq!(count, 2);
            branches.next(|mut children| {
                children.for_each_mut(|_, child| {
                    let (key, child) = child.next(|key| key);
                    if key == 7 {
                        let (increment, child) = child.next(|root| root.0);
                        let (_, child) = child.next(|link| link.0 += increment);
                        child.next(|mut firing| firing.fire(()));
                    }
                });
            });
        });
    }

    struct Q;

    macro_rules! rows {
        ([$($callback:tt)+] ($($state:tt)*) (root)) => {
            $($callback)+! { $($state)* => [root_mark: RootMark, report: Report] }
        };
        ([$($callback:tt)+] ($($state:tt)*) (path)) => {
            $($callback)+! { $($state)* => [path_mark: PathMark] }
        };
        ([$($callback:tt)+] ($($state:tt)*) (link)) => {
            $($callback)+! { $($state)* => [link_value: LinkValue] }
        };
        (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! { $($state)* => [
                component [RootPlan] [RootLoan] owner [OldPart] state [RootMark]
                    on [Conn] from [ConnView<'a>] {
                        lend RootFields { mut root_mark: RootMark }
                    }
                component [ReportPlan] [ReportLoan] owner [OldPart] state [Report]
                    on [Conn] from [ConnView<'a>] {
                        lend ReportFields { mut report: Report }
                    }
                build child [NewPath] on [Path] {
                    |_root, _at, _start, _args, _context| { Some(PathStorage::from_fields(PathMark(0))) }
                }
                build child [NewLink] on [Link] {
                    |_root, _at, start, _args, _context| { Some(LinkStorage::from_fields(LinkValue(*start))) }
                }
                component [PathPlan] [PathLoan] owner [OldPart] state [PathMark]
                    on [Path] from [PathView<'a>] {
                        lend PathFields { mut path_mark: PathMark }
                    }
                children paths [PathsPlan] [Paths] on [Conn] via []
                    children [Path, u32] [PathsLoan] {}
                children edit_links [EditLinksPlan] [Links] on [Path] via [[Conn => Path]]
                    children [Link, u32] [LinksLoan] {
                        read ReadLink { ref link_value: LinkValue }
                        update UpdateLink { mut link_value: LinkValue }
                    }
                component [LinkPlan] [LinkLoan] owner [OldPart] state [LinkValue]
                    on [Link] from [LinkView<'a>] {
                        lend LinkFields { mut link_value: LinkValue }
                    }
            ] }
        };
    }

    __migration_composition! {
        impl for Q: Conn, List![OldPart], StillClock, ();
        root_view ConnView, ConnWakers from ConnStorage { [rows](root) }
        operations Operations { [rows]() }
        node_views {
            PathView, PathWakers for [Path] from PathStorage key [u32]
                via [[Conn => Path; ConnView]] { [rows](path) }
            LinkView, LinkWakers for [Link] from LinkStorage key [u32]
                via [[Conn => Path; ConnView] [Path => Link; PathView]] { [rows](link) }
        }
        component_rows Rows {
            ConnStorage for [Conn] { [rows](root) }
            PathStorage for [Path] { [rows](path) }
            LinkStorage for [Link] { [rows](link) }
        }
        kind_tables LegacyTreePack, LegacyTreeTables {
            root: Conn [(), ()] handler [AddPath] components [RootPlan, ReportPlan],
            path: Path [(), ()] handler [AddLink] components [PathPlan] build [NewPath],
            link: Link [(), ()] handler [NoNeeds] components [LinkPlan] build [NewLink],
        }
    }

    __migration_lend! {
        tree {
            [TreeBinding] on [Path] call [ChangeLinks];
            layout {
                impl for Q: Conn, StillClock, ();
                parts [OldPart];
                views {
                    ConnView for Conn;
                    PathView for Path under Conn key u32;
                    LinkView for Link under Path key u32;
                }
                locators { [RootMark] on [Conn] => |_, _| KeyAddress::here(); }
            }
            fields [OldPart: [
                Conn: [root_mark: RootMark, report: Report],
                Path: [path_mark: PathMark],
                Link: [link_value: LinkValue],
            ]];
            reactions [OldPart: [Link: [Changed => RecordChange]]];
        }
    }

    fn tree_with_links() -> (Driver<Q>, KeyAddress<Conn, Path>) {
        let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
        let root = KeyAddress::here();
        let path = KeyAddress::<Conn, Conn>::child::<Path, _>(1);
        assert_eq!(
            driver.operate(&root, |view| view
                .requests
                .push(NodeRequest::new(KeyAddress::here(), 1))),
            Ok(Some(()))
        );
        assert_eq!(
            driver.operate(&path, |view| {
                view.requests.push(NodeRequest::new(path.clone(), (8, 4)));
                view.requests.push(NodeRequest::new(path.clone(), (7, 2)));
            }),
            Ok(Some(()))
        );
        (driver, path)
    }

    #[test]
    fn a_migrated_call_borrows_and_fires_on_an_old_named_tree() {
        let (mut driver, path) = tree_with_links();
        assert_eq!(driver.operate(&path, |view| view.path_mark.0), Ok(Some(0)));
        assert!(
            Pin::new(&mut driver)
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(
            driver.operate(&KeyAddress::here(), |view| view.report.0),
            Ok(Some(12))
        );
        for (key, expected) in [(7, 12), (8, 4)] {
            let at = KeyAddress::<Conn, Conn>::below::<Path, _, Link>(
                1,
                KeyAddress::<Path, Path>::child::<Link, _>(key),
            );
            assert_eq!(
                driver.operate(&at, |view| view.link_value.0),
                Ok(Some(expected))
            );
        }
    }

    #[test]
    fn old_children_lists_and_borrows_members_in_storage_order() {
        let (mut driver, path) = tree_with_links();
        assert_eq!(
            driver.operate_named().paths(&KeyAddress::here(), |paths| {
                paths.keys().copied().collect::<Vec<_>>()
            }),
            Ok(Some(vec![1])),
        );
        assert_eq!(
            driver.operate_named().edit_links(&path, |mut links| {
                let keys = links.keys().copied().collect::<Vec<_>>();
                let mut values = Vec::new();
                links.for_each_mut(|&key, mut loan| {
                    let before = loan.read().link_value.0;
                    loan.update().link_value.0 += key;
                    values.push((key, before, loan.read().link_value.0));
                });
                (keys, values)
            }),
            Ok(Some((vec![8, 7], vec![(8, 4, 12), (7, 2, 9)]))),
        );
        let updated = KeyAddress::<Conn, Conn>::below::<Path, _, Link>(
            1,
            KeyAddress::<Path, Path>::child::<Link, _>(7),
        );
        assert_eq!(
            driver.operate(&updated, |view| view.link_value.0),
            Ok(Some(9))
        );
    }
}
