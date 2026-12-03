#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Pos, View},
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

type ReportInput = List![];

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs =
        ReportInput;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Reports;
part! {
    impl<L> Part<L> for Reports {
        type Args = ();
        components [];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Reports];
    views { RootView for Root; }
}

fn main() {}
