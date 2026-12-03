#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, SequentialNeeds, View},
    nitori_hetero::List,
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root { type Children = List![]; }

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [State]];
    }
}
#[derive(Numbered)]
struct State;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for State {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for State {}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, u8;
    parts [Fields];
    views { RootView for Root; }
    scoped {
        overlap [Overlap] on [Root] needs [SequentialNeeds<List![List![
            Mut<State>,
            Mut<State>,
        ]]>];
    }
}

fn main() {}
