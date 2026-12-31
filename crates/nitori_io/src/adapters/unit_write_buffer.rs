//! A fixed buffer in front of a sink that writes it out one unit at a time.
use crate::{Flush, WithPayload, WithPayloadView, Write, WriteSegment, WriteUnit};
use bytes::Buf;
use core::{
    fmt,
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, ready},
};
use nitori_call::{CallSlot, Direct, Receiver};
use snafu::Snafu;

/// The sink and the storage returned by [`UnitWriteBuffer::into_parts`] and
/// [`ZeroCapacityError::into_parts`].
#[derive(Debug)]
pub struct UnitWriteBufferParts<W, B> {
    /// The sink the buffer wrote to.
    pub sink: W,
    /// The storage the application gave.
    pub storage: B,
}

/// The storage given to [`UnitWriteBuffer::new`] holds no byte, so no unit
/// could be filled. The sink and the storage are handed back.
#[derive(Snafu)]
#[snafu(display("unit write buffer storage has zero capacity"))]
pub struct ZeroCapacityError<W, B> {
    sink: W,
    storage: B,
}

impl<W, B> ZeroCapacityError<W, B> {
    /// Return the sink and the storage that were given.
    pub fn into_parts(self) -> UnitWriteBufferParts<W, B> {
        UnitWriteBufferParts {
            sink: self.sink,
            storage: self.storage,
        }
    }
}

impl<W, B> fmt::Debug for ZeroCapacityError<W, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZeroCapacityError").finish_non_exhaustive()
    }
}

pin_project_lite::pin_project! {
    /// A sink that collects written bytes in storage the application gives,
    /// and writes them to the sink `W` one unit at a time with
    /// [`WriteUnit::write_payload`], such as one frame per unit. The
    /// storage's length is the most a unit holds; the buffer never
    /// allocates.
    ///
    /// [`Write<()>`](Write) copies the input into the storage's free room.
    /// When the storage is full, a nonempty write first writes it out as one
    /// unit and then accepts as much of the input as fits. An empty write
    /// reaches [`WriteUnit::poll_write_empty`] without sealing the storage.
    /// [`Flush`] writes out what the storage holds, if anything, as one
    /// unit, and then flushes `W`.
    /// Both report the errors of `W`'s [`Flush`].
    ///
    /// The unit being written runs in a [`CallSlot`] held inline, which
    /// makes the buffer `!Unpin`: pin it with `pin!` or `Box::pin`. Each poll
    /// lends the unit write a view of `W` and the bytes the storage holds. A
    /// write or flush cut short leaves it running, and the next write or
    /// flush finishes it before anything else; the storage does not change
    /// meanwhile. When the unit write fails, its error is returned and the
    /// storage keeps its bytes. The next nonempty write or flush retries
    /// them as a new unit, which `W` accepts only if the failed write put
    /// nothing out ([`WriteUnit`]).
    ///
    /// Dropping the buffer discards the bytes the storage holds: flush
    /// first to write them. A unit write still running is dropped with it,
    /// which cancels it as `W`'s operation defines, for example by giving up
    /// the stream it was writing to.
    pub struct UnitWriteBuffer<W, B>
    where
        W: Receiver,
        W::Family: WriteUnit,
    {
        #[pin]
        sink: W,
        storage: B,
        filled: usize,
        // Stays sealed across suspension and failure, even when the
        // completed operation has already left the slot.
        sealed: bool,
        #[pin]
        slot: CallSlot<WithPayload<W::Family>, <W::Family as WriteUnit>::WritePayload>,
    }
}

impl<W, B> UnitWriteBuffer<W, B>
where
    W: Receiver<Family: WriteUnit>,
    B: AsRef<[u8]> + AsMut<[u8]>,
{
    /// Buffer the writes to `sink` in `storage`, whose length is the most a
    /// unit holds. `storage` must keep its length while the buffer holds it.
    ///
    /// # Errors
    ///
    /// Fails when `storage` is empty, handing back `sink` and `storage`.
    pub fn new(sink: W, storage: B) -> Result<Self, ZeroCapacityError<W, B>> {
        if storage.as_ref().is_empty() {
            return ZeroCapacitySnafu { sink, storage }.fail();
        }
        Ok(Self {
            sink,
            storage,
            filled: 0,
            sealed: false,
            slot: CallSlot::new(),
        })
    }

    /// The bytes accepted and not yet written out.
    pub fn buffer(&self) -> &[u8] {
        let storage = self.storage.as_ref();
        &storage[..self.filled.min(storage.len())]
    }

    /// The most bytes one unit holds: the length of the storage.
    pub fn capacity(&self) -> usize {
        self.storage.as_ref().len()
    }
}

