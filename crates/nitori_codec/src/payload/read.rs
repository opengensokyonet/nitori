//! A length-delimited region with its own Whole value boundary.
use crate::{
    DecodeFrom, Poison, PoisonError, PoisonState, PoisonableError, Whole, Widen, staged::MapIo,
};
use bytes::{Buf, BufMut};
use core::{
    borrow::BorrowMut,
    future::Future,
    marker::PhantomData,
    num::{NonZeroU64, NonZeroUsize},
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{
    AccessMode, AccessOperation, AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess,
    ReceiverFamily, ViewProjection, project_access,
};
use nitori_io::{
    AtEnd, ChunkSegment, ExactLen, Infinite, Min, Read, ReadChunk, ReadSegment, Skip, prelude::*,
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
    pub struct Payload<S, B = PayloadLimit> {
        #[pin]
        io: S,
        limit: B,
    }

}

impl<S> Payload<S> {
    /// The payload of `length` bytes that `io` is at the start of.
    pub const fn new(io: S, length: u64) -> Self {
        Self {
            io,
            limit: PayloadLimit::new(length),
        }
    }
}

impl<'a, S> Payload<S, &'a mut PayloadLimit> {
    /// Resume the region using its existing progress and poison state.
    pub const fn borrowing(io: S, limit: &'a mut PayloadLimit) -> Self {
        Self { io, limit }
    }
}

impl<S, B: BorrowMut<PayloadLimit>> Payload<S, B> {
    /// The bytes of the payload not yet consumed.
    pub fn remaining(&self) -> u64 {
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
        if limit.remaining() == 0 && limit.state == ReadState::Open {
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
    pub async fn finish<How: AccessMode, E>(mut self) -> Result<S, PayloadError<E>>
    where
        for<'a> Finish<'a>: AccessOperation<&'a mut S, How, Output = Result<(), PayloadError<E>>>,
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
    ) -> impl Future<Output = <DecodePayloadValue<'a, V> as AccessOperation<&'a mut S, How>>::Output>
    where
        DecodePayloadValue<'a, V>: AccessOperation<&'a mut S, How>,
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
    ) -> impl Future<Output = <DecodeToEnd<'a, V> as AccessOperation<&'a mut S, How>>::Output>
    where
        DecodeToEnd<'a, V>: AccessOperation<&'a mut S, How>,
    {
        DecodeToEnd::<V>::new(self.limit.borrow_mut()).run_on(&mut self.io)
    }
}

impl<S, B> MapIo for Payload<S, B> {
    type Io = S;
    type With<U> = Payload<U, B>;

    fn map_io<U>(self, f: impl FnOnce(S) -> U) -> Self::With<U> {
        Payload {
            io: f(self.io),
            limit: self.limit,
        }
    }
}

/// A payload held with its stream receives through the stream, limited to
/// the rest of the payload.
impl<S: Receiver, B: BorrowMut<PayloadLimit>> Receiver for Payload<S, B> {
    type Family = PayloadSource<S::Family>;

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

impl<S: ReceiverAccess, B: BorrowMut<PayloadLimit>> ProvideAccess for Payload<S, B> {
    type AccessFamily = PayloadSource<Lent<S::Family>>;
    type Lentness = S::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, PayloadProjection>(&mut self.io, self.limit.borrow_mut())
    }
}

/// Skips the unread bytes of a payload.
pub struct Finish<'a>(&'a mut PayloadLimit);

impl<S> AccessOperation<S> for Finish<'_>
where
    S: ReceiverAccess<Family: Skip<Count: Clone + PartialOrd + Min<u64, Output = u64>>>,
    u64: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
    Infinite: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
{
    type Output = Result<(), PayloadError<<S::Family as Read>::Error>>;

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
/// For a protocol with both staged and whole-value implementations of
/// [`DecodeOn`](crate::DecodeOn), use a local newtype around [`Payload`]
/// for the staged payload. In the other implementation, put the bound
/// on the value `P` itself so Rust can prove the implementations disjoint:
/// `P: for<'v, 't, 'a> DecodeFrom<PayloadAccess<'v, 't, 'a, S>, Error = E>`.
/// This implies the [`Whole<P>`] bound of [`DecodeToEnd`]. Here `S` is the
/// access passed by value to [`AccessOperation::run_on`].
pub type PayloadAccess<'v, 't, 'a, S> =
    &'v mut crate::whole::TrackedAccess<'t, Payload<S, &'a mut PayloadLimit>>;

/// The operation behind [`Payload::decode`]: decodes one value of a
/// payload.
pub struct DecodePayloadValue<'a, V> {
    limit: &'a mut PayloadLimit,
    value: PhantomData<fn() -> V>,
}

