#![allow(clippy::multiple_bound_locations)] // pin-project-lite projection bounds
//! Executors: values that run operations with their own access policy, so
//! that `executor.operation(..).await` works whether the executor can lend a
//! view at once or must acquire one.
use crate::{
    Call, CallPoll, DynCall, Lend, Operation, Receiver, ReceiverFamily, Receivers, RootOperation,
    call::{InPlace, remaining},
};
use core::{
    fmt,
    future::Future,
    marker::PhantomData,
    ops::ControlFlow,
    pin::{Pin, pin},
    task::{Context, Poll, ready},
};
use futures_core::{FusedFuture, FusedStream, Stream};

type ViewOf<'view, F> = <F as ReceiverFamily>::ReceiverView<'view>;

/// A view acquired lazily for one poll. Ready is sticky until the scope is
/// dropped or releases the view; Pending must arrange a wakeup.
pub trait ReceiverScope<'view> {
    /// The family of the view held by this scope.
    type Family: ReceiverFamily + 'view;
    /// Borrow the current view, acquiring it first if necessary.
    fn poll_view(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Lend<Pin<&mut <Self::Family as ReceiverFamily>::ReceiverView<'view>>>>;

    /// At a release point of an operation lent a releasable view: release
    /// the view if that is worthwhile now, and report whether it was
    /// released. The next `poll_view` then acquires a new one. The default
    /// keeps it.
    fn release(self: Pin<&mut Self>) -> bool {
        false
    }

    /// Drop any cached guard before calling out to a waiting branch or
    /// replacing the caller waker. Scopes that cache guards must override this.
    fn before_replay(self: Pin<&mut Self>) {}

    /// Poll `call` for one event without a view, then with this scope's view
    /// if its operation asks for one, and without it again when the scope
    /// releases it at a release point.
    fn poll_call<C, Y, R>(
        mut self: Pin<&mut Self>,
        mut call: Pin<&mut C>,
        cx: &mut Context<'_>,
    ) -> Poll<ControlFlow<R, Y>>
    where
        Self: Sized,
        C: DynCall<Self::Family, Y, R> + ?Sized,
    {
        self.as_mut().before_replay();
        let mut event = call.as_mut().poll_with(None, cx);
        loop {
            event = match event {
                CallPoll::Ready(event) => return Poll::Ready(event),
                CallPoll::Pending => return Poll::Pending,
                CallPoll::Releasable if self.as_mut().release() => {
                    call.as_mut().poll_with(None, cx)
                }
                CallPoll::NeedsView | CallPoll::Releasable => {
                    ready!(call.as_mut().poll_scoped(self.as_mut(), cx))
                }
            }
        }
    }
}

/// Acquires complete views, keeping a pending acquisition across polls. A
/// new acquisition starts after each delivered view; dropping the source
/// cancels a pending one.
///
/// An acquired view is either fixed, kept until the end of the poll, or
/// releasable, which lets the executor release it early at a release point of
/// the operation ([`ReceiverAccess::release_view`](crate::ReceiverAccess::release_view)).
/// Releasing pays off for resources that others contend for, such as a lock,
/// while the operation computes.
pub trait ViewAcquisition<'view> {
    /// The family of the views this source supplies.
    type Family: ReceiverFamily + 'view;
    /// Try to acquire a view and return its release policy with it.
    fn poll_acquire(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Lend<<Self::Family as ReceiverFamily>::ReceiverView<'view>>>;

    /// At a release point of an operation lent a releasable view from this
    /// acquisition: whether to release `view` now, for example only while
    /// others wait for the resource. A released view is dropped, and the next
    /// request acquires a new one. The default releases it: an acquisition
    /// that delivers releasable views has chosen to.
    fn should_release(
        self: Pin<&mut Self>,
        view: Pin<&mut <Self::Family as ReceiverFamily>::ReceiverView<'view>>,
    ) -> bool {
        let _ = view;
        true
    }

    /// Advance a pending acquisition without starting one, on a poll whose
    /// operation did not ask for a view. An acquisition that completes here
    /// releases its view at once, so a resource granted while the operation
    /// waits for something else is not held until its next request; one that
    /// is still pending keeps its place and may complete in a later
    /// [`poll_acquire`](Self::poll_acquire). The default does nothing, for
    /// acquisitions that hold nothing while pending.
    fn advance_unrequested(self: Pin<&mut Self>, cx: &mut Context<'_>) {
        let _ = cx;
    }
}

