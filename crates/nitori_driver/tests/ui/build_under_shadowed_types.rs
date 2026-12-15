#![feature(impl_trait_in_assoc_type)]
#![allow(
    dead_code,
    unused_imports,
    reason = "the diagnostic stops expansion before the needs are used"
)]

include!("support/build_under.rs");

mod constructor {
    use super::*;

    use nitori_driver::need::WakerOf;

    // None of these names appear in the lent values.
    pub(super) struct Anchor;
    pub(super) struct Fields;
    build_with!(List![
        Under<Anchor, FromPart<Fields, Mut<Factory>>>,
        WakerOf<Anchor>,
    ]);
}

use constructor::*;

fn main() {}
