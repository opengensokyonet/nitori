//! Integration tests for `nitori_call` (capability bounds).

use nitori_call::{Direct, ReceiverFamily, capability};
use std::{
    pin::Pin,
    task::{Context, Poll},
};

#[capability(sync)]
trait Probe: ReceiverFamily {
    fn poll_mixed<'view, 'input>(
        _: Pin<&mut Self::ReceiverView<'view>>,
        _: &mut Context<'_>,
        _: &'input u8,
    ) -> Poll<u8>
    where
        Self: 'view + Send + 'input,
    {
        Poll::Ready(1)
    }

    fn poll_separate<'v>(_: Pin<&mut Self::ReceiverView<'v>>, _: &mut Context<'_>) -> Poll<u8>
    where
        Self: 'v,
        Self: Send,
    {
        Poll::Ready(2)
    }
}
impl Probe for Direct<Vec<u8>> {}

#[test]
fn method_constraints_survive_removing_the_view_lifetime() {
    let mut host = Vec::<u8>::new();
    assert_eq!(host.sync_mixed_unpin(&0), 1);
    assert_eq!(host.sync_separate_unpin(), 2);
}
