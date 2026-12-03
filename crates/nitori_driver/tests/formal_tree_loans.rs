//! Generated startup reactions, tree call loans, and ordered child loans.
#![feature(impl_trait_in_assoc_type)]

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};

use nitori_call::{LentAccess, call};
use nitori_driver::{
    __private::calls::StillClock,
    call::{CallFamily, CallKind, Composition, ContextOf, Declared, LoanNeeds, RootMut},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, OperationView, ScopedOperation, ViewField},
    export_needs,
    id::Numbered,
    need::{At, EachChild, Fire, Members, Mut, OwnKey, Pos, Ref, SequentialNeeds, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{NodeStarted, Reaction, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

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
#[export_needs]
impl HandleRequest<Conn, ()> for AddPath {
    type Needs = List![];

    fn handle<P: HandlerFor<Conn, Self, ()>>(mut edit: Edit<'_, Conn, P>, key: u32) {
        edit.add::<Path, _>(key, ()).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Conn>, _: UndeliveredReason) {}
}

struct AddLink;
#[export_needs]
impl HandleRequest<Path, ()> for AddLink {
    type Needs = List![];

    fn handle<P: HandlerFor<Path, Self, ()>>(
        mut edit: Edit<'_, Path, P>,
        (key, value): (u32, u32),
    ) {
        edit.add::<Link, _>(key, value).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Path>, _: UndeliveredReason) {}
}

macro_rules! field {
    ($field:ident on $kind:ident, $start:ty, $initial:expr) => {
        #[derive(Numbered)]
        struct $field(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $field {
            fn build<P: Pos>(
                start: &mut $start,
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(($initial)(start))
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $field {}
    };
}

field!(RootMark on Conn, (), |_| 9);
field!(Report on Conn, (), |_| 0);
field!(PathMark on Path, (), |_| 0);
field!(LinkValue on Link, u32, |value: &mut u32| *value);

struct Start;
#[export_needs]
impl Reaction<NodeStarted<Conn>> for Start {
    type Needs = At<RootMark, Mut<RootMark>>;

    fn run<P: Pos>(mark: View<'_, Self::Needs, P>, _: ()) {
        mark.0 += 1;
    }
}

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

#[export_needs]
impl<Q: Composition> CallKind<Q, Path> for ChangeLinks {
    type Needs = SequentialNeeds<
        List![
            Under<PathMark, Ref<LinkValue>>,
            EachChild<
                PathMark,
                LinkValue,
                SequentialNeeds<List![OwnKey<u32>, At<RootMark, Ref<RootMark>>, Mut<LinkValue>, Fire<Changed>]>,
            >,
        ],
    >;
    type Plan = Declared<Self>;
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

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Conn: [RootMark, Report], Path: [PathMark], Link: [LinkValue]];
        calls [Path: [ChangeLinks]];
        reactions [Conn: [NodeStarted<Conn> => Start], Link: [Changed => RecordChange]];
    }
}

struct Q;
composition! {
    impl for Q: Conn, StillClock, ();
    parts [Fields];
    views {
        ConnView for Conn;
        PathView for Path under Conn key u32;
        LinkView for Link under Path key u32;
    }
    handlers [Conn: AddPath, Path: AddLink];
    locators { [RootMark] on [Conn] => |_, _| KeyAddress::here(); }
    scoped {
        paths [Paths] on [Conn] needs [EachChild<RootMark, PathMark, OwnKey<u32>>];
        edit_links [EditLinks] on [Path] needs [
            EachChild<PathMark, LinkValue, SequentialNeeds<List![Ref<LinkValue>, Mut<LinkValue>, Ref<LinkValue>]>>
        ];
        inspect_links [InspectLinks] on [Path] needs [
            EachChild<PathMark, LinkValue, List![
                Under<LinkValue, Ref<LinkValue>>, At<RootMark, Ref<RootMark>>, OwnKey<u32>
            ]>
        ];
    }
}

fn new_driver() -> Driver<Q> {
    Driver::<Q>::new(StillClock, (), list![()], ())
}

fn tree_with_links() -> (Driver<Q>, KeyAddress<Conn, Path>) {
    let mut driver = new_driver();
    let path = KeyAddress::<Conn, Conn>::child::<Path, _>(1);
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), 1));
        }),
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

