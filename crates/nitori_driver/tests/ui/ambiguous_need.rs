#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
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
struct Meter;

#[export_needs]
impl<O, L, K> Build<O, L, K> for Meter
where
    O: Part<L, Args = ()>,
    L: PartList<L>,
    K: NodeKind<Start = ()>,
{
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<O: Part<L>, L: PartList<L>, K: NodeKind> Component<O, L, K> for Meter {}

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Leaf>> for Report {
    type Needs =
        Ref<Meter>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct ParentMeters;
part! {
    impl<L> Part<L> for ParentMeters {
        type Args = ();
        components [Root: [Meter]];
    }
}

#[derive(Numbered)]
struct ChildMeters;
part! {
    impl<L> Part<L> for ChildMeters {
        type Args = ();
        components [Leaf: [Meter]];
        reactions [Leaf: [NodeStarted<Leaf> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [ParentMeters, ChildMeters];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
}

fn main() {}
