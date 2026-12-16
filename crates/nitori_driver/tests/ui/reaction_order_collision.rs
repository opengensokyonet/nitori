#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part, composition, export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
    nitori_hetero::List, part,
    react::{Reaction, ReactionPoint},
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

// Distinct names do not establish distinct point numbers.
struct Other;
impl Numbered for Other {
    type Number = <Changed as Numbered>::Number;
}
impl ReactionPoint for Other {
    type Payload<'a> = ();
}

struct Notice<P>(core::marker::PhantomData<P>);
#[export_needs]
impl<P: ReactionPoint> Reaction<P> for Notice<P> {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

#[derive(Numbered)]
struct Observers;
part! {
    impl<L> Part<L> for Observers {
        type Args = ();
        components [];
        reactions [Root: [Changed => Notice<Changed>, Other => Notice<Other>]];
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
