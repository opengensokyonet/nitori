use nitori_driver::{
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
struct Tag;

#[derive(Numbered)]
struct Meter<T = Tag>(core::marker::PhantomData<T>);

#[export_needs]
impl<L: PartList<L>, T: 'static> Build<Owner, L, Root> for Meter<T> {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(core::marker::PhantomData)
    }
}

#[export_needs]
impl<L: PartList<L>, T: 'static> Component<Owner, L, Root> for Meter<T> {}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [Root: [Meter]];
    }
}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Owner];
    views { RootView for Root; }
}

fn main() {}
