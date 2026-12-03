#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, View},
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
struct Left;
#[derive(Numbered)]
struct Right;
#[derive(Numbered)]
struct Tag;
#[derive(Numbered)]
struct Wrap<Side, T>(PhantomData<(Side, T)>);
#[derive(Numbered)]
struct Meter;

part! {
    impl<L, Side, T> Part<L> for Wrap<Side, T> {
        type Args = ();
        components [Root: [Meter]];
    }
}

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>, T: 'static> Component<Wrap<Left, T>, L, Root> for Meter {
    type Needs = FromPart<Wrap<Left, T>, Mut<Self>>;
}

impl<L: PartList<L>, T: 'static> Component<Wrap<Right, T>, L, Root> for Meter {
    type Needs = FromPart<Wrap<Right, T>, Mut<Self>>;
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Wrap<Left, Tag>, Wrap<Right, Tag>];
    views { RootView for Root; }
}

fn main() {}