pin_project_lite::pin_project! {
    /// Acquires views by starting a future from `make` whenever none is pending.
    #[must_use = "dropping the acquisition state cancels any pending acquisition"]
    pub struct AcquisitionState<F, Make, Acquire> {
        make: Make,
        #[pin]
        pending: InPlace<Option<Acquire>>,
        releasable: bool,
        family: PhantomData<fn() -> F>,
    }
}
impl<F, Make, Acquire> AcquisitionState<F, Make, Acquire> {
    /// Deliver fixed views, kept until the end of each poll.
    pub fn new(make: Make) -> Self {
        Self {
            make,
            pending: InPlace::new(None),
            releasable: false,
            family: PhantomData,
        }
    }
    /// Deliver releasable views, released at every release point of the
    /// operation.
    pub fn releasable(make: Make) -> Self {
        Self {
            releasable: true,
            ..Self::new(make)
        }
    }
}
impl<F, Make, Acquire> fmt::Debug for AcquisitionState<F, Make, Acquire> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcquisitionState").finish_non_exhaustive()
    }
}
impl<'view, F, Make, Acquire> ViewAcquisition<'view> for AcquisitionState<F, Make, Acquire>
where
    F: ReceiverFamily + 'view,
    Make: FnMut() -> Acquire,
    Acquire: Future<Output = F::ReceiverView<'view>>,
{
    type Family = F;
    fn poll_acquire(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Lend<F::ReceiverView<'view>>> {
        let this = self.project();
        let mut pending = this.pending.get_pin_mut();
        if pending.is_none() {
            pending.set(Some((this.make)()));
        }
        let view = ready!(pending.as_mut().as_pin_mut().unwrap().poll(cx));
        pending.set(None);
        Poll::Ready(match this.releasable {
            true => Lend::Releasable(view),
            false => Lend::Fixed(view),
        })
    }
    fn advance_unrequested(self: Pin<&mut Self>, cx: &mut Context<'_>) {
        let mut pending = self.project().pending.get_pin_mut();
        if let Some(acquire) = pending.as_mut().as_pin_mut()
            && acquire.poll(cx).is_ready()
        {
            pending.set(None);
        }
    }
}

