#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Defer, Fire, Pos, View},
    nitori_hetero::List,
    part,
    react::{Deferred, Reaction, ReactionChoice, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct Recount;
impl ReactionPoint for Recount {
    type Payload<'a> = ();
    type Timing = Deferred;
}

struct Queue;
#[export_needs]
impl Reaction<Changed> for Queue {
    type Needs = Defer<Recount>;
    fn run<P: Pos>(later: View<'_, Self::Needs, P>, _: ()) {
        later.defer();
    }
}

struct Replay;
#[export_needs]
impl Reaction<Recount> for Replay {
    type Needs = Fire<Changed>;
    fn run<P: Pos>(mut fire: View<'_, Self::Needs, P>, _: ()) {
        fire.fire(());
    }
}

trait Choices: 'static {
    type Watch: ReactionChoice;
    type Pause: ReactionChoice;
}

#[derive(Numbered)]
struct Tag;
struct Observers<C>(PhantomData<C>);
impl<C> Numbered for Observers<C> {
    type Number = <Tag as Numbered>::Number;
}
part! {
    impl<C: Choices, L> Part<L> for Observers<C> {
        type Args = ();
        components [];
        reactions [Root: [Changed => Queue if C::Watch, Recount => Replay if !C::Pause]];
    }
}

struct Q<C: Choices>(PhantomData<C>);
composition! {
    impl<C: Choices> for Q<C>: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Observers<C>];
    views { RootView for Root; }
    scoped {
        [Change] on [Root] needs [Fire<Changed>];
    }
}

fn main() {}
