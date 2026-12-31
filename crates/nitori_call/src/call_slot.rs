//! A place that keeps at most one running call across polls.
use crate::{Call, Lend, Operation, ReceiverFamily, RootOperation};
use core::{
    fmt,
    pin::Pin,
    task::{Context, Poll, ready},
};

pin_project_lite::pin_project! {
    /// Keeps at most one running call over family `G` across polls, inline
    /// and without allocating.
    ///
    /// Whoever holds the slot pins it, as a field of a pinned value or with
    /// `pin!` or `Box::pin`: the slot is `!Unpin`, since a running call is.
    /// The caller decides when a call starts: [`poll_with`](Self::poll_with)
    /// advances the running call, or asks the caller for a new one when there
    /// is none. Each poll lends the call a fixed view, which may come from a
    /// different borrow of the resource on each poll, so the slot can outlive
    /// the views it is polled with.
    ///
    /// Dropping the slot drops its running call, which cancels the operation
    /// as dropping any [`Call`] does: what the operation finished stays done,
    /// and an operation that must not stop halfway guards itself, for example
    /// by decoding a `nitori_codec::Whole` value.
    #[must_use = "dropping the slot cancels any call still running in it"]
    pub struct CallSlot<G, Op>
    where
        G: ReceiverFamily,
        Op: RootOperation<G>,
    {
        #[pin]
        call: Option<Call<G, Op>>,
    }
}

impl<G: ReceiverFamily, Op: RootOperation<G>> CallSlot<G, Op> {
    /// An empty slot.
    pub const fn new() -> Self {
        Self { call: None }
    }

    /// Advance the running call with `view`. Without one, ask `start` for an
    /// operation: given one, store it as a call and advance it in this same
    /// poll; given `None`, return `Ready(None)` and leave the slot empty.
    ///
    /// When the call finishes, the slot is emptied and its final value is
    /// returned in `Some`. Items the operation emits are dropped. `start` is
    /// not called while a call is running, so passing `|_| None` only
    /// advances a running call. The call is lent `view` for the whole poll
    /// ([`Lend::Fixed`]), so it never waits for a view.
    pub fn poll_with<'v>(
        self: Pin<&mut Self>,
        view: Pin<&mut G::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        start: impl FnOnce(Pin<&G::ReceiverView<'v>>) -> Option<Op>,
    ) -> Poll<Option<<Op as Operation<G>>::Output>>
    where
        G: 'v,
    {
        let mut call = self.project().call;
        if call.is_none() {
            match start(view.as_ref()) {
                Some(operation) => call.set(Some(Call::new(operation))),
                None => return Poll::Ready(None),
            }
        }
        let Some(running) = call.as_mut().as_pin_mut() else {
            unreachable!("a call was stored above")
        };
        let output = ready!(running.poll_return_with(Some(Lend::Fixed(view)), cx).lent());
        call.set(None);
        Poll::Ready(Some(output))
    }
}

impl<G: ReceiverFamily, Op: RootOperation<G>> Default for CallSlot<G, Op> {
    fn default() -> Self {
        Self::new()
    }
}

impl<G: ReceiverFamily, Op: RootOperation<G>> fmt::Debug for CallSlot<G, Op> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallSlot")
            .field("call", &self.call)
            .finish()
    }
}
