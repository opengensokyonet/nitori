#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::NodeKind,
};


#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Meter;
type MeterAlias = Meter;

#[export_needs]
impl<L: PartList<L>> Build<Meters, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Meters, L, Root> for Meter {}

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs =
        Ref<MeterAlias>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Meters;
part! {
    impl<L> Part<L> for Meters {
        type Args = ();
        components [Root: [Meter]];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Meters];
    views { RootView for Root; }
}

fn main() {}
