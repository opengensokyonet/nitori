//! A part generic over the composition can name the root as `RootOf<Q>` in the
//! driver's own points, as it can in the kind of a row.
#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use std::cell::RefCell;

use nitori_driver::{
    __private::calls::StillClock,
    call::{Composition, RootOf},
    component::Part,
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::{List, list},
    part,
    react::{NodeEnding, NodeStarted, Reaction},
    structure::NodeKind,
};

thread_local!(static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) });

fn logged() -> Vec<&'static str> {
    LOG.with(RefCell::take)
}

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Watch;
#[export_needs]
impl Reaction<NodeStarted<Root>> for Watch {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {
        LOG.with_borrow_mut(|log| log.push("started"));
    }
}

struct Unwatch;
#[export_needs]
impl Reaction<NodeEnding<Root>> for Unwatch {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {
        LOG.with_borrow_mut(|log| log.push("ending"));
    }
}

#[derive(Numbered)]
struct WatchTag;

struct WatchRoot<Q>(PhantomData<fn() -> Q>);
impl<Q> Numbered for WatchRoot<Q> {
    type Number = <WatchTag as Numbered>::Number;
}
part! {
    impl<Q: Composition, L> Part<L> for WatchRoot<Q> {
        type Args = ();
        components [];
        reactions [RootOf<Q>: [
            NodeStarted<RootOf<Q>> => Watch,
            NodeEnding<RootOf<Q>> => Unwatch,
        ]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [WatchRoot<Q>];
    views { RootView for Root; }
}

#[test]
fn the_reactions_run_once_as_the_root_starts_and_ends() {
    let driver = Driver::<Q>::new(StillClock, (), list![()], ());
    assert_eq!(logged(), ["started"]);
    drop(driver);
    assert_eq!(logged(), ["ending"]);
}
