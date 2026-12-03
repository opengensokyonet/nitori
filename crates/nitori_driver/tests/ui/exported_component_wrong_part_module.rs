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

mod shared {
    use super::*;

    #[derive(Numbered)]
    pub(super) struct Meter;

    #[export_needs]
    impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Meter {
        fn build<P: Pos>(
            _: &mut (),
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self
        }
    }
}

mod left {
    pub(super) use super::shared::{__nitori_Build_Meter, Meter};
    use super::*;

    #[derive(Numbered)]
    pub(super) struct Owner;

    #[export_needs]
    impl<L: PartList<L>> Component<Owner, L, Root> for Meter {
        type Needs = FromPart<left::Owner, Mut<Self>>;
    }

    part! {
        impl<L> Part<L> for Owner {
            type Args = ();
            components [Root: [left::Meter]];
        }
    }
}

mod right {
    use super::shared::Meter;
    use super::*;

    #[derive(Numbered)]
    pub(super) struct Owner;

    #[export_needs]
    impl<L: PartList<L>> Component<Owner, L, Root> for Meter {
        type Needs = FromPart<right::Owner, Mut<Self>>;
    }

    part! {
        impl<L> Part<L> for Owner {
            type Args = ();
            components [Root: [left::Meter]];
        }
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [left::Owner, right::Owner];
    views { RootView for Root; }
}

fn main() {}
