//! A part may react at a kind that this composition does not have to a point
//! that is another spelling of one of the composition's own.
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
struct Elsewhere;
impl NodeKind for Elsewhere {
    type Children = List![];
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}
type ElsewhereChanged = Changed;

struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

#[derive(Numbered)]
struct Observers;
part! {
    impl<L> Part<L> for Observers {
        type Args = ();
        components [];
        reactions [Root: [Changed => Any], Elsewhere: [ElsewhereChanged => Any]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Observers];
    views { RootView for Root; }
    scoped { [Announce] on [Root] needs [Fire<Changed>]; }
}

fn main() {}
