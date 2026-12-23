// Two crates each spell their own deferred point `$crate::Recount`. Only the
// first has a reaction, which deferring the second must not run.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part, composition, export_needs,
    id::Numbered,
    need::{Defer, Pos, View},
    nitori_hetero::List, part,
    react::{Point, Reaction},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Any;
#[export_needs]
impl<P: Point> Reaction<P> for Any {
    type Needs = List![];
    fn run<I: Pos>(_: View<'_, Self::Needs, I>, _: P::Payload<'_>) {}
}

macro_rules! compose {
    ([$lend:path] [$twin:path]) => {
        #[derive(Numbered)]
        struct Observers;
        part! {
            impl<L> Part<L> for Observers {
                type Args = ();
                components [];
                reactions [Root: [$lend => Any]];
            }
        }

        struct Q;
        composition! {
            impl for Q: Root, StillClock, ();
            parts [Observers];
            views { RootView for Root; }
            scoped {
                [First] on [Root] needs [Defer<$lend>];
                [Second] on [Root] needs [Defer<$twin>];
            }
        }
    };
}
macro_rules! with_twin {
    ($($lend:tt)*) => {
        nitori_driver_twin_fixture::with_recount! { compose! { $($lend)* } }
    };
}
nitori_driver_lend_fixture::with_recount! { with_twin! {} }

fn main() {}
