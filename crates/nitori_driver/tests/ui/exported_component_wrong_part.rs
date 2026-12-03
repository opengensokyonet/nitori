#![feature(impl_trait_in_assoc_type)]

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
struct Meter;

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Left, L, Root> for Meter {
    type Needs = FromPart<Left, Mut<Self>>;
}

impl<L: PartList<L>> Component<Right, L, Root> for Meter {
    type Needs = FromPart<Right, Mut<Self>>;
}

part! {
    impl<L> Part<L> for Left {
        type Args = ();
        components [Root: [Meter]];
    }
}
part! {
    impl<L> Part<L> for Right {
        type Args = ();
        components [Root: [Meter]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Left, Right];
    views { RootView for Root; }
}

fn main() {}
