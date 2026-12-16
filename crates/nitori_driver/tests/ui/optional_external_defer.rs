#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::{Numbered, True},
    need::{Defer, Fire, Pos, View},
    nitori_hetero::{List, list},
    part,
    react::{Deferred, Reaction, ReactionChoice, ReactionPoint},
    structure::{KeyAddress, NodeKind},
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

trait Choices: 'static {
    type Watch: ReactionChoice;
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
        reactions [Root: [Changed => Queue if C::Watch]];
    }
}

struct Q<C: Choices>(PhantomData<C>);
composition! {
    impl<C: Choices> for Q<C>: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Observers<C>];
    views { RootView for Root; }
}

struct Enabled;
impl Choices for Enabled {
    type Watch = True;
}

fn main() {
    let mut driver = nitori_driver::driver::Driver::<Q<Enabled>>::new(
        nitori_driver::__private::calls::StillClock, (), list![()], (),
    );
    let _ = driver.lend::<Root, Fire<Changed>, _>(&KeyAddress::here(), |_| ());
}
