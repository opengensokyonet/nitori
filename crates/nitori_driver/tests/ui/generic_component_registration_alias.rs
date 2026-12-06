#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::{List, list::List0},
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List0;
}

trait Family: 'static {
    type Value: 'static;
}

#[derive(Numbered)]
struct SlotTag;
struct Slot<T>(PhantomData<T>);
impl<T> Numbered for Slot<T> {
    type Number = <SlotTag as Numbered>::Number;
}

#[export_needs]
impl<T: 'static, P: Part<L>, L: PartList<L>> Build<P, L, Root> for Slot<T> {
    type BuildNeeds = List![];
    fn build<PPos: Pos>(
        _: &mut (),
        _: &P::Args,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, PPos>,
    ) -> Self {
        Self(PhantomData)
    }
}

#[export_needs]
impl<T: 'static, P: Part<L>, L: PartList<L>> Component<P, L, Root> for Slot<T> {}

type Alias<C> = Slot<<C as Family>::Value>;

#[derive(Numbered)]
struct LeftTag;
struct Left<C: Family>(PhantomData<fn() -> C>);
impl<C: Family> Numbered for Left<C> {
    type Number = <LeftTag as Numbered>::Number;
}

part! {
    impl<C: Family, L> Part<L> for Left<C> {
        type Args = ();
        components [Root: [Slot<C::Value>]];
    }
}

#[derive(Numbered)]
struct RightTag;
struct Right<C: Family>(PhantomData<fn() -> C>);
impl<C: Family> Numbered for Right<C> {
    type Number = <RightTag as Numbered>::Number;
}

part! {
    impl<C: Family, L> Part<L> for Right<C> {
        type Args = ();
        components [Root: [Alias<C>]];
    }
}

struct Q<C: Family>(PhantomData<fn() -> C>);

composition! {
    impl<C: Family> for Q<C>: Root, StillClock, ();
    parts [Left<C>, Right<C>];
    views { RootView for Root; }
}

fn main() {}
