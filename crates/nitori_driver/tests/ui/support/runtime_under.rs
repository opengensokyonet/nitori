use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, Ref, Under, View},
    nitori_hetero::{List, list},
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

node!(Root, List![AtMostOne<BeforeDrain>], Anchor);
node!(BeforeDrain, List![AtMostOne<Open>], Publisher);
node!(Open, List![Last], Factory);
node!(Established, List![], Streams);

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [
            Root: [Anchor], BeforeDrain: [Publisher], Open: [Factory], Established: [Streams],
        ];
    }
}

macro_rules! borrow {
    ($($needs:tt)*) => {
        struct Q;
        composition! {
            impl for Q: Root, StillClock, ();
            parts [Fields];
            views {
                RootView for Root;
                BeforeDrainView for BeforeDrain under Root;
                OpenView for Open under BeforeDrain;
                EstablishedView for Established under Open;
            }
            scoped {
                run [Run] on [Root] needs [List![$($needs)*]];
            }
        }
    };
}
