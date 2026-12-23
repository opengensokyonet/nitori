// The only registration spells the kind unlike the view. The composition refuses
// it, before a loan from outside fires the point.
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
    parts [Long];
    views { RootView for Root; }
}

fn main() {}
