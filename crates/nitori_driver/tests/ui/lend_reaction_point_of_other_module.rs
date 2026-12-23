// A loan from outside that names `alpha::Changed` would run the reaction that
// the part registers for `beta::Changed`.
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

pub struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

mod alpha {
    use super::{Numbered, ReactionPoint};

    #[derive(Numbered)]
    pub struct Changed;
    impl ReactionPoint for Changed {
        type Payload<'a> = ();
    }
}
use alpha::Changed;

mod beta {
    use super::{Any, Numbered, Part, ReactionPoint, Root, part};

    #[derive(Numbered)]
    pub struct Changed;
    impl ReactionPoint for Changed {
        type Payload<'a> = ();
    }

    #[derive(Numbered)]
    pub struct Observe;
    part! {
        pub impl<L> Part<L> for Observe {
            type Args = ();
            components [];
            reactions [Root: [Changed => Any]];
        }
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [beta::Observe];
    views { RootView for Root; }
}

fn main() {}
