//! Integration tests for `nitori_driver` (generic composition).

#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;

use nitori_driver::{
    clock::NoClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Mut, Pos, Ref, View},
    nitori_hetero::{List, list, list::List0},
    part,
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List0;
}

trait Family: 'static {
    type Value: Clone + PartialEq + core::fmt::Debug + 'static;
    type Priority: Ord + Copy + 'static;
    type First: 'static;
    type Second: 'static;
}

#[derive(Numbered)]
struct SlotTag;
struct Slot<T>(T);
impl<T> Numbered for Slot<T> {
    type Number = <SlotTag as Numbered>::Number;
}

#[export_needs]
impl<C: Family, L: PartList<L>> Build<StorePart<C>, L, Root> for Slot<C::Value> {
    type BuildNeeds = List![];
    fn build<P: Pos>(
        _: &mut (),
        args: &C::Value,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(args.clone())
    }
}

#[export_needs]
impl<C: Family, L: PartList<L>> Component<StorePart<C>, L, Root> for Slot<C::Value> {}

#[derive(Numbered)]
struct TagA;
#[derive(Numbered)]
struct TagB;

/// Two components with the same outer type name (`Tagged`) whose family parameter
/// appears only through an associated type; verifies that registration-type
/// coherence checks anchor on the composition (no E0207).
struct Tagged<Tag, T>(PhantomData<(Tag, T)>);
impl<Tag: Numbered, T> Numbered for Tagged<Tag, T> {
    type Number = <Tag as Numbered>::Number;
}

#[export_needs]
impl<Tag: Numbered + 'static, T: 'static, P: Part<L>, L: PartList<L>> Build<P, L, Root>
    for Tagged<Tag, T>
{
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
impl<Tag: Numbered + 'static, T: 'static, P: Part<L>, L: PartList<L>> Component<P, L, Root>
    for Tagged<Tag, T>
{
}

#[derive(Numbered)]
struct StorePartTag;
struct StorePart<C: Family>(PhantomData<fn() -> C>);
impl<C: Family> Numbered for StorePart<C> {
    type Number = <StorePartTag as Numbered>::Number;
}

part! {
    impl<C: Family, L> Part<L> for StorePart<C> {
        type Args = C::Value;
        components [Root: [Slot<C::Value>]];
    }
}

#[derive(Numbered)]
struct FirstTagPartTag;
struct FirstTagPart<C: Family>(PhantomData<fn() -> C>);
impl<C: Family> Numbered for FirstTagPart<C> {
    type Number = <FirstTagPartTag as Numbered>::Number;
}

part! {
    impl<C: Family, L> Part<L> for FirstTagPart<C> {
        type Args = ();
        components [Root: [Tagged<TagA, C::First>]];
    }
}

#[derive(Numbered)]
struct SecondTagPartTag;
struct SecondTagPart<C: Family>(PhantomData<fn() -> C>);
impl<C: Family> Numbered for SecondTagPart<C> {
    type Number = <SecondTagPartTag as Numbered>::Number;
}

part! {
    impl<C: Family, L> Part<L> for SecondTagPart<C> {
        type Args = ();
        components [Root: [Tagged<TagB, C::Second>]];
    }
}

struct GenericComp<C: Family>(PhantomData<fn() -> C>);

composition! {
    impl<C: Family> for GenericComp<C>: Root, NoClock, C::Priority;
    parts [StorePart<C>, FirstTagPart<C>, SecondTagPart<C>];
    views {
        RootView for Root;
    }
    scoped {
        read_value [ReadValue] on [Root] needs [Ref<Slot<C::Value>>];
        write_value [WriteValue] on [Root] needs [Mut<Slot<C::Value>>];
    }
}

struct PairA;
impl Family for PairA {
    type Value = u16;
    type Priority = bool;
    type First = u8;
    type Second = u32;
}

struct PairB;
impl Family for PairB {
    type Value = &'static str;
    type Priority = u32;
    type First = i16;
    type Second = i64;
}

fn check_composition<C: Family>(initial: C::Value, updated: C::Value, priority: C::Priority) {
    let mut driver =
        Driver::<GenericComp<C>>::new(NoClock, (), list![initial.clone(), (), ()], priority);
    let addr = KeyAddress::<Root, Root>::here();

    let got = driver
        .operate_named()
        .read_value(&addr, |slot| slot.0.clone())
        .expect("live driver")
        .expect("live root");
    assert_eq!(got, initial);

    driver
        .operate_named()
        .write_value(&addr, |slot| slot.0 = updated.clone())
        .expect("live driver")
        .expect("live root");

    let got = driver
        .operate_named()
        .read_value(&addr, |slot| slot.0.clone())
        .expect("live driver")
        .expect("live root");
    assert_eq!(got, updated);
}

#[test]
fn generic_composition_instantiates_for_distinct_families() {
    check_composition::<PairA>(7, 42, false);
    check_composition::<PairB>("hello", "world", 1);
}
