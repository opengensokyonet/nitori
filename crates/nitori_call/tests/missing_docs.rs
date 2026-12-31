//! Public expansions must work in a crate that requires documentation.
#![deny(missing_docs)]
#![feature(impl_trait_in_assoc_type, yield_expr)]

use core::{
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{Direct, ReceiverAccess, ReceiverFamily, call, capability};

/// Read the current value through a poll or a borrowed view.
#[capability]
pub trait Inspect: ReceiverFamily {
    type Value;

    fn poll_snapshot<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Value>
    where
        Self: 'v;

    /// Inspect the value without waiting.
    fn current<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> Self::Value
    where
        Self: 'v;
}

#[capability(sync)]
pub trait Scale: ReceiverFamily {
    fn poll_scaled<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        factor: u8,
    ) -> Poll<u16>
    where
        Self: 'v;
}

impl Scale for Direct<u8> {
    fn poll_scaled<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        factor: u8,
    ) -> Poll<u16>
    where
        Self: 'v,
    {
        Poll::Ready(u16::from(*view.get_pin_mut()) * u16::from(factor))
    }
}

/// Read one scaled value.
#[call(module = operations)]
pub async fn sample(io: &mut impl ReceiverAccess<Family: Scale>, factor: u8) -> u16 {
    io.scaled(factor).await
}

#[call(sync)]
pub async fn twice(io: &mut impl ReceiverAccess<Family: Scale>) -> u16 {
    io.sample(2).await
}

#[call(yields = u16)]
pub async fn samples(io: &mut impl ReceiverAccess<Family: Scale>) {
    yield io.twice().await;
}

#[call]
pub async fn pair(
    left: &mut impl ReceiverAccess<Family: Scale>,
    right: &mut impl ReceiverAccess<Family: Scale>,
    factor: u8,
) -> (u16, u16) {
    (left.sample(factor).await, right.sample(factor).await)
}

#[call(sync)]
pub async fn sum(
    left: &mut impl ReceiverAccess<Family: Scale>,
    right: &mut impl ReceiverAccess<Family: Scale>,
    factor: u8,
) -> u32 {
    let (a, b) = pair(left, right, factor).await;
    u32::from(a) + u32::from(b)
}

#[test]
fn documented_operations_use_their_arguments() {
    assert_eq!(scale::Scaled::new(2).factor, 2);
    assert_eq!(operations::Sample::new(3).factor, 3);
    assert_eq!(Pair::new(4).factor, 4);
    assert_eq!(5_u8.sync_scaled_unpin(2), 10);
    assert_eq!(5_u8.sync_twice_unpin(), 10);
    assert_eq!((3_u8, 5_u8).sync_sum_unpin(2), 16);
}
