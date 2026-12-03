#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Fire, FromPart, Mut, Pos, View},
    nitori_hetero::List,
    part,
    react::{Reaction, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}
#[derive(Numbered)]
struct Started;
#[derive(Numbered)]
struct Ended;
impl ReactionPoint for Started {
    type Payload<'a> = ();
}
impl ReactionPoint for Ended {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct Left;
#[derive(Numbered)]
struct Right;
#[derive(Numbered)]
struct Meter;

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for Meter {}

struct Notify;
#[export_needs]
impl Reaction<Started> for Notify {
    type Needs = FromPart<Left, Mut<Meter>>;
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

impl Reaction<Ended> for Notify {
    type Needs = FromPart<Right, Mut<Meter>>;
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

part! {
    impl<L> Part<L> for Left {
        type Args = ();
        components [Root: [Meter]];
        reactions [Root: [Started => Notify, Ended => Notify]];
    }
}
part! {
    impl<L> Part<L> for Right {
        type Args = ();
        components [Root: [Meter]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Left, Right];
    views { RootView for Root; }
    scoped {
        [Start] on [Root] needs [Fire<Started>];
        [End] on [Root] needs [Fire<Ended>];
    }
}

fn main() {}
