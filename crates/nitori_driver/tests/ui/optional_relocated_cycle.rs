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

#[derive(Numbered)]
struct Reverse;
impl ReactionPoint for Reverse {
    type Payload<'a> = ();
}

struct Forward;
#[export_needs]
impl Reaction<Notified> for Forward {
    type Needs = Fire<Reverse>;
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

struct Back;
#[export_needs]
impl Reaction<Reverse> for Back {
    type Needs = Fire<Notified>;
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: ()) {}
}

struct NotifyRoot;
#[export_needs]
impl Reaction<Changed> for NotifyRoot {
    type Needs = At<RootMark, Fire<Reverse>>;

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

trait Choices: 'static {
    type Watch: nitori_driver::react::ReactionChoice;
}

#[derive(Numbered)]
struct Tag;
struct Switch<C>(core::marker::PhantomData<C>);
impl<C> Numbered for Switch<C> {
    type Number = <Tag as Numbered>::Number;
}
part! {
    impl<C: Choices, L> Part<L> for Switch<C> {
        type Args = ();
        components [];
        reactions [Root: [Notified => Forward if C::Watch, Reverse => Back if !C::Watch]];
    }
}

struct Q<C: Choices>(core::marker::PhantomData<C>);
composition! {
    impl<C: Choices> for Q<C>: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Switch<C>, Fields];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    locators { [RootMark] on [Root] => |_, _| nitori_driver::structure::KeyAddress::here(); }
    scoped {
        // Reverse reaches an unfinished Notified here. Reusing Reverse must still
        // detect the leaf's path back to Changed via NotifyAgain.
        [RootNotify] on [Root] needs [Fire<Notified>];
        [LeafNotify] on [Leaf] needs [Fire<Changed>];
    }
}

fn main() {}
