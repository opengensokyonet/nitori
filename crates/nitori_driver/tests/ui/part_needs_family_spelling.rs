#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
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
    type Needs = Clock<StillClock>;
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
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Bad] on [Root] needs [PartNeeds<alias::Family, Q, Owner>];
    }
}

fn main() {}
