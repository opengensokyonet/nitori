use nitori_driver::{
    export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::List,
    react::{NodeEnding, NodeStarted, Reaction},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Notify;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Notify {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[export_needs]
impl Reaction<NodeEnding<Root>> for Notify {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

fn main() {}
