#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Defer, Fire, Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{Deferred, Reaction, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct RootMark;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for RootMark {
    fn build<I: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, I>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for RootMark {}

/// Deferred: its reaction fires `Notified`.
#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
    type Timing = Deferred;
}
/// Immediate: its reaction records `Changed` again.
#[derive(Numbered)]
struct Notified;
impl ReactionPoint for Notified {
    type Payload<'a> = ();
}

struct Recount;
#[export_needs]
impl Reaction<Changed> for Recount {
    type Needs = Fire<Notified>;

    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

struct NotifyAgain;
#[export_needs]
impl Reaction<Notified> for NotifyAgain {
    type Needs = List![Ref<RootMark>, Defer<Changed>];

    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootMark]];
        reactions [Root: [Changed => Recount, Notified => NotifyAgain]];
    }
}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [RootChanged] on [Root] needs [List![Ref<RootMark>, Defer<Changed>]];
    }
}

fn main() {}
