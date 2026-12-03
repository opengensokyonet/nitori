//! The composition can lend a contribution whose family is private to its part.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    composition,
    driver::Driver,
    id::Numbered,
    nitori_hetero::{List, list},
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List![];
}

mod contributor {
    use super::{Q, Root, contributor};
    use nitori_driver::{
        capability::{Capability, Contribute, Contribution, PartNeeds},
        component::{ArgsOf, Build, Component, Part, PartList},
        export_needs,
        id::Numbered,
        need::{Mut, Pos, Ref, SequentialNeeds, View},
        nitori_hetero::List,
        part,
    };

    mod private {
        use nitori_driver::id::Numbered;

        #[derive(Numbered)]
        pub struct Family;
    }

    use private::Family;

    #[derive(Numbered)]
    pub(super) struct Fields;

    #[derive(Numbered)]
    pub(super) struct Value(pub(super) u8);

    #[export_needs]
    impl<L: PartList<L>> Build<Fields, L, Root> for Value {
        fn build<P: Pos>(
            _: &mut (),
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self(0)
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<Fields, L, Root> for Value {}

    pub(super) struct Steps;

    #[export_needs]
    impl Contribute<Family> for Steps {
        type Needs = SequentialNeeds<List![Mut<Value>, Ref<Value>]>;
    }

    pub(super) struct ThroughPart;

    #[export_needs]
    impl Capability for ThroughPart {
        type Needs = PartNeeds<Family, Q, contributor::Fields>;
        type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

        fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
            view
        }
    }

    part! {
        impl<L> Part<L> for Fields {
            type Args = ();
            type Contributions = List![Contribution<Family, Steps>];
            components [Root: [Value]];
        }
    }
}

use contributor::*;

struct Q;

composition! {
    impl for Q: Root, StillClock, ();
    parts [contributor::Fields];
    views { RootView for Root; }
    scoped {
        increment [Increment] on [Root] needs [nitori_driver::need::Cap<contributor::ThroughPart>];
    }
}

#[test]
fn capability_lends_a_contribution_with_a_private_family() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let result = driver
        .operate_named()
        .increment(&KeyAddress::here(), |steps| {
            let ((), steps) = steps.next(|value| value.0 += 1);
            steps.next(|value| value.0).0
        });
    assert_eq!(result, Ok(Some(1)));
}
