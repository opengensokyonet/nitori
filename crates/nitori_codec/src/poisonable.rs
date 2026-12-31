//! An IO that can be poisoned by the [`Whole`](crate::Whole) values
//! read from it or written to it.
//!
//! [`Poisonable<I>`] keeps a [`PoisonState`] across calls. Its family,
//! [`PoisonableSource<F>`], implements [`Poison`]. Every read, skip, length
//! query, write, loan and flush checks that state before entering the host.
//! A call refused by the state returns [`PoisonableError::Refused`].
//! An unwind during the host poll interrupts the resource even outside a
//! `Whole` operation. Normal returns preserve the host's reports and metadata.
//!
//! The wrapper is a receiver when `I` is a receiver and an access when `I`
//! is an access.
use crate::{Poison, PoisonError, PoisonState, staged::MapIo};
use core::{
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};
use nitori_io::{AtEnd, Flush, Read, Write};
use snafu::{ResultExt as _, Snafu};

pin_project_lite::pin_project! {
    /// An IO `I` and the [`PoisonState`] of the [`Whole`](crate::Whole)
    /// values read from it or written to it.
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

    /// Access the IO without checking the poison state, even while a value
    /// is midway. Only bypass the check at a known value
    /// boundary, with no outstanding codec using this state.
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

// Refuse before entering the host, including for empty requests. A normal
// return gives Whole its exact progress. On unwind the cursor is uncertain
// even for a direct call outside Whole.
impl<'v, F: ReceiverFamily> PoisonableView<'v, F> {
    fn checked<T, E>(
        self: Pin<&mut Self>,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>) -> Poll<Result<T, E>>,
    ) -> Poll<Result<T, PoisonableError<E>>> {
        let view = self.project();
        view.state.check().context(poisonable_error::RefusedSnafu)?;
        let result = view.state.interrupt_on_unwind(|| call(view.inner));
        result.map(|out| out.context(poisonable_error::HostSnafu))
    }

    fn query<T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>) -> Poll<Result<T, E>>,
    ) -> Poll<Result<T, PoisonableError<E>>> {
        self.checked(|inner| call(inner, cx))
    }

    fn forward<A, T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        arg: A,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>, A) -> Poll<Result<T, E>>,
    ) -> Poll<Result<T, PoisonableError<E>>> {
        self.checked(|inner| call(inner, cx, arg))
    }

    fn write_with<I, O, T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: I,
        options: O,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>, I, O) -> Poll<Result<T, E>>,
    ) -> Poll<Result<T, PoisonableError<E>>> {
        self.checked(|inner| call(inner, cx, input, options))
    }
}

nitori_io::declare_capabilities!(for [F: ReceiverFamily] PoisonableSource<F>, inner F {
    Read: with(forward) => PoisonableError<<F as Read>::Error>,
    ReadChunk: with(forward),
    Skip: with(forward),
    AtEnd: with(query) => PoisonableError<<F as AtEnd>::RemainderError>,
    ExactLen: with(query),
    Write: with(write_with) => PoisonableError<<F as Write<__O>>::Error>,
    WriteLent: with(forward),
    Flush: with(query) => PoisonableError<<F as Flush>::Error>,
    ReceiveItem: none,
    SendItem: none,
});
