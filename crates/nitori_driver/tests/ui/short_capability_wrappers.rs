#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{At, Cap, Fire, Pos, Ref, SequentialNeeds, View, Wakes},
    nitori_hetero::List,
    part,
    react::ReactionPoint,
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct State;

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for State {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for State {}

#[derive(Numbered)]
struct Point;
impl ReactionPoint for Point {
    type Payload<'a> = ();
}

struct Short;
#[export_needs]
impl Capability for Short {
    type Needs = SequentialNeeds<List![Fire<Point>]>;
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        view
    }
}

struct Mixed;
#[export_needs]
impl Capability for Mixed {
    type Needs = List![Wakes<()>, Fire<Point>];
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        view
    }
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [State]];
    }
}

struct Top;
composition! {
    impl for Top: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [TopLoan] on [Root] needs [List![
            Ref<State>,
            Cap<Short>,
        ]];
    }
}

struct Located;
composition! {
    impl for Located: Root, StillClock, ();
    parts [Fields];
    views { LocatedView for Root; }
    locators { [State] on [Root] => |_, _| KeyAddress::here(); }
    scoped {
        [LocatedLoan] on [Root] needs [List![
            Ref<State>,
            At<State, Cap<Short>>,
        ]];
    }
}

struct Internal;
composition! {
    impl for Internal: Root, StillClock, ();
    parts [Fields];
    views { InternalView for Root; }
    scoped {
        [InternalLoan] on [Root] needs [
            Cap<Mixed>
        ];
    }
}

fn main() {}
