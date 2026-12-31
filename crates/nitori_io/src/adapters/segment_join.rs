//! Read the segments of a source as one stream.
use core::{
    fmt,
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{CallSlot, Receiver, ReceiverFamily, Segmented};

pin_project_lite::pin_project! {
    /// A source whose segments read as one stream: before each read, chunk
    /// read, skip and end query, the source moves into its next segment
    /// when the current one is used up, with [`Segmented::poll_ready`], and
    /// then answers the operation itself. A single [`Skip`](crate::Skip)
    /// poll reports a `usize` step within one segment. Use
    /// [`skip_exact`](crate::calls::skip_exact) to span segments.
    ///
    /// What an operation returns, and how the stream ends or fails, is the
    /// source's own: the errors are those of `G`, which take the error of
    /// moving into the next segment through `From`.
    ///
    /// The operation moving into the next segment runs in a [`CallSlot`],
    /// `S`, which outlives each view of the source: one cut short when the
    /// capability operation is dropped continues with the next. The slot is
    /// either held inline, with [`new`](Self::new), which makes this source
    /// `!Unpin`, or borrowed already pinned from its holder, with
    /// [`borrowing`](Self::borrowing). Neither allocates. Only the
    /// capabilities that read are offered: [`ExactLen`](crate::ExactLen) is
    /// not, since the source knows at most what is left of its current
    /// segment, and neither are writes.
    pub struct SegmentJoin<IO, S> {
        #[pin]
        io: IO,
        #[pin]
        slot: S,
    }
}

impl<IO, G> SegmentJoin<IO, CallSlot<G, G::NextSegment>>
where
    IO: Receiver<Family = G>,
    G: Segmented,
{
    /// Wrap `io` with a slot of its own.
    pub const fn new(io: IO) -> Self {
        Self {
            io,
            slot: CallSlot::new(),
        }
    }
}

impl<'s, IO, G: Segmented> SegmentJoin<IO, Pin<&'s mut CallSlot<G, G::NextSegment>>> {
    /// Wrap `io`, running its moves into the next segment in the caller's
    /// pinned `slot`. A move running in the slot continues before the next
    /// operation, so the slot must belong to the same source as `io`. A slot
    /// of another source runs that source's move on `io`: no undefined
    /// behavior and no panic, but the segment bounds of both sources go
    /// wrong.
    pub const fn borrowing(io: IO, slot: Pin<&'s mut CallSlot<G, G::NextSegment>>) -> Self {
        Self { io, slot }
    }
}

impl<IO, S> SegmentJoin<IO, S> {
    /// Borrow the inner IO.
    pub const fn get_ref(&self) -> &IO {
        &self.io
    }

    /// Borrow the inner IO mutably.
    pub fn get_mut(&mut self) -> &mut IO {
        &mut self.io
    }

    /// Borrow the pinned inner IO.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut IO> {
        self.project().io
    }

    /// Return the inner IO. A slot of its own is empty here, since only a
    /// pinned source runs operations in it; a borrowed slot keeps its
    /// running operation.
    pub fn into_inner(self) -> IO {
        self.io
    }
}

impl<IO, S: fmt::Debug> fmt::Debug for SegmentJoin<IO, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SegmentJoin")
            .field("slot", &self.slot)
            .finish_non_exhaustive()
    }
}

/// The family of a [`SegmentJoin`] over a source of `G`.
pub struct Joined<G>(PhantomData<fn(G) -> G>);

impl<G: Segmented> ReceiverFamily for Joined<G> {
    type ReceiverView<'v>
        = SegmentJoin<G::ReceiverView<'v>, Pin<&'v mut CallSlot<G, G::NextSegment>>>
    where
        Self: 'v;
}

impl<R, G> Receiver for SegmentJoin<R, CallSlot<G, G::NextSegment>>
where
    R: Receiver<Family = G>,
    G: Segmented,
{
    type Family = Joined<G>;

    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        SegmentJoin {
            io: this.io.view(),
            slot: this.slot,
        }
    }
}

impl<R, G> Receiver for SegmentJoin<R, Pin<&mut CallSlot<G, G::NextSegment>>>
where
    R: Receiver<Family = G>,
    G: Segmented,
{
    type Family = Joined<G>;

    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        SegmentJoin {
            io: this.io.view(),
            slot: this.slot.as_deref_mut(),
        }
    }
}

impl<'v, G: Segmented + 'v>
    SegmentJoin<G::ReceiverView<'v>, Pin<&'v mut CallSlot<G, G::NextSegment>>>
{
    /// Move into the next segment if the current one is used up, then run
    /// `operation` with `argument` on the source.
    fn poll_joined<A, T, E: From<G::NextSegmentError>>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        argument: A,
        operation: impl FnOnce(Pin<&mut G::ReceiverView<'v>>, &mut Context<'_>, A) -> Poll<Result<T, E>>,
    ) -> Poll<Result<T, E>> {
        let this = self.project();
        let mut io = this.io;
        ready!(G::poll_ready(this.slot.as_deref_mut(), io.as_mut(), cx))?;
        operation(io, cx, argument)
    }

    /// Move into the next segment if the current one is used up, then run
    /// the end query `operation` on the source.
    fn poll_joined_at_end<E: From<G::NextSegmentError>>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        operation: impl FnOnce(Pin<&mut G::ReceiverView<'v>>, &mut Context<'_>) -> Poll<Result<bool, E>>,
    ) -> Poll<Result<bool, E>> {
        self.poll_joined(cx, (), |io, cx, ()| operation(io, cx))
    }
}

// Every reading capability first moves into the next segment when due. The
// source's remaining length covers its current segment only, nothing is
// written or flushed, and items are no part of the joined stream.
crate::declare_capabilities!(for [G: Segmented] Joined<G>, inner G {
    Read: with(poll_joined)
        where [<G as crate::Read>::Error: From<<G as Segmented>::NextSegmentError>],
    ReadChunk: with(poll_joined)
        where [<G as crate::Read>::Error: From<<G as Segmented>::NextSegmentError>],
    Skip: with(poll_joined)
        where [<G as crate::Read>::Error: From<<G as Segmented>::NextSegmentError>],
    AtEnd: with(poll_joined_at_end)
        where [<G as crate::AtEnd>::RemainderError: From<<G as Segmented>::NextSegmentError>],
    ExactLen: none,
    Write: none,
    WriteLent: none,
    Flush: none,
    ReceiveItem: none,
    SendItem: none,
});
