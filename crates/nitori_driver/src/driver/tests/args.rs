//! What `build` is handed as `own`, through the driver: the arguments of
//! the component's own part, at the root and at a node added below it.
#![allow(
    dead_code,
    reason = "the generated views provide fields beyond the arguments inspected by this test"
)]
use nitori_hetero::{List, list, list::List0};

use crate::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Pos, View},
    part,
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, SlotVec},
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
#[export_needs]
impl HandleRequest<Top, u8> for Adding {
    type Needs = List![];
    fn handle<P: HandlerFor<Top, Self, u8>>(mut edit: Edit<'_, Top, P>, key: u32) {
        let _ = edit.add::<Leaf, _>(key, ());
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Top>, _: crate::request::UndeliveredReason) {}
}

/// A component that keeps what it was handed as `own`, for every kind.
macro_rules! keeps {
    ($($name:ident: $part:ty, $args:ty;)*) => {$(
        #[derive(Numbered)]
        struct $name($args);
        #[export_needs]
        impl<L: PartList<L>, K: NodeKind> Build<$part, L, K> for $name {
            fn build<P: Pos>(_: &mut K::Start, own: &$args, _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
                $name(*own)
            }
        }

        #[export_needs]
        impl<L: PartList<L>, K: NodeKind> Component<$part, L, K> for $name {}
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
part! {
    impl<L> Part<L> for First {
        type Args = u32;
        components [Top: [TopFirst], Leaf: [LeafFirst]];
    }
}

#[derive(Numbered)]
struct Second;
part! {
    impl<L> Part<L> for Second {
        type Args = &'static str;
        components [Top: [TopSecond], Leaf: [LeafSecond]];
    }
}

struct QA;
composition! {
    impl for QA: Top, TestClock, u8;
    parts [First, Second];
    views {
        TopView for Top;
        LeafView for Leaf under Top key u32;
    }
    handlers [Top: Adding];
}

#[test]
fn build_is_handed_its_own_parts_arguments() {
    let clock = TestClock {
        last: core::time::Duration::from_secs(10),
    };
    let mut d = Driver::<QA>::new(clock, (), list![5, "second"], 0);
    let at_top = d
        .operate(&KeyAddress::here(), |view| {
            (
                ViewField::<TopFirst>::field(&view).0,
                ViewField::<TopSecond>::field(&view).0,
            )
        })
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
            (
                ViewField::<LeafFirst>::field(&view).0,
                ViewField::<LeafSecond>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(at_leaf, (5, "second"));
}
