// The macros of both crates spell their own point `$crate::Changed`.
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
pub struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

macro_rules! observe_local {
    ($part:ident) => {
        #[derive(Numbered)]
        struct $part;
        part! {
            impl<L> Part<L> for $part {
                type Args = ();
                components [];
                reactions [Root: [$crate::Changed => Any]];
            }
        }
    };
}
observe_local!(Local);
nitori_driver_lend_fixture::observe_changed!(Foreign, Root, Any);

macro_rules! compose {
    ($q:ident: $($part:ident),+) => {
        composition! {
            impl for $q: Root, StillClock, ();
            parts [$($part),+];
            views { RootView for Root; }
            scoped { [Announce] on [Root] needs [Fire<$crate::Changed>]; }
        }
    };
}

struct Q;
compose!(Q: Local, Foreign);

fn main() {}
