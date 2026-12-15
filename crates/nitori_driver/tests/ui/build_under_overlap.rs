#![feature(impl_trait_in_assoc_type)]
#![allow(
    dead_code,
    unused_imports,
    reason = "the diagnostic stops expansion before the needs are used"
)]

include!("support/build_under.rs");

build_with!(List![
    Under<Anchor, Mut<Factory>>,
    Under<Anchor, FromPart<Fields, Ref<Factory>>>,
]);

fn main() {}
