#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, SequentialNeeds, View, WakerOf},
    nitori_hetero::List,
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct First;

#[derive(Numbered)]
struct Meter<T>(PhantomData<T>);

#[export_needs]
impl<L: PartList<L>, T: Numbered + 'static> Build<Fields, L, Root> for Meter<T> {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(PhantomData)
    }
}

#[export_needs]
impl<L: PartList<L>, T: Numbered + 'static> Component<Fields, L, Root> for Meter<T> {}

#[derive(Numbered)]
struct Second;

#[derive(Numbered)]
struct Third;

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [Meter<First>, Meter<Second>]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [Missing] on [Root] needs [
            Mut<Meter<Third>>
        ];
    }
}

fn main() {}
