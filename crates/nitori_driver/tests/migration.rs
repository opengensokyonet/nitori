//! An automatically matched loan in a composition with explicit named fields.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __collect_declarations, __migration_composition, __migration_export_shares, __migration_lend,
    __private::calls::StillClock,
    call::NoNeeds,
    component::{ArgsOf, Build, Component, Part, PartList},
    driver::{Driver, OperationView},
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

#[test]
fn an_exported_need_uses_the_legacy_storage_row() {
    let mut driver = Driver::<Migrating>::new(StillClock, (), list![()], 0);
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| view.meter.0),
        Ok(Some(1))
    );
}
