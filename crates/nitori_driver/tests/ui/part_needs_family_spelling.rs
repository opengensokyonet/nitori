#![feature(impl_trait_in_assoc_type)]

include!("../support/clock.rs");
use nitori_driver::{
    capability::{Contribute, Contribution, PartNeeds},
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::Clock,
    nitori_hetero::List,
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Family;
mod alias {
    pub(super) type Family = super::Family;
}

struct GiveClock;
#[export_needs]
impl Contribute<Family> for GiveClock {
    type Needs = Clock<TestClock>;
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![Contribution<Family, GiveClock>];
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, TestClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Bad] on [Root] needs [PartNeeds<alias::Family, Q, Owner>];
    }
}

fn main() {}
