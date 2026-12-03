#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    capability::{Contribute, Contribution, PartNeeds},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{At, EachChild, Mut, Pos, Ref, SequentialNeeds, Under, View, WakerOf},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::{AtMostOne, KeyAddress, NodeKind, PartsWithRows},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<Leaf>];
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
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct LeafField;
#[export_needs]
impl<L: PartList<L> + PartsSource> Build<Fields, L, Leaf> for LeafField {
    type BuildNeeds = Ref<Meter<L::Composition>>;

    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Leaf> for LeafField {}

#[derive(Numbered)]
struct Wrong;

trait PartsSource {
    type Composition: 'static;
}
impl<P, R> PartsSource for PartsWithRows<P, R> {
    type Composition = Wrong;
}

#[derive(Numbered)]
struct UsesMeter;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for UsesMeter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L> + PartsSource> Component<Fields, L, Root> for UsesMeter {
    type Needs = SequentialNeeds<List![
        WakerOf<Meter<L::Composition>>,
        Under<Meter<L::Composition>, Ref<LeafField>>,
        EachChild<Meter<L::Composition>, LeafField, Ref<LeafField>>,
    ]>;
}

struct Report;
#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs = Ref<Meter<Wrong>>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Family;
struct Contributed;
#[export_needs]
impl Contribute<Family> for Contributed {
    type Needs = Ref<Meter<Wrong>>;
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        type Contributions = List![Contribution<Family, Contributed>];
        components [Root: [Meter<First>, UsesMeter], Leaf: [LeafField]];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views {
        RootView for Root;
        LeafView for Leaf under Root;
    }
    scoped {
        [WrongContribution] on [Root] needs [
            SequentialNeeds<List![PartNeeds<Family, Q, Fields>]>
        ];
    }
}

fn main() {}
