//! Reactions of several parts that only a loan from outside the composition
//! fires.
#![feature(impl_trait_in_assoc_type)]

use std::cell::RefCell;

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
    structure::{AtMostOne, KeyAddress, NodeKind},
};

thread_local!(static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) });

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<Leaf>];
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

macro_rules! notes {
    ($($reaction:ident)*) => {$(
        struct $reaction;
        #[export_needs]
        impl Reaction<Changed> for $reaction {
            type Needs = List![];
            fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {
                LOG.with_borrow_mut(|log| log.push(stringify!($reaction)));
            }
        }
    )*};
}
notes!(First Second AtLeaf);

#[derive(Numbered)]
struct A;
part! {
    impl<L> Part<L> for A {
        type Args = ();
        components [];
        reactions [Root: [Changed => First], Leaf: [Changed => AtLeaf]];
    }
}
#[derive(Numbered)]
struct B;
part! {
    impl<L> Part<L> for B {
        type Args = ();
        components [];
        reactions [Root: [Changed => Second]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [A, B];
    views { RootView for Root; LeafView for Leaf under Root; }
}

#[test]
fn a_loan_runs_the_reactions_of_every_part_in_order() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![(), ()], ());
    driver
        .lend::<_, Fire<Changed>, _>(&KeyAddress::<Root, Root>::here(), |mut firing| {
            firing.fire(());
        })
        .unwrap()
        .unwrap();
    assert_eq!(LOG.with(RefCell::take), ["First", "Second"]);
}
