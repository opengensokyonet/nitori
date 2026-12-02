//! What `build` is handed as `own`, through the driver: the arguments of
//! the component's own part, at the root and at a node added below it.
#![allow(
    dead_code,
    reason = "the generated views provide fields beyond the arguments inspected by this test"
)]
use nitori_hetero::{List, list, list::List0, list_pat};

use crate::{
    __migration_composition,
    call::{NoNeeds, PartsOf},
    component::{ArgsOf, Build, Component, Part, PartList},
    driver::{Driver, Edit, HandlerFor},
    id::Numbered,
    need::{EmptyPos, Pos, View},
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, Share, SlotVec},
    test_fixtures::fixtures::TestClock,
};

/// The root: leaves by number; it is asked to add one.
#[derive(Numbered)]
struct Top;
impl NodeKind for Top {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = u32;
    type Handler = Adding;
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List0;
}
/// Adds the leaf of the number it is asked.
struct Adding;
impl HandleRequest<Top, u8> for Adding {
    type Needs = List0;
    fn handle<P: HandlerFor<Top, Self, u8>>(mut edit: Edit<'_, Top, P>, key: u32) {
        let _ = edit.add::<Leaf, _>(key, ());
    }

    fn undelivered(_: u32, _: crate::request::UndeliveredReason) {}
}

/// A component that keeps what it was handed as `own`, for every kind.
macro_rules! keeps {
    ($($name:ident: $part:ty, $args:ty;)*) => {$(
        #[derive(Numbered)]
        struct $name($args);
        impl<L: PartList<L>, K: NodeKind> Build<$part, L, K> for $name {
            type BuildNeeds = List0;

            fn build<P: Pos>(_: &mut K::Start, own: &$args, _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
                $name(*own)
            }
        }

        impl<L: PartList<L>, K: NodeKind> Component<$part, L, K> for $name {
            type Needs = List0;
        }
    )*};
}
keeps! {
    TopFirst: First, u32;
    TopSecond: Second, &'static str;
    LeafFirst: First, u32;
    LeafSecond: Second, &'static str;
}

/// Two parts, with arguments of two types.
#[derive(Numbered)]
struct First;
impl<L> Part<L> for First {
    type Args = u32;
    type Shares = List![Share<Top, List![TopFirst]>, Share<Leaf, List![LeafFirst]>];
}
#[derive(Numbered)]
struct Second;
impl<L> Part<L> for Second {
    type Args = &'static str;
    type Shares = List![Share<Top, List![TopSecond]>, Share<Leaf, List![LeafSecond]>];
}

macro_rules! fields {
    ([$($callback:tt)+] ($($state:tt)*) ($name:ident: $ty:ty)) => {
        $($callback)+! { $($state)* => [$name: $ty] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [TopFirstState] [TopFirstLoan] owner [First] state [TopFirst]
                on [Top] from [TopView<'a>] output [list] {
                    lend TopFirstFields { mut first: TopFirst }
                }
            component [TopSecondState] [TopSecondLoan] owner [Second] state [TopSecond]
                on [Top] from [TopView<'a>] output [list] {
                    lend TopSecondFields { mut second: TopSecond }
                }
            component [LeafFirstState] [LeafFirstLoan] owner [First] state [LeafFirst]
                on [Leaf] from [LeafView<'a>] output [list] {
                    lend LeafFirstFields { mut first: LeafFirst }
                }
            component [LeafSecondState] [LeafSecondLoan] owner [Second] state [LeafSecond]
                on [Leaf] from [LeafView<'a>] output [list] {
                    lend LeafSecondFields { mut second: LeafSecond }
                }
            build root [BuildTop] on [Top] {
                |start, args| {
                    let list_pat![first, second] = args;
                    let first = <TopFirst as Build<First, PartsOf<QA>, Top>>::build::<EmptyPos>(
                        start, first, args, List0,
                    );
                    let second = <TopSecond as Build<Second, PartsOf<QA>, Top>>::build::<EmptyPos>(
                        start, second, args, List0,
                    );
                    TopStorage::from_fields(first, second)
                }
            }
            build child [BuildLeaf] on [Leaf] {
                |_root, _at, start, args, _context| {
                    let list_pat![first, second] = args;
                    let first = <LeafFirst as Build<First, PartsOf<QA>, Leaf>>::build::<EmptyPos>(
                        start, first, args, List0,
                    );
                    let second = <LeafSecond as Build<Second, PartsOf<QA>, Leaf>>::build::<EmptyPos>(
                        start, second, args, List0,
                    );
                    Some(LeafStorage::from_fields(first, second))
                }
            }
        ] }
    };
}

struct QA;
__migration_composition! {
    impl for QA: Top, List![First, Second], TestClock, u8;
    root_view TopView, TopWakers from TopStorage {
        [fields](first: TopFirst), [fields](second: TopSecond),
    }
    operations Operations { [fields]() }
    node_views {
        LeafView, LeafWakers for [Leaf] from LeafStorage via [[Top => Leaf; TopView]] {
            [fields](first: LeafFirst), [fields](second: LeafSecond),
        }
    }
    component_rows Rows {
        TopStorage for [Top] { [fields](first: TopFirst), [fields](second: TopSecond) }
        LeafStorage for [Leaf] { [fields](first: LeafFirst), [fields](second: LeafSecond) }
    }
    kind_tables Pack, Tables {
        top: Top [(), ()] handler [NoNeeds] components [TopFirstState, TopSecondState],
        leaf: Leaf [(), ()] handler [NoNeeds] components [LeafFirstState, LeafSecondState] build [BuildLeaf],
    }
    root_build [BuildTop]
}

#[test]
fn build_is_handed_its_own_parts_arguments() {
    let clock = TestClock {
        last: core::time::Duration::from_secs(10),
    };
    let mut d = Driver::<QA>::new(clock, (), list![5, "second"], 0);
    let at_top = d
        .operate(&KeyAddress::here(), |view| (view.first.0, view.second.0))
        .unwrap()
        .unwrap();
    assert_eq!(at_top, (5, "second"));

    d.operate(&KeyAddress::here(), |view| {
        view.requests.push(NodeRequest::new(KeyAddress::here(), 1));
    })
    .unwrap()
    .unwrap();
    let (_, w) = super::outer();
    let _ = super::poll(&mut d, &w);
    let at_leaf = d
        .operate(&KeyAddress::<Top, Top>::child::<Leaf, _>(1), |view| {
            (view.first.0, view.second.0)
        })
        .unwrap()
        .unwrap();
    assert_eq!(at_leaf, (5, "second"));
}
