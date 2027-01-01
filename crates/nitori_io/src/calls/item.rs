//! Sending an item the operation owns, and its operation-specific failures.
use crate::{SendItem as SendItemHost, SendItemExt as _, Value};
use nitori_call::{ReceiverAccess, call};
use snafu::{IntoError, Snafu};

/// Send `item` with `options` and return the sink's report.
///
/// Pass `()` to a sink that takes no options. Acceptance does not imply
/// flushing or remote delivery.
///
/// The operation owns the item: when it fails, or is dropped before it
/// completes, an item the sink did not accept is dropped with it. To keep the
/// item, hold a slot `Some(Value { value: item, metadata: &options })` and call
/// [`send_item(&mut slot)`](crate::SendItemExt::send_item).
///
/// Its operation struct is [`send::Send`](struct@send::Send), in a module of
/// its own, so that a glob import of [`calls`](crate::calls) does not shadow
/// the marker trait [`Send`](core::marker::Send).
///
/// # Panics
///
/// Panics if the sink breaks the contract of [`SendItem`](crate::SendItem): it
/// reports an item it left in the slot, or answers `None` after taking it.
#[allow(clippy::type_complexity)]
#[call(sync, module = send)]
pub async fn send<F, Item, O>(
    io: &mut impl ReceiverAccess<Family = F>,
    item: Item,
    options: O,
) -> Result<<F as SendItemHost<Item, O>>::Report, SendError<<F as SendItemHost<Item, O>>::Error>>
where
    F: SendItemHost<Item, O>,
{
    let mut slot = Some(Value {
        value: item,
        metadata: &options,
    });
    match io.send_item(&mut slot).await {
        Ok(Some(report)) => {
            assert!(slot.is_none(), "the sink reported an item it did not take");
            Ok(report)
        }
        Ok(None) => {
            assert!(slot.is_some(), "the sink took an item it did not report");
            send_error::SendZeroSnafu.fail()
        }
        Err(source) => Err(send_error::ReceiverSnafu.into_error(source)),
    }
}

/// Failures that [`send`](fn@send) can produce.
#[derive(Debug, PartialEq, Eq, Snafu)]
#[snafu(module(send_error), visibility(pub(crate)))]
pub enum SendError<E> {
    /// The sink accepts no item, and did not wait to accept this one.
    #[snafu(display("the sink accepted no item"))]
    SendZero,
    /// The host failed before it accepted the item.
    #[snafu(display("the receiver failed while sending an item"))]
    Receiver {
        /// The original host error.
        source: E,
    },
}

impl<E> SendError<E> {
    /// The original host error, if the failure came from the host.
    pub const fn host_error(&self) -> Option<&E> {
        match self {
            Self::Receiver { source } => Some(source),
            Self::SendZero => None,
        }
    }
}