impl<W, B> UnitWriteBuffer<W, B>
where
    W: Receiver<Family: WriteUnit>,
{
    /// Borrow the sink.
    pub const fn get_ref(&self) -> &W {
        &self.sink
    }

    /// Borrow the sink mutably.
    pub fn get_mut(&mut self) -> &mut W {
        &mut self.sink
    }

    /// Borrow the pinned sink.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut W> {
        self.project().sink
    }

    /// Return the sink and the storage. The storage holds no unwritten
    /// bytes here, since only a pinned buffer accepts any.
    pub fn into_parts(self) -> UnitWriteBufferParts<W, B> {
        UnitWriteBufferParts {
            sink: self.sink,
            storage: self.storage,
        }
    }
}

impl<W, B> UnitWriteBuffer<W, B>
where
    W: Receiver<Family: WriteUnit>,
    B: AsRef<[u8]>,
{
    /// Finish the unit write running in the slot. Without one, start one
    /// when `due`, and run it to completion. A completed unit empties the
    /// storage; a failed one leaves it as it is.
    fn poll_unit(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        due: bool,
    ) -> Poll<Result<(), <W::Family as Flush>::Error>> {
        let this = self.project();
        *this.sealed |= due;
        if !*this.sealed {
            return Poll::Ready(Ok(()));
        }
        let storage: &B = this.storage;
        let storage = storage.as_ref();
        // `filled` is counted within the storage's length; the bound only
        // guards a storage that changed its length against its contract.
        let payload = &storage[..(*this.filled).min(storage.len())];
        let view = pin!(WithPayloadView::new(this.sink.view(), payload));
        // An empty write may resume a running unit, but leaves a failed
        // unit sealed for the next nonempty write or flush.
        if let Some(result) = ready!(this.slot.poll_with(view, cx, |_| {
            due.then(<W::Family as WriteUnit>::write_payload)
        })) {
            result?;
            *this.filled = 0;
            *this.sealed = false;
        }
        Poll::Ready(Ok(()))
    }
}

impl<W, B> fmt::Debug for UnitWriteBuffer<W, B>
where
    W: Receiver<Family: WriteUnit>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnitWriteBuffer")
            .field("filled", &self.filled)
            .field("slot", &self.slot)
            .finish_non_exhaustive()
    }
}

nitori_call::direct_receiver!(impl [W: Receiver<Family: WriteUnit>, B] for UnitWriteBuffer<W, B>);

/// Copies nonempty input into the storage's free room, writing out a full
/// buffer as one unit first.
impl<W, B> Write<()> for Direct<UnitWriteBuffer<W, B>>
where
    W: Receiver<Family: WriteUnit>,
    B: AsRef<[u8]> + AsMut<[u8]>,
{
    type Error = <W::Family as Flush>::Error;
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        input: &mut I,
        (): &(),
    ) -> Poll<Result<Option<WriteSegment<()>>, Self::Error>>
    where
        Self: 'v,
    {
        let mut buffer = host.get_pin_mut();
        let empty = !input.has_remaining();
        let due = !empty && (buffer.sealed || buffer.filled >= buffer.capacity());
        ready!(buffer.as_mut().poll_unit(cx, due))?;
        let this = buffer.project();
        if empty {
            return W::Family::poll_write_empty(pin!(this.sink.view()), cx).map_ok(|()| None);
        }
        let storage = this.storage.as_mut();
        let start = (*this.filled).min(storage.len());
        let room = &mut storage[start..];
        let count = room.len().min(input.remaining());
        input.copy_to_slice(&mut room[..count]);
        *this.filled = start + count;
        // Invariant: a finished unit leaves the nonempty storage empty, and
        // an unfinished one returned above, so there was room.
        debug_assert!(count > 0, "a nonempty write found no room");
        Poll::Ready(Ok(
            NonZeroUsize::new(count).map(|count| WriteSegment { count, report: () })
        ))
    }
}

/// Writes out what the storage holds as one unit, then flushes the sink.
impl<W, B> Flush for Direct<UnitWriteBuffer<W, B>>
where
    W: Receiver<Family: WriteUnit>,
    B: AsRef<[u8]>,
{
    type Error = <W::Family as Flush>::Error;
    fn poll_flush<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), Self::Error>>
    where
        Self: 'v,
    {
        let mut buffer = host.get_pin_mut();
        let holds = buffer.filled > 0;
        ready!(buffer.as_mut().poll_unit(cx, holds))?;
        let sink = buffer.project().sink;
        <W::Family as Flush>::poll_flush(pin!(sink.view()), cx)
    }
}

// The buffer is a sink of its own: it writes and flushes, reads nothing, and
// takes no items, which would pass the bytes it holds.
crate::declare_capabilities!(for [W: Receiver<Family: WriteUnit>, B] Direct<UnitWriteBuffer<W, B>>, inner W::Family {
    Write: own,
    Flush: own,
    WriteLent: none,
    Read: none,
    ReadChunk: none,
    Skip: none,
    AtEnd: none,
    ExactLen: none,
    ReceiveItem: none,
    SendItem: none,
});
