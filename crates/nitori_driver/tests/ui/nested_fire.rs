#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use nitori_driver::{
    __private::calls::StillClock, component::Part, composition, id::Numbered, need::Fire,
    nitori_hetero::List, part, react::ReactionPoint, structure::NodeKind,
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

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [Nested] on [Root] needs [List![
            List![Fire<Point>],
        ]];
    }
}

fn main() {}
