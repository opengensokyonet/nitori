#![feature(impl_trait_in_assoc_type)]

include!("support/external_lend.rs");

use nitori_driver::need::Mut;

#[derive(Numbered)]
struct Absent;

fn main() {
    let _ = driver().lend::<Root, Mut<Absent>, _>(&KeyAddress::here(), |_| ());
}
