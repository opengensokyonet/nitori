#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use core::ops::{Deref, DerefMut};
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

#[derive(Default, Numbered)]
struct First(Meter<Second>);

#[derive(Default, Numbered)]
struct Meter<T>(T);

impl Deref for Meter<First> {
    type Target = Meter<Second>;

    fn deref(&self) -> &Self::Target {
        &self.0.0
    }
}

impl DerefMut for Meter<First> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0.0
    }
}

#[export_needs]
impl<L: PartList<L>, T: Default + Numbered + 'static> Build<Fields, L, Root> for Meter<T> {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self::default()
    }
}

#[export_needs]
impl<L: PartList<L>, T: Default + Numbered + 'static> Component<Fields, L, Root> for Meter<T> {}

#[derive(Default, Numbered)]
struct Second;

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [Meter<First>]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [Wrong] on [Root] needs [
            Mut<Meter<Second>>
        ];
        [WrongWaker] on [Root] needs [
            WakerOf<Meter<Second>>
        ];
    }
}

fn main() {}