pin_project_lite::pin_project! {
    /// One poll's scope over an acquisition. The view it acquires is
    /// released when the scope is dropped at the end of the poll. On polls
    /// whose call did not ask for a view, the executor calls
    /// [`ViewAcquisition::advance_unrequested`] instead.
    #[must_use = "dropping the scope releases its acquired view"]
    pub struct AcquiredScope<'source, 'view, S: ?Sized, F: ReceiverFamily>
    where
        F: 'view,
    {
        source: Pin<&'source mut S>,
        #[pin]
        view: Option<Lend<F::ReceiverView<'view>>>,
    }
}
impl<'source, 'view, S: ?Sized, F: ReceiverFamily + 'view> AcquiredScope<'source, 'view, S, F> {
    /// Create a scope that first acquires a view when asked for one.
    pub fn new(source: Pin<&'source mut S>) -> Self {
        Self { source, view: None }
    }
}
impl<'view, S: ?Sized, F: ReceiverFamily + 'view> fmt::Debug for AcquiredScope<'_, 'view, S, F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcquiredScope")
            .field("acquired", &self.view.is_some())
            .finish_non_exhaustive()
    }
}
impl<'view, S, F> ReceiverScope<'view> for AcquiredScope<'_, 'view, S, F>
where
    S: ViewAcquisition<'view, Family = F> + ?Sized,
    F: ReceiverFamily + 'view,
{
    type Family = F;
    fn poll_view(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Lend<Pin<&mut F::ReceiverView<'view>>>> {
        let mut this = self.project();
        if this.view.is_none() {
            let view = ready!(this.source.as_mut().poll_acquire(cx));
            this.view.set(Some(view));
        }
        Poll::Ready(this.view.as_pin_mut().unwrap().as_pin_mut())
    }
    fn before_replay(self: Pin<&mut Self>) {
        self.project().view.set(None);
    }
    fn release(self: Pin<&mut Self>) -> bool {
        let mut this = self.project();
        let Some(view) = this.view.as_mut().as_pin_mut() else {
            return false;
        };
        let release = match view.as_pin_mut() {
            Lend::Releasable(view) => this.source.as_mut().should_release(view),
            Lend::Fixed(_) => false,
        };
        if release {
            this.view.set(None);
        }
        release
    }
}

type Output<F, Op> = <Op as Operation<F>>::Output;
type Event<F, Op> = ControlFlow<<Op as Operation<F>>::Output, <Op as Operation<F>>::Yield>;

/// Chooses how operations run on a value: how each poll obtains its views.
///
/// The execution is a future of the final value, discarding emitted items,
/// and a stream that delivers each item as `Continue` and then the final
/// value as `Break`. Every [`Receiver`] is an executor that constructs a view
/// on each poll; other executors usually acquire views with [`drive`].
pub trait CallExecutor {
    /// The family the operations run on, or a tuple of them: always
    /// [`Receivers`]. Bounding it here would keep the slots of a single
    /// family from being known in code generic over the executor.
    type Receivers;
    /// A running operation that can be awaited or polled as a stream.
    type Execution<'a, Op>: Future<Output = Output<Self::Receivers, Op>>
        + Stream<Item = Event<Self::Receivers, Op>>
    where
        Self: 'a,
        Self::Receivers: Receivers,
        Op: RootOperation<Self::Receivers> + 'a;
    /// Bind the operation to this executor for the duration of the borrow.
    fn execute<'a, Op>(self: Pin<&'a mut Self>, operation: Op) -> Self::Execution<'a, Op>
    where
        Self::Receivers: Receivers,
        Op: RootOperation<Self::Receivers> + 'a;
}
impl<R: Receiver + ?Sized> CallExecutor for R {
    type Receivers = R::Family;
    type Execution<'a, Op>
        = BoundCall<'a, R, Op>
    where
        Self: 'a,
        Op: RootOperation<R::Family> + 'a;
    fn execute<'a, Op>(self: Pin<&'a mut Self>, operation: Op) -> BoundCall<'a, R, Op>
    where
        Op: RootOperation<R::Family> + 'a,
    {
        BoundCall {
            host: self,
            call: Call::new(operation),
        }
    }
}

mod hosts {
    //! The receivers a `BoundCall` constructs views of. Unnameable outside
    //! this crate: a receiver, or a tuple of them.
    use crate::{CallPoll, Lend, Receiver, Receivers, RootOperation, ViewLoan};
    use core::{
        pin::{Pin, pin},
        task::Context,
    };

