// Two crates' macros each spell their own point `$crate::Changed`, and the
// composition names the first of them by its path. The firing would leave out the
// reaction of `Lend`.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part, composition, export_needs,
    id::Numbered,
    need::{Fire, Pos, View},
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

nitori_driver_lend_fixture::observe_changed!(Lend, Root, Any);
nitori_driver_twin_fixture::observe_changed!(Twin, Root, Any);

#[derive(Numbered)]
struct ByPath;
part! {
    impl<L> Part<L> for ByPath {
        type Args = ();
        components [];
        reactions [Root: [nitori_driver_lend_fixture::Changed => Any]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Lend, Twin, ByPath];
    views { RootView for Root; }
    scoped { [Announce] on [Root] needs [Fire<nitori_driver_lend_fixture::Changed>]; }
}

fn main() {}
