#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/runtime_under.rs");

type Last = AtMostOne<Established>;

borrow! {
    Under<Anchor, Mut<Publisher>>,
    Under<Anchor, Mut<Streams>>,
    Under<Anchor, Mut<Factory>>,
    Under<Anchor, FromPart<Fields, Ref<Factory>>>,
}

fn main() {}
