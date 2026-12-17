#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    composition,
    driver::Driver,
    need::Mut,
    nitori_hetero::list,
    structure::KeyAddress,
};

mod owned {
    use nitori_driver::{
        component::{ArgsOf, Build, Component, Part, PartList},
        driver::ExternalAuthority,
        export_needs,
        id::Numbered,
        need::{Pos, View},
        nitori_hetero::List,
        part,
        structure::NodeKind,
    };

    #[derive(Clone, Copy)]
    pub struct Auth(());

    #[derive(Numbered)]
    pub struct Root;
    impl NodeKind for Root {
        type Children = List![];
    }

    #[derive(Numbered)]
    pub struct Secret(pub u32);
    impl ExternalAuthority for Secret {
        type Authority = Auth;
    }

    #[derive(Numbered)]
    pub struct OwnedPart;

    #[export_needs]
    impl<L: PartList<L>> Build<OwnedPart, L, Root> for Secret {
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
    impl<L: PartList<L>> Component<OwnedPart, L, Root> for Secret {}

    part! {
        impl<L> Part<L> for OwnedPart {
            type Args = ();
            components [Root: [Secret]];
        }
    }
}

use owned::*;

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [OwnedPart];
    views { RootView for Root; }
}

fn main() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let _ = driver.lend_authorized::<Root, Mut<Secret>, _>(
        &KeyAddress::here(),
        owned::Auth(()),
        |_| (),
    );
}
