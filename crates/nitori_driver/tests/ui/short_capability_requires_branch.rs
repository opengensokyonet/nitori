#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use nitori_driver::{
    __private::calls::StillClock,
    capability::{Capability, Contribute, Contribution, PartNeeds},
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Cap, Fire, Pos, SequentialNeeds, View, Wakes},
    nitori_hetero::List,
    part,
    react::ReactionPoint,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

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

#[derive(Numbered)]
struct Family;
struct Steps;

#[export_needs]
impl Contribute<Family> for Steps {
    type Needs = SequentialNeeds<List![Fire<Point>]>;
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![Contribution<Family, Steps>];
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Bad] on [Root] needs [SequentialNeeds<List![List![
            Wakes<()>,
            Cap<Short>,
        ]]>];
    }
}

struct Contributed;
composition! {
    impl for Contributed: Root, StillClock, ();
    parts [Owner];
    views { ContributedView for Root; }
    scoped {
        [BadContribution] on [Root] needs [SequentialNeeds<List![List![
            Wakes<()>,
            PartNeeds<Family, Contributed, Owner>,
        ]]>];
    }
}

fn main() {}
