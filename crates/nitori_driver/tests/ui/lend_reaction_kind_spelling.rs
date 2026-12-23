// A loan from outside would run the reaction of `Short` and miss that of `Long`,
// which names the same kind in another way.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part, composition, export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::List, part,
    react::{Point, Reaction, ReactionPoint},
    structure::NodeKind,
};

mod kinds {
    use super::{List, NodeKind, Numbered};

    #[derive(Numbered)]
    pub struct Root;
    impl NodeKind for Root {
        type Children = List![];
    }
}
use kinds::Root;

struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct Short;
part! {
    impl<L> Part<L> for Short {
        type Args = ();
        components [];
        reactions [Root: [Changed => Any]];
    }
}

#[derive(Numbered)]
struct Long;
part! {
    impl<L> Part<L> for Long {
        type Args = ();
        components [];
        reactions [kinds::Root: [Changed => Any]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Short, Long];
    views { RootView for Root; }
}

fn main() {}