fn link_at(key: u32) -> KeyAddress<Conn, Link> {
    KeyAddress::below::<Path, _, Link>(1, KeyAddress::<Path, Path>::child::<Link, _>(key))
}

#[test]
fn startup_reaction_borrows_the_generated_component_row() {
    let mut driver = new_driver();
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| ViewField::<RootMark>::field(
            &view
        )
        .0),
        Ok(Some(10))
    );
}

struct ReadRootMark;

impl ScopedOperation<Q, Conn> for ReadRootMark {
    type View<'a> = &'a RootMark;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<Conn, Conn>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        let view = <Q as OperationView<Conn>>::view(root, at, context)?;
        Some(f(ViewField::<RootMark>::field(&view)))
    }
}

#[test]
fn a_handwritten_scoped_operation_can_read_the_generated_view() {
    let mut driver = new_driver();
    assert_eq!(
        driver.run_scoped::<Conn, ReadRootMark, _>(&KeyAddress::here(), |mark| mark.0),
        Ok(Some(10))
    );
}

#[test]
fn generated_call_lends_tree_needs_and_fires_at_the_selected_child() {
    let (mut driver, path) = tree_with_links();
    assert_eq!(
        driver.operate(&path, |view| ViewField::<PathMark>::field(&view).0),
        Ok(Some(0))
    );
    assert!(
        Pin::new(&mut driver)
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| ViewField::<Report>::field(
            &view
        )
        .0),
        Ok(Some(12))
    );
    for (key, expected) in [(7, 12), (8, 4)] {
        assert_eq!(
            driver.operate(&link_at(key), |view| ViewField::<LinkValue>::field(&view).0),
            Ok(Some(expected))
        );
    }
}

#[test]
fn each_child_lends_in_storage_order_and_reborrows_one_member() {
    let (mut driver, path) = tree_with_links();
    assert_eq!(
        driver.operate_named().paths(&KeyAddress::here(), |scope| {
            scope.keys().copied().collect::<Vec<_>>()
        }),
        Ok(Some(vec![1]))
    );
    assert_eq!(
        driver.operate_named().edit_links(&path, |mut scope| {
            let keys = scope.keys().copied().collect::<Vec<_>>();
            let mut values = Vec::new();
            scope.for_each_mut(|&key, child| {
                let (before, child) = child.next(|value| value.0);
                let ((), child) = child.next(|value| value.0 += key);
                let (after, _) = child.next(|value| value.0);
                values.push((key, before, after));
            });
            (keys, values)
        }),
        Ok(Some((vec![8, 7], vec![(8, 4, 12), (7, 2, 9)]))),
    );
    assert_eq!(
        driver.operate(&link_at(7), |view| ViewField::<LinkValue>::field(&view).0),
        Ok(Some(9))
    );
}

#[test]
fn each_child_lends_by_key_and_can_still_visit_all_members() {
    let (mut driver, path) = tree_with_links();
    let seen = driver.operate_named().edit_links(&path, |mut scope| {
        assert_eq!(
            scope.with_key(&9, |_| panic!("key 9 is absent")),
            None::<()>
        );
        let selected = scope.with_key(&7, |child| {
            let (before, child) = child.next(|value| value.0);
            let ((), child) = child.next(|value| value.0 += 5);
            let (after, _) = child.next(|value| value.0);
            (before, after)
        });

        let mut visited = Vec::new();
        scope.for_each_mut(|&key, child| {
            let (before, child) = child.next(|value| value.0);
            let ((), _) = child.next(|value| value.0 += key);
            visited.push((key, before));
        });

        let after = scope.with_key(&7, |child| child.next(|value| value.0).0);
        (selected, visited, after)
    });
    assert_eq!(
        seen,
        Ok(Some((Some((2, 7)), vec![(8, 4), (7, 7)], Some(14))))
    );
}

#[test]
fn each_child_lends_nested_under_and_at_by_key() {
    let (mut driver, path) = tree_with_links();
    let seen = driver.operate_named().inspect_links(&path, |mut scope| {
        scope.with_key(&7, |list_pat![link, root, key]| {
            (link.into_inner().0, root.0, key)
        })
    });
    assert_eq!(seen, Ok(Some(Some((2, 10, 7)))));
}
