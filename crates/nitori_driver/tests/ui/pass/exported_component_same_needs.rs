#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part,
    composition,
    id::Numbered,
    nitori_hetero::List,
    part,
    structure::{AtMostOne, NodeKind},
};

#[derive(Numbered)]
pub struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<Leaf>];
}

#[derive(Numbered)]
pub struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

mod declared {
    use super::{Leaf, Root};
    use nitori_driver::{
        component::{ArgsOf, Build, Component, Part, PartList},
        export_needs,
        id::Numbered,
        need::{Pos, View},
        nitori_hetero::List,
        structure::NodeKind,
    };

    #[derive(Numbered)]
    pub struct Meter;

    #[export_needs(export)]
    impl<O: Part<L, Args = ()>, L: PartList<L>, K: NodeKind<Start = ()>> Build<O, L, K> for Meter {
        fn build<P: Pos>(
            _: &mut (),
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self
        }
    }

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for Meter {
        type Needs = List![];
    }

    impl<O: Part<L>, L: PartList<L>> Component<O, L, Leaf> for Meter {
        type Needs = List![];
    }
}

mod forwarded {
    pub use super::declared::{__nitori_Build_Meter, __nitori_Component_Meter, Meter};
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [Root: [forwarded::Meter], Leaf: [forwarded::Meter]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views {
        RootView for Root;
        LeafView for Leaf under Root;
    }
}

fn main() {}