    /// Receives the lends of one poll.
    pub trait LendsVisitor<R: Receivers> {
        type Output;
        fn visit<'x>(self, lends: R::Lends<'x>) -> Self::Output
        where
            R: 'x;
    }

    /// Polls a call with the lends it is given, for its next event, or with
    /// `DISCARD` for its final value.
    pub(super) struct PollCall<'c, 'x, R: Receivers, Op: RootOperation<R>, const DISCARD: bool> {
        pub call: Pin<&'c mut crate::Call<R, Op>>,
        pub cx: &'c mut Context<'x>,
    }
    impl<R: Receivers, Op: RootOperation<R>, const DISCARD: bool> LendsVisitor<R>
        for PollCall<'_, '_, R, Op, DISCARD>
    {
        type Output = Result<CallPoll<super::Event<R, Op>>, crate::call::Replay>;
        #[inline(always)]
        fn visit<'x>(mut self, lends: R::Lends<'x>) -> Self::Output
        where
            R: 'x,
        {
            if let Some(replay) = self.call.as_mut().take_replay(&lends) {
                return Err(replay);
            }
            Ok(self.call.poll_prepared(lends, DISCARD, self.cx))
        }
    }

    /// Constructs a view of each receiver for one poll.
    pub trait Hosts {
        type Receivers: Receivers;
        fn with_views<V: LendsVisitor<Self::Receivers>>(
            self: Pin<&mut Self>,
            visitor: V,
        ) -> V::Output;
    }
    impl<R: Receiver + ?Sized> Hosts for R {
        type Receivers = R::Family;
        #[inline(always)]
        fn with_views<V: LendsVisitor<R::Family>>(self: Pin<&mut Self>, visitor: V) -> V::Output {
            let mut view = pin!(self.view());
            visitor.visit(Some(Lend::Fixed(ViewLoan::new(view.as_mut()))))
        }
    }
    macro_rules! tuple_hosts {
        ($(($name:ident $_b:ident $_c:ident $view:ident $index:tt $_borrow:lifetime $_inner:lifetime))+) => {
            impl<$($name: Receiver),+> Hosts for ($($name,)+) {
                type Receivers = ($($name::Family,)+);
                #[inline]
                fn with_views<V: LendsVisitor<Self::Receivers>>(
                    self: Pin<&mut Self>,
                    visitor: V,
                ) -> V::Output {
                    // SAFETY: a tuple has no destructor and is `Unpin` only
                    // when every field is, so its fields are pinned with it;
                    // none is moved out.
                    let this = unsafe { self.get_unchecked_mut() };
                    // SAFETY: each view borrows a distinct pinned tuple field.
                    $(let mut $view = pin!(unsafe { Pin::new_unchecked(&mut this.$index) }.view());)+
                    visitor.visit(($(Some(Lend::Fixed(ViewLoan::new($view.as_mut()))),)+))
                }
            }
            /// Runs operations over every receiver of the tuple, each lent a
            /// view constructed on each poll.
            impl<$($name: Receiver),+> crate::CallExecutor for ($($name,)+) {
                type Receivers = ($($name::Family,)+);
                type Execution<'a, Op>
                    = super::BoundCall<'a, Self, Op>
                where
                    Self: 'a,
                    Op: crate::RootOperation<Self::Receivers> + 'a;
                fn execute<'a, Op>(self: Pin<&'a mut Self>, operation: Op) -> Self::Execution<'a, Op>
                where
                    Op: crate::RootOperation<Self::Receivers> + 'a,
                {
                    super::BoundCall {
                        host: self,
                        call: crate::Call::new(operation),
                    }
                }
            }
        };
    }
    for_tuples!(tuple_hosts);
}
use hosts::{Hosts, LendsVisitor, PollCall};

