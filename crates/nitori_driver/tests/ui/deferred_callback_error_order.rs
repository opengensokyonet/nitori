//! When several errors are present, batched callbacks can report them in a
//! different order from individual callbacks. After fixing a reported error,
//! recompiling still reports the remaining errors.

#![feature(impl_trait_in_assoc_type)]
#![allow(
    unused_imports,
    unused_macros,
    reason = "expansion stops at the first error"
)]

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    composition, export_needs,
    id::Numbered,
    need::{Cap, Mut, Pos, View},
    nitori_hetero::List,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Missing;
struct Outer;
struct Inner;

#[export_needs]
impl Capability for Outer {
    type Needs = Cap<Inner>;
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(needs: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        needs
    }
}

#[export_needs]
impl Capability for Inner {
    type Needs = Mut<Missing>;
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(needs: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        needs
    }
}

mod later {
    pub struct NoExport;
}

struct BadFormat;
macro_rules! __nitori_Capability_BadFormat {
    ([$($callback:tt)+] [$($input:tt)*]) => {
        $($callback)+! { $($input)* [not_an_export] }
    };
}

struct MissingCallback;
composition! {
    impl for MissingCallback: Root, StillClock, ();
    parts [];
    views { FirstView for Root; }
    scoped {
        [First] on [Root] needs [Cap<Outer>];
        [Second] on [Root] needs [Cap<later::NoExport>];
    }
}

struct MalformedCallback;
composition! {
    impl for MalformedCallback: Root, StillClock, ();
    parts [];
    views { SecondView for Root; }
    scoped {
        [First] on [Root] needs [Cap<Outer>];
        [Second] on [Root] needs [Cap<BadFormat>];
    }
}

fn main() {}
