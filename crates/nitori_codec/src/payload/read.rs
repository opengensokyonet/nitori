//! A length-delimited region with its own Whole value boundary.
use crate::{DecodeFrom, Poison, PoisonError, PoisonState, PoisonableError, Whole, staged::MapIo};
use bytes::{Buf, BufMut};
use core::{
    borrow::BorrowMut,
    future::Future,
    marker::PhantomData,
    num::NonZeroUsize,
    ops::SubAssign,
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{
    AccessMode, AccessOperation, AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess,
    ReceiverFamily, ViewProjection, project_access,
};
use nitori_io::{
    AtEnd, ByteLength, ChunkSegment, ExactLen, Infinite, Min, Read, ReadChunk, ReadSegment, Skip,
    prelude::*,
};
use snafu::{ResultExt as _, Snafu};

pin_project_lite::pin_project! {
    /// A region of a source with a declared byte length. Reads, chunk reads
    /// and skips stop at its boundary. Early EOF is [`PayloadError::Truncated`].
    /// [`ExactLen`] reports the declared remainder, even before it arrives.
    ///
    /// The region owns or borrows its [`PayloadLimit`]. Dropping it leaves
    /// the source at the last byte consumed. Use [`Self::finish`] to skip
    /// to the boundary, or [`Self::into_source`] after consuming it.
    #[must_use = "a payload not finished leaves its stream inside the payload"]
    #[derive(Debug)]
    pub struct BoundedPayload<S, L = usize, B = PayloadLimit<L>> {
        #[pin]
        io: S,
        limit: B,
        length: PhantomData<L>,
    }

}

impl<S, L: ByteLength> BoundedPayload<S, L> {
    /// The payload of `length` bytes that `io` is at the start of.
    pub const fn new(io: S, length: L) -> Self {
        Self {
            io,
            length: PhantomData,
            limit: PayloadLimit::new(length),
        }
    }
}

impl<'a, S, L: ByteLength> BoundedPayload<S, L, &'a mut PayloadLimit<L>> {
    /// Resume the region using its existing progress and poison state.
    pub const fn borrowing(io: S, limit: &'a mut PayloadLimit<L>) -> Self {
        Self {
            io,
            limit,
            length: PhantomData,
        }
    }
}

impl<S, L: ByteLength, B: BorrowMut<PayloadLimit<L>>> BoundedPayload<S, L, B> {
    /// The bytes of the payload not yet consumed.
    pub fn remaining(&self) -> L {
        self.limit.borrow().remaining()
    }

    /// Whether the source ended early, including after subsequent failures.
    pub fn truncated(&self) -> bool {
        self.limit.borrow().state == ReadState::Truncated
    }

    /// The stream, at the payload boundary, if nothing of the payload is left
    /// and reading it has not failed; otherwise the payload itself.
    ///
    /// # Errors
    ///
    /// The payload, when bytes of it are left or reading it failed.
    pub fn into_source(self) -> Result<S, Self> {
        let limit = self.limit.borrow();
        if limit.remaining.is_zero()
            && limit.state == ReadState::Open
            && limit.poison.check().is_ok()
        {
            Ok(self.io)
        } else {
            Err(self)
        }
    }

    /// Skips what is left of the payload and gives the stream back at the
    /// payload boundary.
    ///
    /// Cancellation drops the supplied source. With a borrowed source and
    /// limit, both retain their progress and skipping can resume.
    ///
    /// # Errors
    ///
    /// [`PayloadError`] when the stream fails or ends inside the payload,
    /// or reading it had already failed; the stream is then inside the
    /// payload and is not given back.
    pub async fn finish<How: AccessMode, E>(mut self) -> Result<S, PayloadError<E, L>>
    where
        for<'a> Finish<'a, L>:
            AccessOperation<&'a mut S, How, Output = Result<(), PayloadError<E, L>>>,
    {
        Finish(self.limit.borrow_mut()).run_on(&mut self.io).await?;
        Ok(self.io)
    }

    /// Reads a value of the payload.
    ///
    /// The value is read as a [`Whole`]: if it stops after it read some of
    /// its bytes, other reads on that payload fail with
    /// [`PayloadError::Interrupted`]. The unread bytes can still be
    /// skipped with [`Self::finish`].
    /// A decoding dropped before its first byte can be retried.
    ///
    /// # Errors
    ///
    /// The value's error.
    pub fn decode<'a, V, How: AccessMode>(
        &'a mut self,
    ) -> impl Future<Output = <DecodePayloadValue<'a, V, L> as AccessOperation<&'a mut S, How>>::Output>
    where
        DecodePayloadValue<'a, V, L>: AccessOperation<&'a mut S, How>,
    {
        DecodePayloadValue {
            limit: self.limit.borrow_mut(),
            value: PhantomData,
        }
        .run_on(&mut self.io)
    }

    /// Reads a value of the payload as [`decode`](Self::decode) does, which
    /// must take all of what is left of it.
    ///
    /// # Errors
    ///
    /// [`DecodeToEndError`]: the value's error, or bytes of the payload
    /// left after it.
    pub fn decode_to_end<'a, V, How: AccessMode>(
        &'a mut self,
    ) -> impl Future<Output = <DecodeToEnd<'a, V, L> as AccessOperation<&'a mut S, How>>::Output>
    where
        DecodeToEnd<'a, V, L>: AccessOperation<&'a mut S, How>,
    {
        DecodeToEnd::<V, L>::new(self.limit.borrow_mut()).run_on(&mut self.io)
    }
}

