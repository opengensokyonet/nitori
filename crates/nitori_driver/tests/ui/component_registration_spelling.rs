#![allow(
    unused_imports,
    reason = "the diagnostic stops expansion at the registrations"
)]

use nitori_driver::{
    __private::calls::StillClock, component::Part, composition, id::Numbered, nitori_hetero::List,
    part, structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Meter<T>(T);

#[derive(Numbered)]
struct Left;
#[derive(Numbered)]
struct Right;
part! {
    impl<L> Part<L> for Left {
        type Args = ();
        components [Root: [Meter<u8>]];
    }
}
part! {
    impl<L> Part<L> for Right {
        type Args = ();
        components [Root: [Meter<u8,>]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Left, Right];
    views { RootView for Root; }
}

fn main() {}
