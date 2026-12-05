#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{At, Fire, Pos, View},
    nitori_hetero::List,
    part,
    react::{Reaction, ReactionPoint},
    structure::{NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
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

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}
#[derive(Numbered)]
struct Notified;
impl ReactionPoint for Notified {
    type Payload<'a> = ();
}

struct NotifyRoot;
#[export_needs]
impl Reaction<Changed> for NotifyRoot {
    type Needs = At<RootMark, Fire<Notified>>;

    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

struct NotifyAgain;
#[export_needs]
impl Reaction<Notified> for NotifyAgain {
    type Needs = Fire<Changed>;

    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootMark]];
        reactions [Root: [Notified => NotifyAgain], Leaf: [Changed => NotifyRoot]];
    }
}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Fields];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    locators { [RootMark] on [Root] => |_, _| nitori_driver::structure::KeyAddress::here(); }
    scoped {
        // This firing is valid on its own and can be generated before the cycle.
        [RootNotify] on [Root] needs [Fire<Notified>];
        [LeafNotify] on [Leaf] needs [Fire<Changed>];
    }
}

fn main() {}
