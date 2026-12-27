//! An IO that can be poisoned by the [`Whole`](crate::Whole) values
//! read from it.
//!
//! [`Poisonable<I>`] is an IO `I` and a [`PoisonState`]. Its family,
//! [`PoisonableSource<F>`], is [`Poison`], and each capability it passes on
//! ([`Read`], [`ReadChunk`], [`Skip`], [`AtEnd`], [`ExactLen`]) first asks the
//! poison state ([`PoisonState::check`]): once a `Whole` value stopped midway
//! on it or failed after it moved bytes, every other use fails with
//! [`PoisonableError::Refused`]. It knows nothing of what the bytes are: a
//! reader of frames, of integers or of anything else puts its values on it as
//! `Whole`, and the poison state outlives each of them.
//!
//! It is a receiver when `I` is one (reading it as a call on the receiver) and
//! an access when `I` is one (reading it on the access it holds).
use crate::{Poison, PoisonError, PoisonState, staged::MapIo};
use bytes::BufMut;
use core::{
    marker::PhantomData,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};
use nitori_io::{AtEnd, ChunkResult, ExactLen, Min, Read, ReadChunk, ReadResult, Skip};
use snafu::{ResultExt as _, Snafu};

pin_project_lite::pin_project! {
    /// An IO `I` and the [`PoisonState`] of the [`Whole`](crate::Whole)
    /// values read from it.
    ///
    /// The poison state must stay with the IO for as long as values may be midway
    /// on it: take the IO out ([`into_inner`](Self::into_inner)) only to give up
    /// the poison state with it.
    #[derive(Debug)]
    pub struct Poisonable<I> {
        #[pin]
        io: I,
        state: PoisonState,
    }
}

impl<I> Poisonable<I> {
    /// `io` with a poison state in which no value is midway.
    pub const fn new(io: I) -> Self {
        Self {
            io,
            state: PoisonState::new(),
        }
    }

    /// The IO, giving up the poison state.
    pub fn into_inner(self) -> I {
        self.io
    }

    /// The IO, to use without the poison state. A read through it is not refused
    /// while a value is midway. Only bypass the check at a known value
    /// boundary, with no outstanding decoder using this state.
    pub const fn get_mut(&mut self) -> &mut I {
        &mut self.io
    }

    /// Whether a value is midway or failed: the check the capabilities make.
    ///
    /// # Errors
    ///
    /// [`PoisonError`], as [`PoisonState::check`].
    pub fn check(&self) -> Result<(), PoisonError> {
        self.state.check()
    }
}

/// The IO held is replaced and the poison state kept.
impl<I> MapIo for Poisonable<I> {
    type Io = I;
    type With<U> = Poisonable<U>;

    fn map_io<U>(self, f: impl FnOnce(I) -> U) -> Poisonable<U> {
        Poisonable {
            io: f(self.io),
            state: self.state,
        }
    }
}

/// The failure of a capability of a [`Poisonable`], whose IO failed with
/// `E`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum PoisonableError<E> {
    /// The IO failed.
    #[snafu(display("the poisonable io failed"))]
    Host {
        /// The IO's error.
        source: E,
    },
    /// A [`Whole`](crate::Whole) value stopped midway on the IO, or
    /// failed after it moved bytes: the IO refused the call.
    #[snafu(display("the poisonable io refused the call"))]
    Refused {
        /// Why the poison state refused.
        source: PoisonError,
    },
}

impl<E> PoisonableError<E> {
    /// The IO's error, or why the poison state refused.
    ///
    /// # Errors
    ///
    /// The refusal.
    pub fn into_host(self) -> Result<E, PoisonError> {
        match self {
            Self::Host { source } => Ok(source),
            Self::Refused { source } => Err(source),
        }
    }
}

/// The family of the views of a [`Poisonable`]: those of `F`, each checking
/// the poison state first.
pub struct PoisonableSource<F>(PhantomData<fn(F) -> F>);

