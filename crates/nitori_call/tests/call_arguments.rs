//! Integration tests for `nitori_call` (call arguments).

#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};

#[call(sync)]
async fn label(_: &mut impl ReceiverAccess, label: u8, __io: u8) -> u8 {
    label + __io
}

#[call(sync)]
async fn pair(_: &mut impl ReceiverAccess, _: &mut impl ReceiverAccess, pair: u8, __io0: u8) -> u8 {
    pair + __io0
}

#[test]
fn an_argument_can_be_named_after_the_function_or_a_generated_local() {
    assert_eq!(Vec::<u8>::new().sync_label_unpin(2, 5), 7);
    let mut receivers = (Vec::<u8>::new(), Vec::<u8>::new());
    assert_eq!(receivers.sync_pair_unpin(3, 6), 9);
}
