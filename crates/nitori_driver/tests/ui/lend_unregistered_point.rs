// No part registers a reaction to `Never`. The other point is spelled with
// `$crate`, so the loan looks its reactions up by type.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part,
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
    nitori_hetero::{List, list},
    react::{Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};
use nitori_driver_lend_fixture::Changed;

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Observe;
#[export_needs]
impl Reaction<Changed> for Observe {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: u32) {}
}
nitori_driver_lend_fixture::observe_changed!(Observes, Root, Observe);

#[derive(Numbered)]
struct Never;
impl ReactionPoint for Never {
    type Payload<'a> = ();
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Observes];
    views { RootView for Root; }
}

fn main() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let _ = driver.lend::<Root, Fire<Never>, _>(&KeyAddress::here(), |_| ());
}