pin_project_lite::pin_project! {
    /// The view of [`PoisonableSource<F>`]: the view of `F`, and the poison state.
    pub struct PoisonableView<'v, F>
    where
        F: ReceiverFamily,
        F: 'v,
    {
        #[pin]
        inner: F::ReceiverView<'v>,
        state: &'v mut PoisonState,
    }
}

impl<F: ReceiverFamily> ReceiverFamily for PoisonableSource<F> {
    type ReceiverView<'v>
        = PoisonableView<'v, F>
    where
        Self: 'v;
}

/// A [`Poisonable`] is a receiver when its IO is.
impl<I: Receiver> Receiver for Poisonable<I> {
    type Family = PoisonableSource<I::Family>;

    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        PoisonableView {
            inner: this.io.view(),
            state: this.state,
        }
    }
}

struct PoisonableProjection;

impl<F: ReceiverFamily> ViewProjection<F> for PoisonableProjection {
    type State = PoisonState;
    type Family = PoisonableSource<F>;

    fn project<'v>(view: F::ReceiverView<'v>, state: &'v mut PoisonState) -> PoisonableView<'v, F>
    where
        F: 'v,
        Self::Family: 'v,
    {
        PoisonableView { inner: view, state }
    }
}

/// A [`Poisonable`] is an access when its IO is.
impl<A: ReceiverAccess> ProvideAccess for Poisonable<A> {
    type AccessFamily = PoisonableSource<Lent<A::Family>>;
    type Lentness = A::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, PoisonableProjection>(&mut self.io, &mut self.state)
    }
}

/// The poison state is the IO's own, and does not pass on to the IO
/// below.
impl<F: ReceiverFamily> Poison for PoisonableSource<F> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        visit(view.project().state)
    }
}

/// A refused call, as the result of the capability that was asked for.
fn refused<T, E>(refusal: PoisonError) -> Poll<Result<T, PoisonableError<E>>> {
    Poll::Ready(Err(PoisonableError::Refused { source: refusal }))
}

impl<F: Read> Read for PoisonableSource<F> {
    type Error = PoisonableError<F::Error>;
    type Metadata = F::Metadata;

    fn poll_read<'visit, B: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        destination: &mut B,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'visit,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return refused(refusal);
        }
        F::poll_read(this.inner, cx, destination)
            .map(|result| result.context(poisonable_error::HostSnafu))
    }
}

impl<F: ReadChunk> ReadChunk for PoisonableSource<F> {
    type Chunk = F::Chunk;

    fn poll_read_chunk<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'visit,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return refused(refusal);
        }
        F::poll_read_chunk(this.inner, cx, maximum)
            .map(|result| result.context(poisonable_error::HostSnafu))
    }
}

impl<F: Skip> Skip for PoisonableSource<F> {
    type Count = F::Count;

    fn poll_skip<'visit, M>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<Self::Count>, <Self as Read>::Error>>
    where
        Self: 'visit,
        M: Min<Self::Count, Output = Self::Count> + Clone,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return refused(refusal);
        }
        F::poll_skip(this.inner, cx, maximum)
            .map(|result| result.context(poisonable_error::HostSnafu))
    }
}

impl<F: AtEnd> AtEnd for PoisonableSource<F> {
    type RemainderError = PoisonableError<F::RemainderError>;

    fn poll_at_end<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, Self::RemainderError>>
    where
        Self: 'visit,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return refused(refusal);
        }
        F::poll_at_end(this.inner, cx).map(|result| result.context(poisonable_error::HostSnafu))
    }
}

impl<F: ExactLen> ExactLen for PoisonableSource<F> {
    type Length = F::Length;

    fn poll_remaining_len<'visit>(
        host: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Length, <Self as AtEnd>::RemainderError>>
    where
        Self: 'visit,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return refused(refusal);
        }
        F::poll_remaining_len(this.inner, cx)
            .map(|result| result.context(poisonable_error::HostSnafu))
    }
}