/// An operation run on a receiver, or a tuple of them, with a view of each
/// constructed on each poll.
#[must_use = "a bound call makes progress only when polled as a future or stream"]
pub struct BoundCall<'a, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    host: Pin<&'a mut H>,
    call: Call<H::Receivers, Op>,
}
// SAFETY: a shared reference only reads whether the call has finished.
unsafe impl<H, Op> Sync for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
}
impl<'a, H, Op> BoundCall<'a, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    fn project(self: Pin<&mut Self>) -> (&mut Pin<&'a mut H>, Pin<&mut Call<H::Receivers, Op>>) {
        // SAFETY: the call is structurally pinned and never moved out; the
        // host is not pinned.
        let this = unsafe { self.get_unchecked_mut() };
        // SAFETY: the call stays pinned independently of the host reference.
        (&mut this.host, unsafe {
            Pin::new_unchecked(&mut this.call)
        })
    }

    fn poll_event<const DISCARD: bool>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Event<H::Receivers, Op>> {
        let (host, mut call) = self.project();
        let root = call.as_mut().prepare(cx.waker());
        let mut cx = Context::from_waker(root.as_ref().unwrap_or(cx.waker()));
        loop {
            match host.as_mut().with_views(PollCall::<_, _, DISCARD> {
                call: call.as_mut(),
                cx: &mut cx,
            }) {
                Ok(poll) => return poll.lent(),
                Err(replay) => call.as_mut().replay(replay),
            }
        }
    }
}
impl<H, Op> fmt::Debug for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoundCall")
            .field("terminated", &self.call.is_terminated())
            .finish_non_exhaustive()
    }
}
impl<H, Op> Future for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    type Output = Output<H::Receivers, Op>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.poll_event::<true>(cx).map(|event| match event {
            ControlFlow::Break(value) => value,
            ControlFlow::Continue(_) => unreachable!("discarded items are not stored"),
        })
    }
}
impl<H, Op> Stream for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    type Item = Event<H::Receivers, Op>;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.call.is_terminated() {
            return Poll::Ready(None);
        }
        self.poll_event::<false>(cx).map(Some)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        remaining(self.call.is_terminated())
    }
}
impl<H, Op> FusedFuture for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    fn is_terminated(&self) -> bool {
        self.call.is_terminated()
    }
}
impl<H, Op> FusedStream for BoundCall<'_, H, Op>
where
    H: Hosts + ?Sized,
    Op: RootOperation<H::Receivers>,
{
    fn is_terminated(&self) -> bool {
        self.call.is_terminated()
    }
}

mod acquire;
pub use acquire::{Acquisitions, Composing, Constructed};
use acquire::{AsAcquired, Order, Request};

/// An operation run with views from acquisitions, acquiring a view for a
/// receiver only on polls whose operation asks for it and releasing it at the
/// end of each, or at a release point of the operation when the view is
/// releasable and its acquisition chooses to. Built by [`drive`], which lends
/// the acquired views themselves, or by [`drive_composed`], which composes
/// each first. A tuple of acquisitions drives an operation over several
/// receivers, each acquired on its own.
///
/// Before waking an operation's waiting branches the driver drops all
/// acquired views, including fixed ones. It requests them again after
/// notification in their original acquisition order, so another task
/// may acquire them in between. A suspended retry resumes before the
/// operation is polled again.
///
/// `R` is always the families of `S`. Naming them apart from `S` keeps the
/// call's type free of a projection through `'view`, so that a task awaiting
/// a `Drive` can be shown to be `Send`.
#[must_use = "the driver acquires views and runs the operation only when polled"]
pub struct Drive<'view, S, Op, L = AsAcquired, R = <S as Acquisitions<'view, L>>::Receivers>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    acquisition: InPlace<Option<S>>,
    retry: Order,
    lender: InPlace<L>,
    call: Call<R, Op>,
    view: PhantomData<&'view ()>,
}
// SAFETY: a shared reference only reads whether the call has finished.
unsafe impl<'view, S, Op, L, R> Sync for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
}
impl<'view, S, Op, L, R> Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    fn project(self: Pin<&mut Self>) -> Parts<'_, S, L, Call<S::Receivers, Op>> {
        // SAFETY: the acquisition, the lender and the call are structurally
        // pinned and never moved out.
        let this = unsafe { self.get_unchecked_mut() };
        // SAFETY: each projection borrows a distinct field in place.
        unsafe {
            (
                Pin::new_unchecked(this.acquisition.get_mut()),
                Pin::new_unchecked(this.lender.get_mut()),
                Pin::new_unchecked(&mut this.call),
                &mut this.retry,
            )
        }
    }
}
impl<'view, S, Op, L, R> fmt::Debug for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Drive")
            .field("terminated", &self.call.is_terminated())
            .finish_non_exhaustive()
    }
}

