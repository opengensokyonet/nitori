#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    composition,
    driver::{Driver, ExternalAuthority},
    id::Numbered,
    need::Requests,
    nitori_hetero::{List, list::List0},
    structure::{KeyAddress, NodeKind},
};

#[derive(Clone, Copy)]
struct Auth;

struct FakeReq;
impl ExternalAuthority for FakeReq {
    type Authority = Auth;
}

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [];
    views { RootView for Root; }
}

fn main() {
    let mut driver = Driver::<Q>::new(StillClock, (), List0, ());
    let _ = driver.lend_authorized::<Root, Requests<FakeReq>, _>(
        &KeyAddress::here(),
        Auth,
        |_| (),
    );
}
