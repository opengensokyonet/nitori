#![feature(impl_trait_in_assoc_type)]

include!("support/external_lend.rs");

use nitori_driver::need::{Mut, Ref, Under};

fn main() {
    type Needs = List![Mut<State>, Under<State, Ref<State>>];
    let _ = driver().lend::<Root, Needs, _>(&KeyAddress::here(), |_| ());
}
