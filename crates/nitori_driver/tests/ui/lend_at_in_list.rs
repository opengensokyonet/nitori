#![feature(impl_trait_in_assoc_type)]

include!("support/external_lend.rs");

use nitori_driver::need::{At, Ref};

fn main() {
    type Needs = List![Ref<State>, At<State, Ref<State>>];
    let _ = driver().lend::<Root, Needs, _>(&KeyAddress::here(), |_| ());
}
