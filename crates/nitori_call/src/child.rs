//! An emitting operation started on its parent's access.
use crate::{
    Accesses, Emitter, Operation, Start,
    call::{InPlace, ItemCell, State, remaining, step_operation},
};
use core::{
    fmt,
    future::Future,
    marker::PhantomPinned,
    ops::ControlFlow,
    pin::Pin,
    task::{Context, Poll, ready},
};
use futures_core::{FusedFuture, FusedStream, Stream};

type Running<A, Op> = <Op as Start<'static, A>>::Fut;
type Output<A, Op> = <Op as Operation<<A as Accesses>::Families>>::Output;
type Yield<A, Op> = <Op as Operation<<A as Accesses>::Families>>::Yield;
type ChildState<A, Op> = State<(Op, A), Running<A, Op>, Output<A, Op>>;

/// An emitting operation running on an access borrowed from its parent, or on
/// a tuple of them, with a cell of its own for its items.
///
/// As a future it drops the items where they are emitted and completes with
/// the final value; as a stream it delivers `Continue` for each item, then
/// `Break` with the final value, then ends.
///
/// `Child` does not track panic poisoning of its inner operation: if a caller
/// catches a panic from polling a `Child` (for instance with `catch_unwind`)
/// and polls the same `Child` again, its subsequent behavior is unspecified
/// (it may still deliver an item emitted before the panic or depend on the
/// inner future's state), though it will not violate the outer `Call`'s
/// view-borrowing safety.
#[must_use = "a child operation makes progress only when polled as a future or stream"]
pub struct Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    // Dropped before the cell its future points into.
    state: InPlace<ChildState<A, Op>>,
    emitted: ItemCell<Yield<A, Op>>,
    finished: bool,
    _pinned: PhantomPinned,
}
// SAFETY: a shared reference only reads whether the child has finished, which
// changes only through `Pin<&mut Self>`.
unsafe impl<A, Op> Sync for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
}
impl<A, Op> fmt::Debug for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Child")
            .field("terminated", &self.finished)
            .finish_non_exhaustive()
    }
}
impl<A, Op> Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    /// Bind the child operation to its accesses without polling it.
    pub fn new(operation: Op, access: A) -> Self {
        Self {
            state: InPlace::new(State::Start((operation, access))),
            emitted: ItemCell::new(),
            finished: false,
            _pinned: PhantomPinned,
        }
    }

    /// The next event of the stream: an item, the final value, then `None`.
    pub fn next(
        mut self: Pin<&mut Self>,
    ) -> impl Future<Output = Option<ControlFlow<Output<A, Op>, Yield<A, Op>>>> {
        core::future::poll_fn(move |cx| self.as_mut().poll_next(cx))
    }

    /// Run the child one step, until it emits an item or returns its final
    /// value; unlike [`next`](Self::next), there is no end of the stream.
    /// Waiting for a step after the final value panics.
    pub fn step(
        mut self: Pin<&mut Self>,
    ) -> impl Future<Output = ControlFlow<Output<A, Op>, Yield<A, Op>>> {
        core::future::poll_fn(move |cx| {
            assert!(!self.finished, "`step` after the final value");
            self.as_mut().poll_step(false, cx)
        })
    }

    fn poll_step(
        self: Pin<&mut Self>,
        discard: bool,
        cx: &mut Context<'_>,
    ) -> Poll<ControlFlow<Output<A, Op>, Yield<A, Op>>> {
        // SAFETY: nothing is moved out of the pinned child; the future keeps a
        // pointer into the cell, which is only accessed through shared
        // references.
        let this = unsafe { self.get_unchecked_mut() };
        let (emitted, state) = (&this.emitted, this.state.get_mut());
        emitted.set_discard(discard);
        // `Op: for<'e> Start` keeps the operation from relying on the 'static
        // brand chosen for storage; the future is dropped before the cell.
        let start = |(operation, access): (Op, A)| operation.start(access, Emitter::new(emitted));
        // SAFETY: the state is a field of the pinned child.
        let poll = unsafe { step_operation(state, emitted, start, cx) };
        this.finished = matches!(poll, Poll::Ready(ControlFlow::Break(_)));
        poll
    }
}
impl<A, Op> Future for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    type Output = Output<A, Op>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match ready!(self.poll_step(true, cx)) {
            ControlFlow::Break(result) => Poll::Ready(result),
            ControlFlow::Continue(_) => unreachable!("discarded items are not stored"),
        }
    }
}
impl<A, Op> Stream for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    type Item = ControlFlow<Output<A, Op>, Yield<A, Op>>;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.finished {
            return Poll::Ready(None);
        }
        self.poll_step(false, cx).map(Some)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        remaining(self.finished)
    }
}
impl<A, Op> FusedFuture for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    fn is_terminated(&self) -> bool {
        self.finished
    }
}
impl<A, Op> FusedStream for Child<A, Op>
where
    A: Accesses,
    Op: for<'e> Start<'e, A>,
{
    fn is_terminated(&self) -> bool {
        self.finished
    }
}
