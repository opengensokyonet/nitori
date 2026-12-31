//! Length-delimited payloads and sources encoded as values.
//!
//! Use [`BoundedPayload`] to read exactly the declared region and [`encode_payload`]
//! to check a value against its declared length while writing it.
//!
//! # Copying from a source
//!
//! A source written out as the bytes of a value, one wrapper for each
//! pairing of the source's and the sink's capabilities, as the copies of
//! `nitori_io::calls` pair them.
//!
//! Wrap the source to choose how its bytes reach the sink: [`Chunks`] when
//! the source hands out owned chunks ([`ReadChunk`]) and the sink accepts
//! bytes ([`Write`]), [`Fill`] when the sink lends its storage
//! ([`WriteLent`]) to a source that reads into it ([`Read`]) and can
//! answer whether it has reached EOF ([`AtEnd`]), and
//! [`Buffered`], through a buffer of the caller's, when both only read and
//! accept bytes. A bare source is not a value: which of the three it would
//! take cannot be told from it, and a crate that keeps a source in a type of
//! its own encodes that type as it chooses.
//!
//! Each wrapper copies until the source ends, so bound the source to the
//! bytes it is to contribute first, such as with
//! [`ReadLimit`](nitori_io::adapters::ReadLimit). The payload's length is
//! the source's exact remaining length: each wrapper provides an access of
//! the family [`Measurable`], which tells the source's end ([`AtEnd`]) and
//! exact remaining length ([`ExactLen`]), in the source's length type and
//! with its remainder error, and reads nothing, so the wrapper is not a
//! source. Ask it with
//! [`remaining_len`](nitori_io::ExactLenExt::remaining_len); the question
//! consumes no bytes.
//!
//! As in the copies, the bytes are written with the metadata they were read
//! with as their write options: the sink takes the source's metadata
//! type, `()` for a source without metadata. Wrap a sink that takes other
//! options in [`MappedOptions`](nitori_io::adapters::MappedOptions) with a
//! [`MapOptions`](nitori_io::adapters::MapOptions) mapping or
//! [`FixedOptions`](nitori_io::adapters::FixedOptions).
mod read;
mod write;
pub use read::{
    BoundedPayload, DecodePayloadValue, DecodeToEnd, DecodeToEndError, Finish, PayloadAccess,
    PayloadError, PayloadLimit, PayloadMode, PayloadRemainder, PayloadSource, PayloadView, Staged,
};
pub use write::{EncodePayloadError, ShortPayloadError, encode_payload};

use crate::EncodeOn;
use core::{
    future::Future,
    marker::PhantomData,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, ReceiverAccess, ReceiverFamily, ViewProjection, project_access,
};
use nitori_io::{
    AtEnd, Combine, ExactLen, Read, ReadChunk, Write, WriteLent,
    calls::{
        CopyBufferedError, CopyChunksError, CopyIntoLentError, CopyTotal, copy_buffered,
        copy_chunks, copy_into_lent,
    },
};

/// A source written out by writing its chunks, of at most `chunk_maximum`
/// bytes each: a source that hands out owned chunks ([`ReadChunk`]) into a
/// sink that accepts bytes ([`Write`]). Shared chunks, such as `Bytes`,
/// reach the sink without being copied.
///
/// Ask the payload length through the access it provides ([`Measurable`]);
/// it is not a [`KnownLen`](nitori_io::KnownLen) value.
///
/// ```compile_fail,E0277
/// use core::num::NonZeroUsize;
/// use nitori_call::ReceiverAccess;
/// use nitori_codec::payload::Chunks;
/// use nitori_io::{ExactLen, ExactLenExt as _, KnownLen};
///
/// fn require_known(_: &impl KnownLen) {}
/// fn check<A: ReceiverAccess<Family: ExactLen>>(source: A) {
///     let mut payload: Chunks<A> = Chunks { source, chunk_maximum: NonZeroUsize::MIN };
///     drop(payload.remaining_len());
///     require_known(&payload);
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Chunks<A> {
    /// The source.
    pub source: A,
    /// The largest chunk to take from the source at once.
    pub chunk_maximum: NonZeroUsize,
}

