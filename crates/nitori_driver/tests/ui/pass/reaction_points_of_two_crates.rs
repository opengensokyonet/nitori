//! Two crates' macros each spell their own point `$crate::Changed`. They are two
//! points, and this composition fires neither.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part, composition, export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
    nitori_hetero::List, part,
    react::{Point, Reaction, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Renamed;
impl ReactionPoint for Renamed {
    type Payload<'a> = ();
}

struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

nitori_driver_lend_fixture::observe_changed!(Lend, Root, Any);
nitori_driver_twin_fixture::observe_changed!(Twin, Root, Any);

#[derive(Numbered)]
struct Local;
part! {
    impl<L> Part<L> for Local {
        type Args = ();
        components [];
        reactions [Root: [Renamed => Any]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Lend, Twin, Local];
    views { RootView for Root; }
    scoped { [Announce] on [Root] needs [Fire<Renamed>]; }
}

fn main() {}
