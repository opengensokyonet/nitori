#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, View},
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
struct Byte;
type Alias = Byte;

#[derive(Numbered)]
struct Meter<T>(core::marker::PhantomData<T>);

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>, T: 'static> Build<O, L, Root> for Meter<T> {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(core::marker::PhantomData)
    }
}

#[export_needs]
impl<O: Part<L>, L: PartList<L>, T: 'static> Component<O, L, Root> for Meter<T> {}

#[derive(Numbered)]
struct Left;
#[derive(Numbered)]
struct Right;
part! {
    impl<L> Part<L> for Left {
        type Args = ();
        components [Root: [Meter<Byte>]];
    }
}
part! {
    impl<L> Part<L> for Right {
        type Args = ();
        components [Root: [Meter<Alias>]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Left, Right];
    views { RootView for Root; }
}

fn main() {}
