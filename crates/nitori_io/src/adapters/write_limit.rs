//! A shared byte budget for ordinary and lent writes.
use crate::{LentOutcome, Min, WriteSegment};
use bytes::{Buf, buf::Take};
use core::{
    borrow::BorrowMut,
    fmt,
    marker::PhantomData,
    num::NonZeroUsize,
    ops::SubAssign,
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};

type WritePoll<R, E> = Poll<Result<Option<WriteSegment<R>>, E>>;
type LendPoll<R, T, A, E> = Poll<Result<Option<LentOutcome<R, T, A>>, E>>;

/// The inner IO and the remaining write budget returned by [`WriteLimit::into_parts`].
#[derive(Debug)]
pub struct WriteLimitParts<IO, B> {
    /// The wrapped IO.
    pub io: IO,
    /// The stored value or borrow of the remaining write budget.
    pub budget: B,
}

pin_project_lite::pin_project! {
    /// A sink that accepts up to a byte budget, shared by ordinary and lent writes.
    ///
    /// At zero it accepts no bytes without polling the sink. With input
    /// remaining, [`write_all`](crate::calls::write_all) reports this as zero
    /// progress. With budget remaining, requests reach the inner sink,
    /// including empty ones.
    /// The budget is spent only on accepted writes and persists between calls
    /// on a wrapped receiver. The budget limits only [`Write`] and
    /// [`WriteLent`]; flushes and items reach the inner sink without spending
    /// it. The budget may be wider than a single write (for example
    /// `u64` on a 32-bit target). Use `usize` or `u64` suffixes for literals
    /// when the budget type cannot be inferred.
    pub struct WriteLimit<IO, L = usize, B = L> {
        #[pin]
        io: IO,
        budget: B,
        length: PhantomData<fn() -> L>,
    }
}

impl<IO, L> WriteLimit<IO, L> {
    /// Wrap `io` with an owned byte budget.
    pub const fn new(io: IO, budget: L) -> Self {
        Self {
            io,
            budget,
            length: PhantomData,
        }
    }
}

impl<'q, IO, L> WriteLimit<IO, L, &'q mut L> {
    /// Wrap `io`, updating the caller's budget as writes succeed.
    pub const fn borrowing(io: IO, budget: &'q mut L) -> Self {
        Self {
            io,
            budget,
            length: PhantomData,
        }
    }
}

impl<IO, L, B> WriteLimit<IO, L, B> {
    /// Borrow the inner IO.
    pub const fn get_ref(&self) -> &IO {
        &self.io
    }

    /// Borrow the inner IO mutably.
    pub fn get_mut(&mut self) -> &mut IO {
        &mut self.io
    }

    /// Borrow the pinned inner IO.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut IO> {
        self.project().io
    }

    /// Borrow the remaining write budget.
    pub const fn budget(&self) -> &B {
        &self.budget
    }

    /// Return the inner IO and the remaining write budget.
    pub fn into_parts(self) -> WriteLimitParts<IO, B> {
        WriteLimitParts {
            io: self.io,
            budget: self.budget,
        }
    }
}

impl<IO, L, B: fmt::Debug> fmt::Debug for WriteLimit<IO, L, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WriteLimit")
            .field("remaining", &self.budget)
            .finish_non_exhaustive()
    }
}

