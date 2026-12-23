//! A part's point may have a constant among its arguments.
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
    react::{Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};

thread_local!(static RUNS: Cell<u32> = const { Cell::new(0) });

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct LevelTag;

struct Level<const N: usize>;
impl<const N: usize> Numbered for Level<N> {
    type Number = <LevelTag as Numbered>::Number;
}
impl<const N: usize> ReactionPoint for Level<N> {
    type Payload<'a> = ();
}

struct Count;
#[export_needs]
impl Reaction<Level<3>> for Count {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {
        RUNS.set(RUNS.get() + 1);
    }
}

#[derive(Numbered)]
struct Counts;
part! {
    impl<L> Part<L> for Counts {
        type Args = ();
        components [];
        reactions [Root: [Level<3> => Count]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Counts];
    views { RootView for Root; }
    scoped { reach [Reach] on [Root] needs [Fire<Level<3>>]; }
}

#[test]
fn a_point_with_a_constant_argument_is_fired_in_the_tree_and_by_a_loan() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let root = KeyAddress::<Root, Root>::here();
    driver
        .operate_named()
        .reach(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 1);
    driver
        .lend::<_, Fire<Level<3>>, _>(&root, |mut firing| firing.fire(()))
        .unwrap()
        .unwrap();
    assert_eq!(RUNS.get(), 2);
}
