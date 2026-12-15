#![feature(impl_trait_in_assoc_type)]
#![allow(
    dead_code,
    unused_imports,
    reason = "the diagnostic stops expansion before the needs are used"
)]

include!("support/build_under.rs");

build_with!(Under<Anchor, List![Mut<Factory>, Mut<Factory>]>);

fn main() {}
