//! Sinks that write a borrowed payload as one unit, such as one frame.
use crate::Flush;
use core::{
    fmt,
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{Operation, ReceiverFamily, ReceiverSlot, Start};

/// The family whose view is a view of `F` together with a borrowed payload:
/// the bytes an operation over it writes, such as
/// [`WriteUnit::WritePayload`].
///
/// It offers no capability of its own; an operation reaches the sink
/// through [`WithPayloadView::get_pin_mut`] and the payload through
/// [`WithPayloadView::payload`].
pub struct WithPayload<F>(PhantomData<fn(F) -> F>);

impl<F: ReceiverFamily> ReceiverFamily for WithPayload<F> {
    type ReceiverView<'v>
        = WithPayloadView<'v, F::ReceiverView<'v>>
    where
        Self: 'v;
}

pin_project_lite::pin_project! {
    /// The view of [`WithPayload`]: a view `V` of the sink and the payload
    /// lent with it for the same visit.
    pub struct WithPayloadView<'p, V> {
        #[pin]
        inner: V,
        payload: &'p [u8],
    }
}

impl<'p, V> WithPayloadView<'p, V> {
    /// Lend `payload` together with the sink's view `inner`.
    pub const fn new(inner: V, payload: &'p [u8]) -> Self {
        Self { inner, payload }
    }

    /// Borrow the sink's view.
    pub const fn get_ref(&self) -> &V {
        &self.inner
    }

    /// Borrow the sink's pinned view.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut V> {
        self.project().inner
    }

    /// The payload lent for this visit.
    pub const fn payload(&self) -> &'p [u8] {
        self.payload
    }
}

impl<V> fmt::Debug for WithPayloadView<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WithPayloadView")
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

/// A sink family that writes a payload as one unit, such as one frame
/// whose length is the payload's.
///
/// The payload is not given to the operation: each poll lends it in the
/// view, a [`WithPayloadView`], since an operation kept across polls cannot
/// hold a borrow of it. The operation reads the payload's length on its
/// first poll and the payload's bytes from the view on each poll, writes
/// them all as one unit and completes with `Ok(())`. Whoever runs it lends
/// the same payload on every poll until it completes.
///
/// A failed write reports the sink's [`Flush::Error`]. A unit is written
/// whole or not at all as far as the reader can tell: once a write that
/// failed, or was dropped halfway, has put out part of its unit, every later
/// write must fail, since a new unit after the part would be read as the
/// rest of it. A sink may accept later writes only after a failure that put
/// nothing out.
pub trait WriteUnit: Flush {
    /// The operation that writes the payload lent in the view as one unit.
    type WritePayload: Operation<WithPayload<Self>, Output = Result<(), <Self as Flush>::Error>>
        + for<'s> Start<'s, ReceiverSlot<'s, WithPayload<Self>>>;

    /// An operation that writes the payload of the view it runs with.
    fn write_payload() -> Self::WritePayload;

    /// Handle an empty byte write without emitting a unit or flushing.
    /// Report a terminal write error even though no bytes are offered.
    /// A sink with nothing to report returns `Ready(Ok(()))`. Register the
    /// waker before returning `Pending`.
    ///
    /// The default is for sinks whose [`Flush::poll_flush`] only checks
    /// write status. Override it if flushing has side effects or does not
    /// report every terminal write error.
    fn poll_write_empty<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>>
    where
        Self: 'v,
    {
        Self::poll_flush(host, cx)
    }
}
