//! Bare scoped loans for unimported contributions and contributions behind a private module.
#![feature(impl_trait_in_assoc_type)]

use core::time::Duration;
use nitori_driver::{
    __private::calls::StillClock,
    capability::{Contribute, Contribution, PartNeeds},
    component::Part,
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::Clock,
    nitori_hetero::{List, list},
    part,
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Family;

mod unimported_contribution {
    use super::*;

    mod declared {
        use super::*;

        pub struct Unimported;

        #[export_needs]
        impl Contribute<Family> for Unimported {
            type Needs = Clock<StillClock>;
        }

        #[derive(Numbered)]
        pub(super) struct Owner;

        part! {
            impl<L> Part<L> for Owner {
                type Args = ();
                type Contributions = List![Contribution<Family, Unimported>];
                components [];
            }
        }
    }

    // Bring the declaration callback into scope without importing its receiver.
    use declared::__nitori_Contribute_Unimported;

    struct Q;

    composition! {
        impl for Q: Root, StillClock, ();
        parts [declared::Owner];
        views { RootView for Root; }
        scoped {
            read [Read] on [Root] needs [PartNeeds<Family, Q, declared::Owner>];
        }
    }

    #[test]
    fn scoped_lends_an_unimported_contribution() {
        let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
        assert_eq!(
            driver
                .operate_named()
                .read(&KeyAddress::here(), |clock| clock.now()),
            Ok(Some(Duration::ZERO)),
        );
    }
}

mod private_contribution {
    use super::*;

    mod hidden {
        use super::*;

        mod contribution {
            use super::*;

            pub struct Private;

            #[export_needs]
            impl Contribute<Family> for Private {
                type Needs = Clock<StillClock>;
            }
        }

        // The public associated type can contain this type, while its
        // defining module and this import are private to the part module.
        pub(super) use contribution::__nitori_Contribute_Private;
        use contribution::Private;

        #[derive(Numbered)]
        pub(super) struct Owner;

        part! {
            impl<L> Part<L> for Owner {
                type Args = ();
                type Contributions = List![Contribution<Family, Private>];
                components [];
            }
        }
    }

    use hidden::__nitori_Contribute_Private;

    struct Q;

    composition! {
        impl for Q: Root, StillClock, ();
        parts [hidden::Owner];
        views { RootView for Root; }
        scoped {
            read [Read] on [Root] needs [PartNeeds<Family, Q, hidden::Owner>];
        }
    }

    #[test]
    fn scoped_lends_a_contribution_behind_a_private_module() {
        let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
        assert_eq!(
            driver
                .operate_named()
                .read(&KeyAddress::here(), |clock| clock.now()),
            Ok(Some(Duration::ZERO)),
        );
    }
}