impl<S, L: ByteLength, B> MapIo for BoundedPayload<S, L, B> {
    type Io = S;
    type With<U> = BoundedPayload<U, L, B>;

    fn map_io<U>(self, f: impl FnOnce(S) -> U) -> Self::With<U> {
        BoundedPayload {
            io: f(self.io),
            limit: self.limit,
            length: PhantomData,
        }
    }
}

/// A payload held with its stream receives through the stream, limited to
/// the rest of the payload.
impl<S: Receiver, L: ByteLength, B: BorrowMut<PayloadLimit<L>>> Receiver
    for BoundedPayload<S, L, B>
{
    type Family = PayloadSource<S::Family, L>;

    fn view<'a>(self: Pin<&'a mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'a>
    where
        Self::Family: 'a,
    {
        let this = self.project();
        PayloadView {
            parent: this.io.view(),
            state: this.limit.borrow_mut(),
        }
    }
}

impl<S: ReceiverAccess, L: ByteLength, B: BorrowMut<PayloadLimit<L>>> ProvideAccess
    for BoundedPayload<S, L, B>
{
    type AccessFamily = PayloadSource<Lent<S::Family>, L>;
    type Lentness = S::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, PayloadProjection<L>>(&mut self.io, self.limit.borrow_mut())
    }
}

/// Skips the unread bytes of a payload.
pub struct Finish<'a, L = usize>(&'a mut PayloadLimit<L>);

impl<S, L: ByteLength> AccessOperation<S> for Finish<'_, L>
where
    S: ReceiverAccess<Family: Skip<Count: Clone + PartialOrd + Min<L>>>,
    L: SubAssign<<<S::Family as Skip>::Count as Min<L>>::Output>
        + Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
    Infinite: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
{
    type Output = Result<(), PayloadError<<S::Family as Read>::Error, L>>;

    type RunningOn = impl Future<Output = Self::Output>;
    fn run_on(self, mut io: S) -> Self::RunningOn {
        async move {
            let io = &mut io;
            self.0.skip_to_end(io).await
        }
    }
}

/// The access a value receives when a [`Whole`] decoder reads a payload.
///
/// A bound on `P` for this access implies the [`Whole<P>`] bound of
/// [`DecodeToEnd`]. Use [`PayloadMode`] to choose between this whole-value
/// path and a staged [`BoundedPayload`] in an enclosing decoder.
pub type PayloadAccess<'v, 't, 'a, S, L = usize> =
    &'v mut crate::whole::TrackedAccess<'t, BoundedPayload<S, L, &'a mut PayloadLimit<L>>>;

/// The operation behind [`BoundedPayload::decode`]: decodes one value of a
/// payload.
pub struct DecodePayloadValue<'a, V, L = usize> {
    limit: &'a mut PayloadLimit<L>,
    value: PhantomData<fn() -> V>,
}

impl<S, V, E, L: ByteLength> AccessOperation<S> for DecodePayloadValue<'_, V, L>
where
    S: ReceiverAccess,
    Whole<V>: for<'a> DecodeFrom<BoundedPayload<S, L, &'a mut PayloadLimit<L>>, Error = E>,
{
    type Output = Result<V, E>;

    type RunningOn = impl Future<Output = Self::Output>;
    fn run_on(self, io: S) -> Self::RunningOn {
        async move {
            let Whole(value) =
                Whole::<V>::decode_from(BoundedPayload::borrowing(io, self.limit)).await?;
            Ok(value)
        }
    }
}

/// Decodes a value that must consume the rest of a payload.
pub struct DecodeToEnd<'a, V, L = usize> {
    limit: &'a mut PayloadLimit<L>,
    value: PhantomData<fn() -> V>,
}

