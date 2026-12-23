//! Only `NodeStarted` and `NodeEnding` with one type argument are the driver's
//! own points. A part's other points may have the same names, and may have
//! arguments that are not types.
#![feature(impl_trait_in_assoc_type)]

use std::cell::Cell;

use nitori_driver::{
    __private::calls::StillClock,
    component::Part,
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
    nitori_hetero::{List, list},
    part,
    react::{Point, Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};

thread_local!(static RUNS: Cell<u32> = const { Cell::new(0) });

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Count;
#[export_needs]
impl<P: Point> Reaction<P> for Count {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {
        RUNS.set(RUNS.get() + 1);
    }
}

#[derive(Numbered)]
struct NodeStarted;
impl ReactionPoint for NodeStarted {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct NodeEnding;
impl ReactionPoint for NodeEnding {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct Named;
part! {
    impl<L> Part<L> for Named {
        type Args = ();
        components [];
        reactions [Root: [NodeStarted => Count, NodeEnding => Count]];
    }
}

struct InTree;
composition! {
    impl for InTree: Root, StillClock, ();
    parts [Named];
    views { InTreeRoot for Root; }
    scoped {
        started [Started] on [Root] needs [Fire<NodeStarted>];
        ending [Ending] on [Root] needs [Fire<NodeEnding>];
    }
}

struct Lent;
composition! {
    impl for Lent: Root, StillClock, ();
    parts [Named];
    views { LentRoot for Root; }
}

#[test]
fn points_named_as_the_driver_s_own_are_fired_in_the_tree() {
    let mut driver = Driver::<InTree>::new(StillClock, (), list![()], ());
    assert_eq!(RUNS.get(), 0);
    let root = KeyAddress::<Root, Root>::here();
    let mut operations = driver.operate_named();
    operations
        .started(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 1);
    operations
        .ending(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 2);
    drop(driver);
    assert_eq!(RUNS.get(), 2);
}

#[test]
fn points_named_as_the_driver_s_own_are_fired_by_a_loan() {
    let mut driver = Driver::<Lent>::new(StillClock, (), list![()], ());
    let root = KeyAddress::<Root, Root>::here();
    driver
        .lend::<_, Fire<NodeStarted>, _>(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 1);
    driver
        .lend::<_, Fire<NodeEnding>, _>(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 2);
}
