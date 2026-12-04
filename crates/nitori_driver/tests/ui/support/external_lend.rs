use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Pos, View},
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
struct State;

#[derive(Numbered)]
struct Fields;

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for State {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for State {}

part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [State]];
    }
}

struct Layout;

composition! {
    impl for Layout: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    locators { [State] on [Root] => |_, _| KeyAddress::here(); }
}

fn driver() -> Driver<Layout> {
    Driver::new(StillClock, (), list![()], ())
}
