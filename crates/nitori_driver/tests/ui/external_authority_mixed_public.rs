#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, ExternalAuthority},
    export_needs,
    id::Numbered,
    need::{Mut, Pos, Ref, View},
    nitori_hetero::{List, list},
    part,
    structure::{KeyAddress, NodeKind},
};

#[derive(Clone, Copy)]
struct Auth;

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Unowned(u32);

#[derive(Numbered)]
struct Owned(u32);
impl ExternalAuthority for Owned {
    type Authority = Auth;
}

#[derive(Numbered)]
struct TestPart;

#[export_needs]
impl<L: PartList<L>> Build<TestPart, L, Root> for Unowned {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}
#[export_needs]
impl<L: PartList<L>> Component<TestPart, L, Root> for Unowned {}

#[export_needs]
impl<L: PartList<L>> Build<TestPart, L, Root> for Owned {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}
#[export_needs]
impl<L: PartList<L>> Component<TestPart, L, Root> for Owned {}

part! {
    impl<L> Part<L> for TestPart {
        type Args = ();
        components [Root: [Unowned, Owned]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [TestPart];
    views { RootView for Root; }
}

fn main() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let _ = driver.lend_public::<Root, List![Ref<Unowned>, Mut<Owned>], _>(
        &KeyAddress::here(),
        |_| (),
    );
}