impl<S, V, E> AccessOperation<S> for DecodePayloadValue<'_, V>
where
    S: ReceiverAccess,
    Whole<V>: for<'a> DecodeFrom<Payload<S, &'a mut PayloadLimit>, Error = E>,
{
    type Output = Result<V, E>;

    type RunningOn = impl Future<Output = Self::Output>;
    fn run_on(self, io: S) -> Self::RunningOn {
        async move {
            let Whole(value) = Whole::<V>::decode_from(Payload::borrowing(io, self.limit)).await?;
            Ok(value)
        }
    }
}

/// Decodes a value that must consume the rest of a payload.
pub struct DecodeToEnd<'a, V> {
    limit: &'a mut PayloadLimit,
    value: PhantomData<fn() -> V>,
}

impl<'a, V> DecodeToEnd<'a, V> {
    /// Decode the remaining region on an access supplied by value.
    pub fn new(limit: &'a mut PayloadLimit) -> Self {
        Self {
            limit,
            value: PhantomData,
        }
    }
}

impl<S, V, E> AccessOperation<S> for DecodeToEnd<'_, V>
where
    S: ReceiverAccess,
    Whole<V>: for<'a> DecodeFrom<Payload<S, &'a mut PayloadLimit>, Error = E>,
{
    type Output = Result<V, DecodeToEndError<E>>;

    type RunningOn = impl Future<Output = Self::Output>;
    fn run_on(self, io: S) -> Self::RunningOn {
        async move {
            let value = DecodePayloadValue::<V> {
                limit: self.limit,
                value: PhantomData,
            }
            .run_on(io)
            .await
            .context(decode_to_end_error::ValueSnafu)?;
            match NonZeroU64::new(self.limit.remaining()) {
                None => Ok(value),
                Some(left) => Err(DecodeToEndError::Unread { left }),
            }
        }
    }
}

/// What is left of the payload. A [`Payload`] keeps it
/// to limit reads through its [`PayloadSource`].
#[derive(Debug)]
pub struct PayloadLimit {
    remaining: u64,
    state: ReadState,
    poison: PoisonState,
}

impl PayloadLimit {
    /// A payload of `length` bytes.
    pub const fn new(length: u64) -> Self {
        Self {
            remaining: length,
            state: ReadState::Open,
            poison: PoisonState::new(),
        }
    }

