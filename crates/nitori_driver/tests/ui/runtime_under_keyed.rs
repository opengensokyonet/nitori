#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/runtime_under.rs");

// The view omits the key of the last edge.
type Last = SlotVec<u32, Established>;

borrow! {
    Under<Anchor, Mut<Publisher>>,
    Under<Anchor, Mut<Streams>>,
    Under<Anchor, Mut<Factory>>,
}

fn main() {}
