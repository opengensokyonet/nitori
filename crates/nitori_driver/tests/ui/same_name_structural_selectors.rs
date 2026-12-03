#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{At, EachChild, Mut, Pos, Ref, SequentialNeeds, Under, View, WakerOf},
    nitori_hetero::List,
    part,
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
struct LeafField<T>(PhantomData<T>);
#[export_needs]
impl<L: PartList<L>, T: Numbered + 'static> Build<Fields, L, Leaf> for LeafField<T> {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(PhantomData)
    }
}
#[export_needs]
impl<L: PartList<L>, T: Numbered + 'static> Component<Fields, L, Leaf> for LeafField<T> {}

type Alias = First;

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [Meter<First>], Leaf: [LeafField<First>]];
    }
}

mod under {
    use super::*;
    struct Q;
    composition! {
        impl for Q: Root, StillClock, ();
        parts [Fields];
        views {
            RootView for Root;
            LeafView for Leaf under Root;
        }
        scoped {
            [Member] on [Root] needs [Under<Meter<First>, Ref<Meter<Alias>>>];
        }
    }
}

mod each_child {
    use super::*;

    struct Q;
    composition! {
        impl for Q: Root, StillClock, ();
        parts [Fields];
        views {
            RootView for Root;
            LeafView for Leaf under Root;
        }
        scoped {
            [Child] on [Root] needs [EachChild<Meter<First>, LeafField<Alias>, Ref<LeafField<First>>>];
        }
    }
}

mod at {
    use super::*;

    struct Q;
    composition! {
        impl for Q: Root, StillClock, ();
        parts [Fields];
        views {
            RootView for Root;
            LeafView for Leaf under Root;
        }
        locators { [Meter<First>] on [Root] => |_, _| KeyAddress::here(); }
        scoped {
            [Selected] on [Root] needs [At<Meter<Alias>, Ref<Meter<First>>>];
        }
    }
}

fn main() {}