impl<'a, V, L> DecodeToEnd<'a, V, L> {
    /// Decode the remaining region on an access supplied by value.
    pub fn new(limit: &'a mut PayloadLimit<L>) -> Self {
        Self {
            limit,
            value: PhantomData,
        }
    }
}

impl<S, V, E, L: ByteLength> AccessOperation<S> for DecodeToEnd<'_, V, L>
where
    S: ReceiverAccess,
    Whole<V>: for<'a> DecodeFrom<BoundedPayload<S, L, &'a mut PayloadLimit<L>>, Error = E>,
{
    type Output = Result<V, DecodeToEndError<E, L>>;

    type RunningOn = impl Future<Output = Self::Output>;
    fn run_on(self, io: S) -> Self::RunningOn {
        async move {
            let value = DecodePayloadValue::<V, L> {
                limit: self.limit,
                value: PhantomData,
            }
            .run_on(io)
            .await
            .context(decode_to_end_error::ValueSnafu)?;
            match PayloadRemainder::new(self.limit.remaining()) {
                None => Ok(value),
                Some(left) => Err(DecodeToEndError::Unread { left }),
            }
        }
    }
}

/// What is left of the payload. A [`BoundedPayload`] keeps it
/// to limit reads through its [`PayloadSource`].
#[derive(Debug)]
pub struct PayloadLimit<L = usize> {
    remaining: L,
    state: ReadState,
    poison: PoisonState,
}

impl<L: ByteLength> PayloadLimit<L> {
    /// A payload of `length` bytes.
    pub const fn new(length: L) -> Self {
        Self {
            remaining: length,
            state: ReadState::Open,
            poison: PoisonState::new(),
        }
    }

    /// Number of declared bytes still unread.
    pub fn remaining(&self) -> L {
        self.remaining.clone()
    }

    /// Abandon any interrupted value and skip to the payload boundary.
    /// The same limit records progress across cancellation.
    ///
    /// # Errors
    ///
    /// Returns the first source or truncation error, or [`PayloadError::Failed`]
    /// if a previous read failed.
    pub async fn skip_to_end<S>(
        &mut self,
        io: &mut S,
    ) -> Result<(), PayloadError<<S::Family as Read>::Error, L>>
    where
        S: ReceiverAccess<Family: Skip<Count: Clone + PartialOrd + Min<L>>>,
        L: SubAssign<<<S::Family as Skip>::Count as Min<L>>::Output>
            + Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
        Infinite: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
    {
        self.forget_values();
        BoundedPayload::borrowing(io, self).skip_to_end().await
    }

