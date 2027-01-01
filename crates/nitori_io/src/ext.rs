//! Synchronous capability polls on receivers.
use crate::{
    AtEnd, ChunkSegment, ExactLen, Filled, Flush, LentBuffer, LentOutcome, Read, ReadChunk,
    ReadSegment, Skip, Write, WriteLent, WriteSegment,
};
use bytes::{Buf, BufMut};
use core::{
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::Receiver;

/// Poll a receiver's end and length queries without consuming any bytes.
pub trait PollAtEndExt: Receiver
where
    Self::Family: AtEnd,
{
    /// Make one [`AtEnd::poll_at_end`] query.
    fn poll_at_end(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, <Self::Family as AtEnd>::RemainderError>> {
        Self::Family::poll_at_end(core::pin::pin!(self.view()), cx)
    }

    /// Make one [`ExactLen::poll_remaining_len`] query.
    #[allow(clippy::type_complexity)]
    fn poll_remaining_len(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<<Self::Family as ExactLen>::Length, <Self::Family as AtEnd>::RemainderError>>
    where
        Self::Family: ExactLen,
    {
        Self::Family::poll_remaining_len(core::pin::pin!(self.view()), cx)
    }
}
impl<H: Receiver + ?Sized> PollAtEndExt for H where H::Family: AtEnd {}

/// Poll reads and skips on a receiver.
pub trait PollReadExt: Receiver
where
    Self::Family: Read,
{
    /// Poll once for a segment to append to `out`.
    fn poll_read<B: BufMut + ?Sized>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut B,
    ) -> Poll<ReadResult<Self::Family>> {
        Self::Family::poll_read(core::pin::pin!(self.view()), cx, out)
    }
    /// Poll once for an owned chunk of at most `maximum` bytes.
    fn poll_read_chunk(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<ChunkResult<Self::Family>>
    where
        Self::Family: ReadChunk,
    {
        Self::Family::poll_read_chunk(core::pin::pin!(self.view()), cx, maximum)
    }

    /// Make one [`Skip::poll_skip`] request, including when `maximum` is zero.
    fn poll_skip(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        maximum: usize,
    ) -> Poll<Result<Option<usize>, <Self::Family as Read>::Error>>
    where
        Self::Family: Skip,
    {
        Self::Family::poll_skip(core::pin::pin!(self.view()), cx, maximum)
    }
}
impl<H: Receiver + ?Sized> PollReadExt for H where H::Family: Read {}

/// Poll a receiver's flush independently of its write capabilities.
pub trait PollFlushExt: Receiver
where
    Self::Family: Flush,
{
    /// Make one [`Flush::poll_flush`] request.
    fn poll_flush(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), <Self::Family as Flush>::Error>> {
        Self::Family::poll_flush(core::pin::pin!(self.view()), cx)
    }
}
impl<H: Receiver + ?Sized> PollFlushExt for H where H::Family: Flush {}

/// Poll writes on a receiver with options of type `O`.
pub trait PollWriteExt<O>: Receiver
where
    Self::Family: Write<O>,
{
    /// Poll once to write a segment from `input`.
    fn poll_write<B: Buf + ?Sized>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: &mut B,
        options: &O,
    ) -> Poll<WriteResult<Self::Family, O>> {
        Self::Family::poll_write(core::pin::pin!(self.view()), cx, input, options)
    }
    /// Poll once to fill storage lent by the sink.
    fn poll_write_lent<T, A, Fill>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wanted: NonZeroUsize,
        fill: Fill,
    ) -> Poll<WriteLentResult<Self::Family, O, T, A>>
    where
        Self::Family: WriteLent<O>,
        Fill: for<'l> FnOnce(
            &mut LentBuffer<<Self::Family as WriteLent<O>>::Buffer<'l>>,
        ) -> Result<Filled<T, O>, A>,
    {
        Self::Family::poll_write_lent(core::pin::pin!(self.view()), cx, wanted, fill)
    }
}
impl<H: Receiver + ?Sized, O> PollWriteExt<O> for H where H::Family: Write<O> {}

/// A segment or no progress, with the family's metadata and error types.
pub type ReadResult<F> = Result<Option<ReadSegment<<F as Read>::Metadata>>, <F as Read>::Error>;

/// A chunk or EOF, preserving the family's stable chunk, metadata and error
/// types.
pub type ChunkResult<F> = Result<
    Option<ChunkSegment<<F as ReadChunk>::Chunk, <F as Read>::Metadata>>,
    <F as Read>::Error,
>;

/// An accepted segment or no progress, with the family's report and error
/// types for the write options `O`.
pub type WriteResult<F, O> =
    Result<Option<WriteSegment<<F as Write<O>>::Report>>, <F as Write<O>>::Error>;

/// What a loan came to, or no byte accepted, with the family's report and
/// error types for the write options `O`.
pub type WriteLentResult<F, O, T, A> =
    Result<Option<LentOutcome<<F as Write<O>>::Report, T, A>>, <F as Write<O>>::Error>;