/// The pinned acquisition, lender and call of a `Drive`.
type Parts<'a, S, L, C> = (
    Pin<&'a mut Option<S>>,
    Pin<&'a mut L>,
    Pin<&'a mut C>,
    &'a mut Order,
);

impl<'view, S, Op, L, R> Future for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    type Output = Output<S::Receivers, Op>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let (acquisition, lender, call, retry) = self.project();
        poll_acquiring::<_, _, _, true>(acquisition, lender, call, retry, cx).map(|event| {
            match event {
                ControlFlow::Break(value) => value,
                ControlFlow::Continue(_) => unreachable!("discarded items are not stored"),
            }
        })
    }
}
impl<'view, S, Op, L, R> Stream for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    type Item = Event<S::Receivers, Op>;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let (acquisition, lender, call, retry) = self.project();
        if call.is_terminated() {
            return Poll::Ready(None);
        }
        poll_acquiring::<_, _, _, false>(acquisition, lender, call, retry, cx).map(Some)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        remaining(self.call.is_terminated())
    }
}
impl<'view, S, Op, L, R> FusedFuture for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    fn is_terminated(&self) -> bool {
        self.call.is_terminated()
    }
}
impl<'view, S, Op, L, R> FusedStream for Drive<'view, S, Op, L, R>
where
    S: Acquisitions<'view, L, Receivers = R>,
    R: Receivers,
    Op: RootOperation<R>,
{
    fn is_terminated(&self) -> bool {
        self.call.is_terminated()
    }
}