    /// Abandon interrupted values before skipping the rest of the payload.
    ///
    /// Use only after all decoders using this state have gone away, including
    /// any that access it through a temporary loan. Never resume decoding
    /// inside the abandoned value.
    pub fn forget_values(&mut self) {
        self.poison = PoisonState::new();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadState {
    Open,
    /// A read failed with the stream's own error.
    Failed,
    /// A read found the stream ended inside the payload.
    Truncated,
}

impl<L: ByteLength> PayloadLimit<L> {
    /// A failed source stays failed even when skipping abandons a value.
    fn check_read<E>(&self) -> Result<(), PayloadError<E, L>> {
        match self.state {
            ReadState::Open => self.poison.check().context(payload_error::InterruptedSnafu),
            ReadState::Failed | ReadState::Truncated => Err(PayloadError::Failed),
        }
    }

    // All three ways of advancing the cursor share the same accounting.
    fn poll<T, E>(
        &mut self,
        empty: bool,
        read: impl FnOnce() -> Poll<Result<Option<T>, E>>,
        spend: impl FnOnce(&mut L, &T),
    ) -> Poll<Result<Option<T>, PayloadError<E, L>>> {
        self.check_read()?;
        if self.remaining.is_zero() {
            return Poll::Ready(Ok(None));
        }
        match ready!(read()) {
            Ok(Some(segment)) => {
                spend(&mut self.remaining, &segment);
                Poll::Ready(Ok(Some(segment)))
            }
            Ok(None) if empty => Poll::Ready(Ok(None)),
            Ok(None) => {
                self.state = ReadState::Truncated;
                debug_assert!(!self.remaining.is_zero());
                Poll::Ready(Err(PayloadError::Truncated {
                    missing: PayloadRemainder(self.remaining()),
                }))
            }
            Err(source) => {
                self.state = ReadState::Failed;
                Poll::Ready(Err(PayloadError::Host { source }))
            }
        }
    }
}

/// A nonzero number of declared bytes still outstanding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PayloadRemainder<L = usize>(L);

impl<L: ByteLength> PayloadRemainder<L> {
    pub(super) fn new(count: L) -> Option<Self> {
        (!count.is_zero()).then_some(Self(count))
    }
    /// The outstanding byte count.
    pub fn get(&self) -> L {
        self.0.clone()
    }
}

impl<L: core::fmt::Display> core::fmt::Display for PayloadRemainder<L> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

/// Failures reading a payload through [`BoundedPayload`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum PayloadError<E, L = usize> {
    /// The source ended before the declared boundary.
    #[snafu(display("payload ended with {missing} bytes missing"))]
    Truncated {
        /// Bytes of the payload that did not arrive.
        missing: PayloadRemainder<L>,
    },
    /// The stream failed.
    #[snafu(display("could not read payload"))]
    Host {
        /// The stream's error.
        source: E,
    },
    /// Reading this payload has already failed.
    #[snafu(display("payload has already failed"))]
    Failed,
    /// A [`Whole`] value read from this payload stopped after it had read
    /// some of its bytes, or is still reading them: this read is not that
    /// value's. Once the value is gone, the rest of the payload can only be
    /// skipped with [`BoundedPayload::finish`].
    #[snafu(display("payload was left inside a value"))]
    Interrupted {
        /// Why the payload's values refused the read.
        source: PoisonError,
    },
}

impl<E, L> PayloadError<PoisonableError<E>, L> {
    /// The failure as one of the IO below the poisonable, or the refusal of
    /// the poison state.
    ///
    /// # Errors
    ///
    /// The refusal, when the failure is the poison state of the IO refusing.
    pub fn into_host(self) -> Result<PayloadError<E, L>, PoisonError> {
        Ok(match self {
            Self::Truncated { missing } => PayloadError::Truncated { missing },
            Self::Host { source } => PayloadError::Host {
                source: source.into_host()?,
            },
            Self::Failed => PayloadError::Failed,
            Self::Interrupted { source } => PayloadError::Interrupted { source },
        })
    }
}

/// The receiver family of a stream limited to a payload by a
/// [`PayloadLimit`].
pub struct PayloadSource<F, L = usize>(PhantomData<fn(F) -> F>, PhantomData<L>);

pin_project_lite::pin_project! {
    /// The view of a [`PayloadSource`]: the parent view, held by value, and
    /// the payload state.
    pub struct PayloadView<'v, F, L = usize>
    where
        F: ReceiverFamily,
        F: 'v,
    {
        #[pin]
        parent: F::ReceiverView<'v>,
        state: &'v mut PayloadLimit<L>,
    }
}

impl<F: ReceiverFamily, L: ByteLength> ReceiverFamily for PayloadSource<F, L> {
    type ReceiverView<'v>
        = PayloadView<'v, F, L>
    where
        Self: 'v;
}

/// The payload keeps the poison state of the [`Whole`] values read from it; the
/// poison state does not pass on to the stream.
impl<F: ReceiverFamily, L: ByteLength> Poison for PayloadSource<F, L> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        visit(&mut view.project().state.poison)
    }
}

struct PayloadProjection<L>(PhantomData<L>);

impl<F: ReceiverFamily, L: ByteLength> ViewProjection<F> for PayloadProjection<L> {
    type State = PayloadLimit<L>;
    type Family = PayloadSource<F, L>;

    fn project<'v>(
        parent: F::ReceiverView<'v>,
        state: &'v mut PayloadLimit<L>,
    ) -> PayloadView<'v, F, L>
    where
        F: 'v,
        Self::Family: 'v,
    {
        PayloadView { parent, state }
    }
}

// A short parent is a truncation error, so reading succeeds to EOF exactly
// when the rest of the payload has been read, even on a live stream.
impl<F: ReceiverFamily, L: ByteLength> AtEnd for PayloadSource<F, L> {
    type RemainderError = PoisonError;

    fn poll_at_end<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<bool, PoisonError>>
    where
        Self: 'v,
    {
        let state = view.project().state;
        Poll::Ready(state.poison.check().map(|()| state.remaining.is_zero()))
    }
}

impl<F: ReceiverFamily, L: ByteLength> ExactLen for PayloadSource<F, L> {
    type Length = L;

    fn poll_remaining_len<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<L, PoisonError>>
    where
        Self: 'v,
    {
        let state = view.project().state;
        Poll::Ready(state.poison.check().map(|()| state.remaining()))
    }
}

