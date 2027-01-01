//! Integration tests for `nitori_call` (method generics).

#![feature(impl_trait_in_assoc_type)]
use nitori_call::{Direct, ReceiverAccess, ReceiverFamily, call, capability};
use std::{
    pin::Pin,
    task::{Context, Poll},
};

#[call(sync)]
async fn width<const N: usize>(_: &mut impl ReceiverAccess) -> usize {
    N
}

#[call(sync)]
async fn size_of_pair<T>(_: &mut impl ReceiverAccess, _: &mut impl ReceiverAccess) -> usize {
    size_of::<T>()
}

#[capability(sync)]
trait Measure: ReceiverFamily {
    fn poll_measure<'v, const N: usize>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<usize>
    where
        Self: 'v;
}

impl Measure for Direct<Vec<u8>> {
    fn poll_measure<'v, const N: usize>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<usize>
    where
        Self: 'v,
    {
        Poll::Ready(N)
    }
}

#[test]
fn methods_forward_generics_that_cannot_be_inferred_from_the_arguments_or_result() {
    let mut bytes = Vec::<u8>::new();
    assert_eq!(bytes.sync_width_unpin::<7>(), 7);
    assert_eq!(bytes.sync_measure_unpin::<9>(), 9);
    let mut receivers = (bytes, Vec::<u8>::new());
    assert_eq!(receivers.sync_size_of_pair_unpin::<u32>(), 4);
}
