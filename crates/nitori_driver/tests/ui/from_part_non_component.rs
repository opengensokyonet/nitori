#![feature(impl_trait_in_assoc_type)]
#![allow(
    unused_imports,
    reason = "the diagnostic stops expansion before the needs are used"
)]

use nitori_driver::{
    __private::calls::StillClock,
    component::Part,
    composition,
    id::Numbered,
    need::{At, Cap, FromPart, Mut, OwnAddress, Under},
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
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [];
    }
}

struct Meter;
struct Select;
struct Capability;

struct Nested;
composition! {
    impl for Nested: Root, StillClock, ();
    parts [Owner];
    views { NestedView for Root; }
    scoped {
        [Bad] on [Root] needs [List![OwnAddress, FromPart<Owner, FromPart<Owner, Mut<Meter>>>]];
    }
}

struct ListOfFields;
composition! {
    impl for ListOfFields: Root, StillClock, ();
    parts [Owner];
    views { ListView for Root; }
    scoped {
        [BadList] on [Root] needs [FromPart<Owner, List![Mut<Meter>]>];
    }
}

struct Members;
composition! {
    impl for Members: Root, StillClock, ();
    parts [Owner];
    views { MemberView for Root; }
    scoped {
        [BadMembers] on [Root] needs [FromPart<Owner, Under<Meter, Mut<Meter>>>];
    }
}

struct Assembled;
composition! {
    impl for Assembled: Root, StillClock, ();
    parts [Owner];
    views { AssembledView for Root; }
    scoped {
        [BadCap] on [Root] needs [FromPart<Owner, Cap<Capability>>];
    }
}

struct Located;
composition! {
    impl for Located: Root, StillClock, ();
    parts [Owner];
    views { LocatedView for Root; }
    scoped {
        [BadAt] on [Root] needs [FromPart<Owner, At<Select, Mut<Meter>>>];
    }
}

mod under_member {
    use super::*;
    use nitori_driver::{
        component::{ArgsOf, Build, Component, PartList},
        export_needs,
        need::{Pos, View},
    };

    #[derive(Numbered)]
    struct Anchor;
    #[derive(Numbered)]
    struct UnderOwner;

    #[export_needs]
    impl<L: PartList<L>> Build<UnderOwner, L, Root> for Anchor {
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
    impl<L: PartList<L>> Component<UnderOwner, L, Root> for Anchor {}

    part! {
        impl<L> Part<L> for UnderOwner {
            type Args = ();
            components [Root: [Anchor]];
        }
    }

    struct Q;
    composition! {
        impl for Q: Root, StillClock, ();
        parts [UnderOwner];
        views { RootView for Root; }
        scoped {
            [BadMembers] on [Root] needs [Under<Anchor, FromPart<UnderOwner, List![Mut<Anchor>]>>];
        }
    }
}

mod flat {
    use super::*;
    use nitori_driver::{
        export_needs,
        need::{Clock, Pos, View},
        react::{NodeStarted, Reaction},
    };

    #[derive(Numbered)]
    struct FlatOwner;
    struct OnStart;

    #[export_needs]
    impl Reaction<NodeStarted<Root>> for OnStart {
        type Needs = FromPart<FlatOwner, Clock<StillClock>>;

        fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
    }

    part! {
        impl<L> Part<L> for FlatOwner {
            type Args = ();
            components [];
            reactions [Root: [NodeStarted<Root> => OnStart]];
        }
    }

    struct Q;
    composition! {
        impl for Q: Root, StillClock, ();
        parts [FlatOwner];
        views { RootView for Root; }
    }
}

fn main() {}