    /// Number of declared bytes still unread.
    pub const fn remaining(&self) -> u64 {
        self.remaining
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
    ) -> Result<(), PayloadError<<S::Family as Read>::Error>>
    where
        S: ReceiverAccess<Family: Skip<Count: Clone + PartialOrd + Min<u64, Output = u64>>>,
        u64: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
        Infinite: Min<<S::Family as Skip>::Count, Output = <S::Family as Skip>::Count>,
    {
        self.forget_values();
        Payload::borrowing(io, self).skip_to_end().await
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

impl PayloadLimit {
    /// A failed source stays failed even when skipping abandons a value.
    fn check_read<E>(&self) -> Result<(), PayloadError<E>> {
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
        count: impl FnOnce(&T) -> u64,
    ) -> Poll<Result<Option<T>, PayloadError<E>>> {
        self.check_read()?;
        let Some(missing) = NonZeroU64::new(self.remaining) else {
            return Poll::Ready(Ok(None));
        };
        match ready!(read()) {
            Ok(Some(segment)) => {
                let used = count(&segment);
                assert!(
                    used <= self.remaining,
                    "read exceeded the remaining payload"
                );
                self.remaining -= used;
                Poll::Ready(Ok(Some(segment)))
            }
            Ok(None) if empty => Poll::Ready(Ok(None)),
            Ok(None) => {
                self.state = ReadState::Truncated;
                Poll::Ready(Err(PayloadError::Truncated { missing }))
            }
            Err(source) => {
                self.state = ReadState::Failed;
                Poll::Ready(Err(PayloadError::Host { source }))
            }
        }
    }
}

/// Failures reading a payload through [`Payload`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum PayloadError<E> {
    /// The source ended before the declared boundary.
    #[snafu(display("payload ended with {missing} bytes missing"))]
    Truncated {
        /// Bytes of the payload that did not arrive.
        missing: NonZeroU64,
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
    /// skipped with [`Payload::finish`].
    #[snafu(display("payload was left inside a value"))]
    Interrupted {
        /// Why the payload's values refused the read.
        source: PoisonError,
    },
}

impl<E> PayloadError<PoisonableError<E>> {
    /// The failure as one of the IO below the poisonable, or the refusal of
    /// the poison state.
    ///
    /// # Errors
    ///
    /// The refusal, when the failure is the poison state of the IO refusing.
    pub fn into_host(self) -> Result<PayloadError<E>, PoisonError> {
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
pub struct PayloadSource<F>(PhantomData<fn(F) -> F>);

pin_project_lite::pin_project! {
    /// The view of a [`PayloadSource`]: the parent view, held by value, and
    /// the payload state.
    pub struct PayloadView<'v, F>
    where
        F: ReceiverFamily,
        F: 'v,
    {
        #[pin]
        parent: F::ReceiverView<'v>,
        state: &'v mut PayloadLimit,
    }
}

impl<F: ReceiverFamily> ReceiverFamily for PayloadSource<F> {
    type ReceiverView<'v>
        = PayloadView<'v, F>
    where
        Self: 'v;
}

/// The payload keeps the poison state of the [`Whole`] values read from it; the
/// poison state does not pass on to the stream.
impl<F: ReceiverFamily> Poison for PayloadSource<F> {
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

struct PayloadProjection;

impl<F: ReceiverFamily> ViewProjection<F> for PayloadProjection {
    type State = PayloadLimit;
    type Family = PayloadSource<F>;

    fn project<'v>(parent: F::ReceiverView<'v>, state: &'v mut PayloadLimit) -> PayloadView<'v, F>
    where
        F: 'v,
        Self::Family: 'v,
    {
        PayloadView { parent, state }
    }
}

// A short parent is a truncation error, so reading succeeds to EOF exactly
// when the rest of the payload has been read, even on a live stream.
impl<F: ReceiverFamily> AtEnd for PayloadSource<F> {
    type RemainderError = PoisonError;

    fn poll_at_end<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<bool, PoisonError>>
    where
        Self: 'v,
    {
        let state = view.project().state;
        Poll::Ready(state.poison.check().map(|()| state.remaining == 0))
    }
}

impl<F: ReceiverFamily> ExactLen for PayloadSource<F> {
    type Length = u64;

    fn poll_remaining_len<'v>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<u64, PoisonError>>
    where
        Self: 'v,
    {
        let state = view.project().state;
        Poll::Ready(state.poison.check().map(|()| state.remaining))
    }
}

impl<F: Read> Read for PayloadSource<F> {
    type Error = PayloadError<F::Error>;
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
        let allowed = Min::min(view.state.remaining, destination.remaining_mut());
        view.state.poll(
            allowed == 0,
            || F::poll_read(view.parent, cx, &mut destination.limit(allowed)),
            |segment| {
                let count = segment.count.get();
                assert!(count <= allowed, "read exceeded the requested capacity");
                Widen::widen(count)
            },
        )
    }
}

impl<F: ReadChunk> ReadChunk for PayloadSource<F> {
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
        let allowed = Min::min(view.state.remaining, maximum.get());
        view.state.poll(
            false,
            || {
                F::poll_read_chunk(
                    view.parent,
                    cx,
                    NonZeroUsize::new(allowed).unwrap_or(maximum),
                )
            },
            |segment| {
                let count = segment.chunk.remaining();
                assert!(count > 0 && count <= allowed, "invalid read chunk length");
                Widen::widen(count)
            },
        )
    }
}

/// The smaller of a caller's maximum and the rest of the payload, as one
/// maximum for the parent.
#[derive(Clone)]
struct PayloadMaximum<M>(M, u64);

impl<C, M: Min<C, Output = C>> Min<C> for PayloadMaximum<M>
where
    u64: Min<C, Output = C>,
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
impl<F: Skip> Skip for PayloadSource<F>
where
    F::Count: Clone + PartialOrd + Min<u64, Output = u64>,
    u64: Min<F::Count, Output = F::Count>,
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
        let remaining = view.state.remaining;
        let allowed = PayloadMaximum(maximum, remaining);
        view.state.poll(
            false,
            || {
                let skipped = ready!(F::poll_skip(view.parent, cx, allowed.clone()))?;
                if let Some(count) = &skipped {
                    // Check in the source's count type before narrowing to u64.
                    assert!(
                        *count <= Min::min(allowed, count.clone()),
                        "skip exceeded the requested maximum"
                    );
                }
                Poll::Ready(Ok(skipped))
            },
            |count| Min::min(count.clone(), remaining),
        )
    }
}

/// Failures of [`Payload::decode_to_end`]: of reading the value,
/// failing with `E`, or of the payload going on after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum DecodeToEndError<E> {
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
        left: NonZeroU64,
    },
}
