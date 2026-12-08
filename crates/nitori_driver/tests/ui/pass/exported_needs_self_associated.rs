//! Exported needs that name an associated type of the impl through `Self`
//! keep working: the exported alias cannot spell `Self::Output` outside the
//! impl, so it projects the needs from the impl instead.

use nitori_driver::{
    component::{ArgsOf, Build, Part, PartList},
    export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    structure::NodeKind,
};

#[derive(Numbered)]
pub struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
pub struct Gauge;

#[export_needs(export)]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Gauge {
    type Output = Gauge;
    type BuildNeeds = List![Ref<Self::Output>];

    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Gauge {
        Gauge
    }
}

fn main() {}
