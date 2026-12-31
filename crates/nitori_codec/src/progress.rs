//! Byte transfer observations without a whole-value identity.
use crate::Poison;
use core::{
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};
use nitori_io::LentOutcome;

type LentPoll<R, T, A, E> = Poll<Result<Option<LentOutcome<R, T, A>>, E>>;

// Whole and independent observers must agree on exactly which results
// commit bytes, including empty skips and loans that the sink declined.
pub(crate) trait TransferView {
    type Inner;
    fn transfer<T>(
        self: Pin<&mut Self>,
        call: impl FnOnce(Pin<&mut Self::Inner>) -> T,
        moved: impl FnOnce(&T) -> bool,
    ) -> T;

    /// Reads and chunk reads return a nonempty segment on progress.
    fn track_with<A, T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        argument: A,
        call: impl FnOnce(Pin<&mut Self::Inner>, &mut Context<'_>, A) -> Poll<Result<Option<T>, E>>,
    ) -> Poll<Result<Option<T>, E>> {
        self.transfer(
            |inner| call(inner, cx, argument),
            |poll| matches!(poll, Poll::Ready(Ok(Some(_)))),
        )
    }

    fn track_skip_with<E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        maximum: usize,
        call: impl FnOnce(
            Pin<&mut Self::Inner>,
            &mut Context<'_>,
            usize,
        ) -> Poll<Result<Option<usize>, E>>,
    ) -> Poll<Result<Option<usize>, E>> {
        self.transfer(
            |inner| call(inner, cx, maximum),
            |poll| matches!(poll, Poll::Ready(Ok(Some(count))) if *count != 0),
        )
    }

    /// A write accepts a nonempty segment on progress.
    fn track_write_with<I, O, T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: I,
        options: O,
        call: impl FnOnce(Pin<&mut Self::Inner>, &mut Context<'_>, I, O) -> Poll<Result<Option<T>, E>>,
    ) -> Poll<Result<Option<T>, E>> {
        self.transfer(
            |inner| call(inner, cx, input, options),
            |poll| matches!(poll, Poll::Ready(Ok(Some(_)))),
        )
    }

    /// Only a kept loan moves bytes.
    fn track_lent_with<W, R, T, A, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wanted: W,
        call: impl FnOnce(Pin<&mut Self::Inner>, &mut Context<'_>, W) -> LentPoll<R, T, A, E>,
    ) -> LentPoll<R, T, A, E> {
        self.transfer(
            |inner| call(inner, cx, wanted),
            |poll| matches!(poll, Poll::Ready(Ok(Some(LentOutcome::Kept(_))))),
        )
    }
}

/// Receives one notification per poll that moved bytes or unwound while
/// attempting a transfer. A `bool` remembers whether this happened at all.
pub trait TrackProgress {
    /// Record possible progress. This can run during unwind and must not panic.
    fn progressed(&mut self);
}

impl TrackProgress for bool {
    fn progressed(&mut self) {
        *self = true;
    }
}

struct Transfer<'a, P: TrackProgress + ?Sized> {
    tracker: &'a mut P,
    moved: bool,
}

impl<P: TrackProgress + ?Sized> Drop for Transfer<'_, P> {
    fn drop(&mut self) {
        if self.moved {
            self.tracker.progressed();
        }
    }
}

pin_project_lite::pin_project! {
    /// Observe byte transfers on a receiver or access. Reads, chunk reads,
    /// skips, writes and loans arm a guard before polling the host. A normal
    /// return reporting no transfer disarms it. Queries and flushes pass
    /// through because they accept no new bytes of the observed value.
    ///
    /// The caller owns the tracker and decides when to reset it. This
    /// adapter never refuses a call or allocates an identity. If the inner
    /// family supports [`Poison`], its state remains available to [`crate::Whole`].
    pub struct Progress<'p, I, P: ?Sized> {
        #[pin]
        io: I,
        tracker: &'p mut P,
    }
}

impl<'p, I, P: ?Sized> Progress<'p, I, P> {
    /// Observe `io` using the caller's existing tracker.
    pub const fn borrowing(io: I, tracker: &'p mut P) -> Self {
        Self { io, tracker }
    }

    /// Recover the IO and release the tracker.
    pub fn into_inner(self) -> I {
        self.io
    }

    fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut I> {
        self.project().io
    }
}

impl<I, P: TrackProgress + ?Sized> TransferView for Progress<'_, I, P> {
    type Inner = I;

    fn transfer<T>(
        self: Pin<&mut Self>,
        call: impl FnOnce(Pin<&mut I>) -> T,
        moved: impl FnOnce(&T) -> bool,
    ) -> T {
        let view = self.project();
        let mut guard = Transfer::<P> {
            tracker: view.tracker,
            moved: true,
        };
        let result = call(view.io);
        guard.moved = moved(&result);
        result
    }
}

/// The receiver family of [`Progress`], preserving the underlying family’s
/// metadata, chunk type, write options, reports and errors.
pub struct Progressing<F, P: ?Sized>(PhantomData<fn(F) -> F>, PhantomData<P>);

impl<F: ReceiverFamily, P: ?Sized> ReceiverFamily for Progressing<F, P> {
    type ReceiverView<'v>
        = Progress<'v, F::ReceiverView<'v>, P>
    where
        Self: 'v;
}

impl<I: Receiver, P: ?Sized> Receiver for Progress<'_, I, P> {
    type Family = Progressing<I::Family, P>;

    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let view = self.project();
        Progress::borrowing(view.io.view(), view.tracker)
    }
}

struct Projection<'p, P: ?Sized>(PhantomData<&'p mut P>);

impl<'p, F: ReceiverFamily, P: ?Sized> ViewProjection<F> for Projection<'p, P> {
    type State = &'p mut P;
    type Family = Progressing<F, P>;

    fn project<'v>(
        view: F::ReceiverView<'v>,
        tracker: &'v mut Self::State,
    ) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        F: 'v,
        Self::Family: 'v,
    {
        Progress::borrowing(view, tracker)
    }
}

impl<'p, A: ReceiverAccess, P: ?Sized> ProvideAccess for Progress<'p, A, P> {
    type AccessFamily = Progressing<Lent<A::Family>, P>;
    type Lentness = A::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, Projection<'p, P>>(&mut self.io, &mut self.tracker)
    }
}

impl<F: Poison, P: ?Sized> Poison for Progressing<F, P> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut crate::PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        F::visit_poison_state(view.get_pin_mut(), visit)
    }
}

nitori_io::declare_capabilities!(for [F: ReceiverFamily, P: TrackProgress + ?Sized] Progressing<F, P>, inner F {
    Read: with(track_with),
    ReadChunk: with(track_with),
    Skip: with(track_skip_with),
    AtEnd: pass,
    ExactLen: pass,
    Write: with(track_write_with),
    WriteLent: with(track_lent_with),
    Flush: pass,
    ReceiveItem: none,
    SendItem: none,
});
