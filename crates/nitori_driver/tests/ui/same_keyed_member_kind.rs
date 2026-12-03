#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, Ref, Under, View},
    nitori_hetero::List,
    part,
    structure::{NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Path>];
}
#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u16, Leaf>];
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootAnchor], Path: [PathAnchor], Leaf: [Count, Limit]];
    }
}

macro_rules! field {
    ($component:ident on $kind:ident) => {
        #[derive(Numbered)]
        struct $component;

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $component {
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $component {}
    };
}
field!(RootAnchor on Root);
field!(PathAnchor on Path);
field!(Count on Leaf);
field!(Limit on Leaf);

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, u8;
    parts [Fields];
    views {
        RootView for Root;
        PathView for Path under Root key u32;
        LeafView for Leaf under Path key u16;
    }
    scoped {
        overlap [Overlap] on [Path] needs [List![
            Under<RootAnchor, Mut<Count>>,
            Under<PathAnchor, Ref<Limit>>,
        ]];
    }
}

fn main() {}