impl<F: Read, L: ByteLength> Read for PayloadSource<F, L> {
    type Error = PayloadError<F::Error, L>;
    type Metadata = F::Metadata;
    fn poll_read<'v, O: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        destination: &mut O,
    ) -> Poll<Result<Option<ReadSegment<F::Metadata>>, Self::Error>>
    where
        Self: 'v,
    {
        let view = host.project();
        let allowed = view.state.remaining.limit(destination.remaining_mut());
        view.state.poll(
            allowed == 0,
            || F::poll_read(view.parent, cx, &mut destination.limit(allowed)),
            |budget, segment| {
                let count = segment.count.get();
                assert!(count <= allowed, "read exceeded the requested capacity");
                budget.deduct(count);
            },
        )
    }
}

impl<F: ReadChunk, L: ByteLength> ReadChunk for PayloadSource<F, L> {
    type Chunk = F::Chunk;
    fn poll_read_chunk<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<Result<Option<ChunkSegment<F::Chunk, <F as Read>::Metadata>>, Self::Error>>
    where
        Self: 'v,
    {
        let view = host.project();
        let allowed = view.state.remaining.limit(maximum.get());
        view.state.poll(
            false,
            || {
                F::poll_read_chunk(
                    view.parent,
                    cx,
                    NonZeroUsize::new(allowed).unwrap_or(maximum),
                )
            },
            |budget, segment| {
                let count = segment.chunk.remaining();
                assert!(count > 0 && count <= allowed, "invalid read chunk length");
                budget.deduct(count);
            },
        )
    }
}

/// The smaller of a caller's maximum and the rest of the payload, as one
/// maximum for the parent.
#[derive(Clone)]
struct PayloadMaximum<M, L>(M, L);

impl<C, L, M: Min<C, Output = C>> Min<C> for PayloadMaximum<M, L>
where
    L: Min<C, Output = C>,
{
    type Output = C;
    fn min(self, rhs: C) -> C {
        Min::min(self.0, Min::min(self.1, rhs))
    }
}

/// Skips within the payload, answering EOF at its end without polling the
/// stream, as reads do; a stream that ends inside the payload is a
/// truncated payload. Each skip is bounded by the rest of the payload, so the
/// count, in the stream's own `Count`, fits it.
///
/// # Panics
///
/// Panics if the source reports more than either the caller's maximum
/// or the remaining payload length.
impl<F: Skip, L: ByteLength> Skip for PayloadSource<F, L>
where
    F::Count: Clone + PartialOrd + Min<L>,
    L: SubAssign<<F::Count as Min<L>>::Output> + Min<F::Count, Output = F::Count>,
{
    type Count = F::Count;
    fn poll_skip<'v, M: Min<F::Count, Output = F::Count> + Clone>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<F::Count>, Self::Error>>
    where
        Self: 'v,
    {
        let view = host.project();
        let remaining = view.state.remaining();
        let allowed = PayloadMaximum(maximum, remaining);
        view.state.poll(
            false,
            || {
                let skipped = ready!(F::poll_skip(view.parent, cx, allowed.clone()))?;
                if let Some(count) = &skipped {
                    // Check in the source's count type before narrowing to L.
                    assert!(
                        *count <= Min::min(allowed, count.clone()),
                        "skip exceeded the requested maximum"
                    );
                }
                Poll::Ready(Ok(skipped))
            },
            |budget, count| *budget -= Min::min(count.clone(), budget.clone()),
        )
    }
}

/// Failures of [`BoundedPayload::decode_to_end`]: of reading the value,
/// failing with `E`, or of the payload going on after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum DecodeToEndError<E, L = usize> {
    /// The value could not be read.
    #[snafu(display("could not read the value of the payload"))]
    Value {
        /// The value's failure.
        source: E,
    },
    /// Bytes follow the value within the payload.
    #[snafu(display("payload continues for {left} bytes after its value"))]
    Unread {
        /// How many.
        left: PayloadRemainder<L>,
    },
}

/// Select how an enclosing value decodes its payload. Keeping this choice
/// beside [`BoundedPayload`] lets other crates support both forms without
/// defining a local wrapper for a staged payload.
pub trait PayloadMode<A, L> {
    /// [`Staged`] for a bounded source, [`Whole<V>`] for a decoded value.
    type Mode;
}

/// Read only the enclosing header and keep the source for later reads.
pub struct Staged;

impl<S, L: ByteLength> PayloadMode<&mut S, L> for BoundedPayload<S, L> {
    type Mode = Staged;
}

impl<A: ReceiverAccess, L: ByteLength, V, E> PayloadMode<A, L> for V
where
    V: for<'v, 't, 'a> DecodeFrom<PayloadAccess<'v, 't, 'a, A, L>, Error = E>,
{
    type Mode = Whole<V>;
}