impl<IO, L, B: BorrowMut<L>> WriteLimit<IO, L, B>
where
    L: Clone + Min<usize, Output = usize> + SubAssign<<usize as Min<L>>::Output>,
    usize: Min<L>,
{
    /// At the boundary it accepts nothing itself, without polling the io;
    /// within the budget the io is offered at most what is left.
    fn poll_write_with<I: Buf + ?Sized, O, R, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: &mut I,
        options: &O,
        write: impl FnOnce(Pin<&mut IO>, &mut Context<'_>, &mut Take<&mut I>, &O) -> WritePoll<R, E>,
    ) -> WritePoll<R, E> {
        let this = self.project();
        let budget = this.budget.borrow_mut();
        let remaining = Min::min(budget.clone(), usize::MAX);
        if remaining == 0 {
            return Poll::Ready(Ok(None));
        }
        let before = input.remaining();
        let offered = Ord::min(remaining, before);
        let segment = ready!(write(
            this.io,
            cx,
            &mut (&mut *input).take(remaining),
            options
        ))?;
        if let Some(segment) = &segment {
            let count = segment.count.get();
            assert!(count <= offered, "write exceeded the offered input");
            assert_eq!(
                before.checked_sub(input.remaining()),
                Some(count),
                "write count did not match consumed input"
            );
            *budget -= Min::min(count, budget.clone());
        }
        Poll::Ready(Ok(segment))
    }
    /// Lends at most the remaining budget of the io's storage.
    fn poll_write_lent_with<R, T, A, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wanted: NonZeroUsize,
        lend: impl FnOnce(Pin<&mut IO>, &mut Context<'_>, NonZeroUsize) -> LendPoll<R, T, A, E>,
    ) -> LendPoll<R, T, A, E> {
        let this = self.project();
        let budget = this.budget.borrow_mut();
        let Some(allowed) = NonZeroUsize::new(Min::min(budget.clone(), wanted.get())) else {
            return Poll::Ready(Ok(None));
        };
        let result = ready!(lend(this.io, cx, allowed))?;
        if let Some(LentOutcome::Kept(segment)) = &result {
            let count = segment.count.get();
            assert!(count <= allowed.get(), "write exceeded the granted count");
            *budget -= Min::min(count, budget.clone());
        }
        Poll::Ready(Ok(result))
    }
}

/// The family of writes to `F` through a [`WriteLimit`].
pub struct WriteLimited<F, L = usize>(PhantomData<fn(F) -> F>, PhantomData<L>);

impl<F: ReceiverFamily, L> ReceiverFamily for WriteLimited<F, L> {
    type ReceiverView<'v>
        = WriteLimit<F::ReceiverView<'v>, L, &'v mut L>
    where
        Self: 'v;
}

struct WriteLimitView<L>(PhantomData<L>);

impl<F: ReceiverFamily, L> ViewProjection<F> for WriteLimitView<L> {
    type State = L;
    type Family = WriteLimited<F, L>;
    fn project<'v>(
        view: F::ReceiverView<'v>,
        state: &'v mut L,
    ) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        F: 'v,
        Self::Family: 'v,
    {
        WriteLimit::borrowing(view, state)
    }
}

impl<R: Receiver, L, B: BorrowMut<L>> Receiver for WriteLimit<R, L, B> {
    type Family = WriteLimited<R::Family, L>;
    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        <WriteLimitView<L> as ViewProjection<R::Family>>::project(
            this.io.view(),
            this.budget.borrow_mut(),
        )
    }
}

impl<A: ReceiverAccess, L, B: BorrowMut<L>> ProvideAccess for WriteLimit<A, L, B> {
    type AccessFamily = WriteLimited<Lent<A::Family>, L>;
    type Lentness = <A as ProvideAccess>::Lentness;
    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, WriteLimitView<L>>(&mut self.io, self.budget.borrow_mut())
    }
}

crate::declare_capabilities!(for [F, L] WriteLimited<F, L>, inner F {
    Write: with(poll_write_with)
        where [L: Clone + Min<usize, Output = usize> + SubAssign<<usize as Min<L>>::Output>, usize: Min<L>],
    WriteLent: with(poll_write_lent_with)
        where [L: Clone + Min<usize, Output = usize> + SubAssign<<usize as Min<L>>::Output>, usize: Min<L>],
    Flush: pass,
    Read: pass,
    ReadChunk: pass,
    Skip: pass,
    AtEnd: pass,
    ExactLen: pass,
    ReceiveItem: pass,
    SendItem: pass,
});
// The limit counts the bytes written; flushes, reads and items pass through.
