//! Integration tests for `nitori_call` (nested family).

#![feature(impl_trait_in_assoc_type)]
use nitori_call::{Direct, ReceiverAccess, ReceiverFamily, call, capability};
use std::{
    pin::Pin,
    task::{Context, Poll},
};

#[capability(sync)]
pub trait Example: ReceiverFamily {
    type Item;
    type Wrapped<T>;
    fn poll_value<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Wrapped<Self::Item>>
    where
        Self: 'v;
}

impl Example for Direct<Vec<u8>> {
    type Item = usize;
    type Wrapped<T> = Option<T>;
    fn poll_value<'v>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Self::Wrapped<Self::Item>>
    where
        Self: 'v,
    {
        Poll::Ready(Some(7))
    }
}

#[call(sync)]
async fn nested<F: Example>(io: &mut impl ReceiverAccess<Family = F>) -> F::Wrapped<F::Item> {
    io.value().await
}

#[test]
fn nested_associated_types_refer_to_the_receivers_family() {
    let mut bytes = Vec::<u8>::new();
    assert_eq!(bytes.sync_value_unpin(), Some(7));
    assert_eq!(bytes.sync_nested_unpin(), Some(7));
}