/// Poll a call with views from `acquisition`, lent through `lender`: first
/// with no acquired view, then with one acquired for each receiver whose slot
/// asks, and without it again when it is released at a release point.
/// Acquired views are released at the end of the poll, so none is held while
/// the task waits for another via `Pending`; an acquisition that blocks the
/// polling thread instead of returning `Pending` (such as `std::sync::Mutex`)
/// still blocks while views already acquired in that poll remain held. On suspension
/// or yield, slots not asked for are advanced, so an acquisition
/// left pending by an earlier request does not hold a resource it is granted.
#[inline]
fn poll_acquiring<'view, S, L, Op, const DISCARD: bool>(
    mut source: Pin<&mut Option<S>>,
    mut lender: Pin<&mut L>,
    mut call: Pin<&mut Call<S::Receivers, Op>>,
    retry: &mut Order,
    cx: &mut Context<'_>,
) -> Poll<Event<S::Receivers, Op>>
where
    S: Acquisitions<'view, L>,
    Op: RootOperation<S::Receivers>,
{
    let mut acquisition = source
        .as_mut()
        .as_pin_mut()
        .expect("drive polled after completion");
    let mut root = call.as_mut().prepare(cx.waker());
    let mut held = pin!(S::released());
    let mut order = core::mem::take(retry);
    let mut pending = Order::default();
    if !order.is_empty() {
        call.as_mut().replay_waiting(order.slots());
        // Resume the already notified request before polling its branch.
        // If still pending, let other branches (including cancellation)
        // run with whichever views are available.
        acquisition
            .as_mut()
            .reacquire(held.as_mut(), &mut order, &mut pending, cx);
    }
    loop {
        let event = acquisition.as_mut().lend(
            lender.as_mut(),
            held.as_mut(),
            PollCall::<_, _, DISCARD> {
                call: call.as_mut(),
                cx: &mut Context::from_waker(root.as_ref().unwrap_or(cx.waker())),
            },
        );
        let event = match event {
            Ok(event) => event,
            Err(replay) => {
                // The visitor and composed views have gone out of scope.
                // Release every guard, including those of other slots.
                held.set(S::released());
                call.as_mut().replay(replay);
                root = call.as_mut().prepare(cx.waker());
                if !acquisition
                    .as_mut()
                    .reacquire(held.as_mut(), &mut order, &mut pending, cx)
                    && order.is_empty()
                {
                    *retry = pending;
                    held.set(S::released());
                    // Replay intercepted forwarded wakes on the assumption
                    // that we would poll the operation next. Honor that poll
                    // even if the acquisition does not wake us itself.
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                continue;
            }
        };
        match event {
            CallPoll::Ready(event @ ControlFlow::Break(_)) => {
                held.set(S::released());
                // Drop pending acquisitions in place even if the caller
                // retains the completed future or stream.
                source.set(None);
                return Poll::Ready(event);
            }
            CallPoll::Ready(event @ ControlFlow::Continue(_)) => {
                acquisition.advance_unrequested(held, cx);
                return Poll::Ready(event);
            }
            CallPoll::Pending => {
                acquisition.advance_unrequested(held, cx);
                return Poll::Pending;
            }
            CallPoll::NeedsView => {
                // A pending acquisition arranges its own wakeup; `acquire`
                // advances the acquisitions of the other slots before
                // reporting that none completed.
                if !acquisition.as_mut().acquire(
                    held.as_mut(),
                    Request::Needed(call.views_needed()),
                    &mut order,
                    &mut pending,
                    cx,
                ) {
                    // Never repoll a failed retry in the same turn. Preserve
                    // its place even if the acquisition suspends repeatedly.
                    *retry = pending;
                    return Poll::Pending;
                }
            }
            CallPoll::Releasable => {
                acquisition
                    .as_mut()
                    .release(held.as_mut(), call.views_offered(), &mut order)
            }
        }
    }
}

/// Run `operation` with views from `acquisition`: one acquisition, or a
/// tuple of them for an operation over several receivers.
pub fn drive<'view, S, Op>(acquisition: S, operation: Op) -> Drive<'view, S, Op>
where
    S: Acquisitions<'view>,
    Op: RootOperation<S::Receivers>,
{
    Drive {
        acquisition: InPlace::new(Some(acquisition)),
        retry: Order::default(),
        lender: InPlace::new(AsAcquired),
        call: Call::new(operation),
        view: PhantomData,
    }
}

/// Run `operation` with views from `acquisition`, each composed by `state`
/// first: the operation runs on the composed family, and the composed view
/// borrows the acquired one while it is lent: `state` composes on [`crate::Lent`]
/// views of the acquired family. A releasable acquired view
/// makes the composed view releasable. For a tuple of acquisitions, `state`
/// is a tuple with a state for each.
///
/// With [`Guarded`](crate::Guarded) the composed view is the view of the
/// value behind a lock guard. Use a [`ProjectionState`](crate::ProjectionState)
/// with a [`ViewProjection`](crate::ViewProjection) to reach a part of the value,
/// such as one stream of a connection.
///
/// When a tuple of acquisitions uses locks that return `Pending`, any views
/// acquired earlier in the poll are released at the end of the poll, so those
/// locks need no shared ordering. An acquisition that blocks the polling thread
/// (such as `std::sync::Mutex`) blocks while earlier views acquired in the same
/// poll remain held, so operations using the same set of blocking locks must
/// request them in a consistent order.
pub fn drive_composed<'view, S, C, Op>(
    acquisition: S,
    state: C,
    operation: Op,
) -> Drive<'view, S, Op, Composing<C>>
where
    S: Acquisitions<'view, Composing<C>>,
    Op: RootOperation<S::Receivers>,
{
    Drive {
        acquisition: InPlace::new(Some(acquisition)),
        retry: Order::default(),
        lender: InPlace::new(Composing { state }),
        call: Call::new(operation),
        view: PhantomData,
    }
}
