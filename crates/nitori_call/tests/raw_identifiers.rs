//! Raw identifiers (`r#...`) in `#[call]` and `#[capability]`.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{Receiver, ReceiverAccess, ReceiverFamily, call, capability, direct_receiver};
use std::{
    pin::Pin,
    task::{Context, Poll},
};

#[capability(sync)]
pub trait RawRead: ReceiverFamily {
    type Item;
    fn r#poll_read_item<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Self::Item>
    where
        Self: 'v;
    fn r#type<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> Self::Item
    where
        Self: 'v;
}

#[capability(module = type_ops, sync)]
pub trait r#Type: ReceiverFamily {
    fn r#poll_take<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>) -> Poll<u8>
    where
        Self: 'v;
}

struct Cell(u8);
direct_receiver!(impl [] for Cell);

impl RawRead for nitori_call::Direct<Cell> {
    type Item = u8;
    fn r#poll_read_item<'v>(view: Pin<&mut Self::ReceiverView<'v>>, _: &mut Context<'_>) -> Poll<u8>
    where
        Self: 'v,
    {
        Poll::Ready(view.get_pin_mut().0)
    }
    fn r#type<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> u8
    where
        Self: 'v,
    {
        view.get_pin_mut().0
    }
}

impl r#Type for nitori_call::Direct<Cell> {
    fn r#poll_take<'v>(view: Pin<&mut Self::ReceiverView<'v>>, _: &mut Context<'_>) -> Poll<u8>
    where
        Self: 'v,
    {
        let cell = view.get_pin_mut().get_mut();
        let value = cell.0;
        cell.0 += 1;
        Poll::Ready(value)
    }
}

#[call(sync)]
#[allow(non_camel_case_types)]
async fn r#loop<r#match: ReceiverAccess<Family: RawRead<Item = u8>>>(
    io: &mut r#match,
    r#type: u8,
) -> <<r#match as ReceiverAccess>::Family as RawRead>::Item {
    io.read_item().await + r#type
}

#[call(sync)]
#[allow(non_camel_case_types)]
async fn r#async<
    r#fn: ReceiverAccess<Family: RawRead<Item = u8>>,
    r#await: ReceiverAccess<Family: r#Type>,
>(
    first: &mut r#fn,
    second: &mut r#await,
    r#type: u8,
) -> (<<r#fn as ReceiverAccess>::Family as RawRead>::Item, u8) {
    (first.read_item().await + r#type, second.take().await)
}

#[test]
fn raw_identifiers_work_in_calls_and_capabilities() {
    let mut cell = Cell(10);
    assert_eq!(cell.sync_read_item_unpin(), 10);
    assert_eq!(cell.sync_loop_unpin(5), 15);
    assert_eq!(Loop::new(5).r#type, 5);
    assert_eq!(cell.sync_take_unpin(), 10);

    let mut pair = (Cell(3), Cell(20));
    assert_eq!(pair.sync_async_unpin(4), (7, 20));
    assert_eq!(pair.1.0, 21);

    // Synchronous trait method with a raw-identifier name.
    let mut view = std::pin::pin!(Pin::new(&mut pair.1).view());
    assert_eq!(
        <nitori_call::Direct<Cell> as RawRead>::r#type(view.as_mut()),
        21
    );
}
