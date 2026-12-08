#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

use nitori_driver::{capability::Capability, need::Cap};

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

route_forms! {
    run [Run] on [Conn] needs [List![Mut<Report>, Under<RootMark, List![Ref<LinkValue>, Cap<ReadPath>]>]];
}

fn main() {}