/// A source written out by reading it into storage the sink lends
/// ([`WriteLent`]), at most `chunk_maximum` bytes for each loan: a source
/// that reads into a buffer ([`Read`]) without an intermediate copy.
/// If the sink fills up, the source reports whether it has reached EOF
/// ([`AtEnd`]) without consuming bytes.
///
/// Ask the payload length through the access it provides ([`Measurable`]);
/// it is not a [`KnownLen`](nitori_io::KnownLen) value.
///
/// ```compile_fail,E0277
/// use core::num::NonZeroUsize;
/// use nitori_call::ReceiverAccess;
/// use nitori_codec::payload::Fill;
/// use nitori_io::{ExactLen, ExactLenExt as _, KnownLen};
///
/// fn require_known(_: &impl KnownLen) {}
/// fn check<A: ReceiverAccess<Family: ExactLen>>(source: A) {
///     let mut payload: Fill<A> = Fill { source, chunk_maximum: NonZeroUsize::MIN };
///     drop(payload.remaining_len());
///     require_known(&payload);
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Fill<A> {
    /// The source.
    pub source: A,
    /// The largest loan to ask the sink for at once.
    pub chunk_maximum: NonZeroUsize,
}

/// A source written out through `buffer`: a source that reads ([`Read`])
/// into a sink that accepts bytes ([`Write`]), when neither lends nor hands
/// out chunks. An empty buffer fails with no progress possible.
///
/// Ask the payload length through the access it provides ([`Measurable`]);
/// it is not a [`KnownLen`](nitori_io::KnownLen) value.
///
/// ```compile_fail,E0277
/// use nitori_call::ReceiverAccess;
/// use nitori_codec::payload::Buffered;
/// use nitori_io::{ExactLen, ExactLenExt as _, KnownLen};
///
/// fn require_known(_: &impl KnownLen) {}
/// fn check<A: ReceiverAccess<Family: ExactLen>>(source: A) {
///     let mut payload: Buffered<A, [u8; 8]> = Buffered { source, buffer: [0u8; 8] };
///     drop(payload.remaining_len());
///     require_known(&payload);
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Buffered<A, B> {
    /// The source.
    pub source: A,
    /// The buffer the bytes pass through.
    pub buffer: B,
}

impl<'x, A, S, M> EncodeOn<&'x mut S> for Chunks<A>
where
    A: ReceiverAccess<Family: ReadChunk<Metadata = M>>,
    M: Combine,
    S: ReceiverAccess<Family: Write<M, Report: Combine>>,
{
    type Output = CopyTotal<M, <S::Family as Write<M>>::Report>;
    type Error = CopyChunksError<<A::Family as Read>::Error, <S::Family as Write<M>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(mut self, sink: &'x mut S) -> Self::EncodingOn {
        async move { copy_chunks(&mut self.source, sink, self.chunk_maximum).await }
    }
}

impl<'x, A, S, M> EncodeOn<&'x mut S> for Fill<A>
where
    A: ReceiverAccess<Family: Read<Metadata = M> + AtEnd>,
    M: Combine + Clone,
    S: ReceiverAccess<Family: WriteLent<M>>,
    <S::Family as Write<M>>::Report: Combine,
{
    type Output = CopyTotal<M, <S::Family as Write<M>>::Report>;
    type Error = CopyIntoLentError<
        <A::Family as Read>::Error,
        <S::Family as Write<M>>::Error,
        <A::Family as AtEnd>::RemainderError,
    >;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(mut self, sink: &'x mut S) -> Self::EncodingOn {
        async move { copy_into_lent(&mut self.source, sink, self.chunk_maximum).await }
    }
}

