// The keyed branch deliberately does not export its key in the view.
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, Ref, Under, View},
    nitori_hetero::List,
    part,
    structure::{AtMostOne, NodeKind, SlotVec},
};

macro_rules! node {
    ($kind:ident, $children:ty, $field:ident) => {
        #[derive(Numbered)]
        struct $kind;
        impl NodeKind for $kind {
            type Children = $children;
        }

        #[derive(Numbered)]
        struct $field;
        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $field {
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
        impl<L: PartList<L>> Component<Fields, L, $kind> for $field {}
    };
}

node!(
    Root,
    List![AtMostOne<Open>, AtMostOne<Path>, SlotVec<u32, Entry>],
    Anchor
);
node!(Open, List![], Factory);
node!(Entry, List![AtMostOne<Leaf>], EntryKey);
node!(Leaf, List![], Value);
node!(Path, List![AtMostOne<Child>], Earlier);
node!(Child, List![], Later);

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [
            Root: [Anchor], Open: [Factory], Path: [Earlier, Building],
            Entry: [EntryKey], Leaf: [Value], Child: [Later],
        ];
    }
}

#[derive(Numbered)]
struct Building;
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Path> for Building {}

macro_rules! build_with {
    ($($needs:tt)*) => {
        #[export_needs]
        impl<L: PartList<L>> Build<crate::Fields, L, Path> for Building {
            type BuildNeeds = $($needs)*;
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self
            }
        }
    };
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views {
        RootView for Root;
        OpenView for Open under Root;
        PathView for Path under Root;
        ChildView for Child under Path;
        EntryView for Entry under Root;
        LeafView for Leaf under Entry;
    }
}
