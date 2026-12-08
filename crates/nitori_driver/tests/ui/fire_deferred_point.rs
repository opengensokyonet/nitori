#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    component::Part, composition, id::Numbered, need::Fire, nitori_hetero::List, part,
    react::{Deferred, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

/// A deferred point: it is recorded, not fired.
#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
    type Timing = Deferred;
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [RootChanged] on [Root] needs [Fire<Changed>];
    }
}

fn main() {}