impl<'x, A, B, S, M> EncodeOn<&'x mut S> for Buffered<A, B>
where
    A: ReceiverAccess<Family: Read<Metadata = M>>,
    M: Combine,
    B: AsMut<[u8]>,
    S: ReceiverAccess<Family: Write<M, Report: Combine>>,
{
    type Output = CopyTotal<M, <S::Family as Write<M>>::Report>;
    type Error = CopyBufferedError<<A::Family as Read>::Error, <S::Family as Write<M>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(mut self, sink: &'x mut S) -> Self::EncodingOn {
        async move { copy_buffered(&mut self.source, sink, self.buffer.as_mut()).await }
    }
}

/// The family of the access a payload wrapper provides: the views of its
/// source's family `F`, which tell only the source's end ([`AtEnd`]) and
/// exact remaining length ([`ExactLen`]). It has no capability to read, so
/// the wrapper is not a source.
///
/// ```compile_fail,E0277
/// use core::num::NonZeroUsize;
/// use nitori_call::ReceiverAccess;
/// use nitori_codec::{Decode as _, payload::Chunks};
/// use nitori_io::Read;
///
/// async fn read<A: ReceiverAccess<Family: Read<Metadata = ()>>>(source: A) {
///     let mut payload = Chunks { source, chunk_maximum: NonZeroUsize::MIN };
///     let _ = payload.decode::<[u8; 1]>().await;
/// }
/// ```
pub struct Measurable<F>(PhantomData<fn(F) -> F>);

impl<F: ReceiverFamily> ReceiverFamily for Measurable<F> {
    type ReceiverView<'v>
        = F::ReceiverView<'v>
    where
        Self: 'v;
}

nitori_io::declare_capabilities!(for [F: ReceiverFamily] Measurable<F>, inner F {
    Read: none,
    ReadChunk: none,
    Skip: none,
    AtEnd: own,
    ExactLen: own,
    Write: none,
    WriteLent: none,
    Flush: none,
    ReceiveItem: none,
    SendItem: none,
});

/// The source's end.
impl<F: AtEnd> AtEnd for Measurable<F> {
    type RemainderError = F::RemainderError;
    fn poll_at_end<'v>(
        source: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, F::RemainderError>>
    where
        Self: 'v,
    {
        F::poll_at_end(source, cx)
    }
}

/// The source's exact remaining length, in the source's own length type.
impl<F: ExactLen> ExactLen for Measurable<F> {
    type Length = F::Length;
    fn poll_remaining_len<'v>(
        source: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<F::Length, F::RemainderError>>
    where
        Self: 'v,
    {
        F::poll_remaining_len(source, cx)
    }
}

/// The source's view, as a view of [`Measurable`].
struct AsSource;

impl<F: ReceiverFamily> ViewProjection<F> for AsSource {
    /// No state: the projection keeps the view as it is.
    type State = [(); 0];
    type Family = Measurable<F>;
    fn project<'v>(
        view: F::ReceiverView<'v>,
        _: &'v mut [(); 0],
    ) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        F: 'v,
        Self::Family: 'v,
    {
        view
    }
}

/// The access to the source, which tells only its end and length.
macro_rules! provide_source {
    ($([$($g:tt)*] $ty:ty;)+) => {$(
        impl<$($g)*> ProvideAccess for $ty
        where
            A: ReceiverAccess,
        {
            type AccessFamily = Measurable<Lent<A::Family>>;
            type Lentness = <A as ProvideAccess>::Lentness;
            fn access_plan<'a>(
                &'a mut self,
            ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
                // `&mut []` borrows an empty array for `'static`: the
                // projection has no state to borrow.
                project_access::<_, AsSource>(&mut self.source, &mut [])
            }
        }
    )+};
}
provide_source! {
    [A] Chunks<A>;
    [A] Fill<A>;
    [A, B] Buffered<A, B>;
}
