#![feature(impl_trait_in_assoc_type)]

include!("support/external_lend.rs");

use nitori_driver::need::Mut;

fn main() {
    let _ = driver().lend_authorized::<Root, Mut<State>, _>(&KeyAddress::here(), (), |_| ());
}
