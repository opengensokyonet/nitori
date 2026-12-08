#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

use nitori_driver::{
    capability::Capability,
    need::Cap,
};

/// Reads a component of `Path`, an ancestor of the `Link` member.
struct ReadPath;

#[export_needs]
impl Capability for ReadPath {
    type Needs = Ref<PathMark>;
    type Object<'a, P: Pos> = &'a PathMark;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        view
    }
}

/// Wraps `ReadPath`, which is the one that leaves the member kind.
struct Outer;

#[export_needs]
impl Capability for Outer {
    type Needs = Cap<crate::ReadPath>;
    type Object<'a, P: Pos> = ();

    fn assemble<'a, P: Pos>(_: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {}
}

route_forms! {
    run [Run] on [Conn] needs [Under<RootMark, List![Ref<LinkValue>, Cap<crate::Outer>]>];
}

fn main() {}
