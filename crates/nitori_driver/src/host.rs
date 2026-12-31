//! Host a driver beside protocol state under one caller-chosen borrow.
//!
//! Pass `&shared` for a [`SharedState`] or `&mut owned` for a [`MutState`].
//! Only the [`DriverClaim`] polls the driver. Each transaction collects
//! cleanup before releasing the borrow, even when the callback unwinds.
//!
//! ```
//! use nitori_driver::{call::Composition, driver::Driver, host::DriverHost};
//! use nitori_sync::Exclusive;
//! fn owned<Q: Composition>(tree: Driver<Q>) {
//!     let state = Exclusive::new(DriverHost::new(tree, ()));
//!     if let Ok(mut driver) = DriverHost::claim(state) {
//!         driver.transact(|tx| tx.end());
//!     }
//! }
//! ```

use core::{
    pin::Pin,
    task::{Context, Poll, Waker},
};
use nitori_sync::{
    MutState, SharedState,
    unwinding::{Steps, catch},
};

use crate::{
    call::{Composition, CompositionResponder, Respond, RootOf},
    driver::{
        AuthorizedNeed, AuthorizedProof, DeferredDriver, Driver, Lend, Lent, OperateError,
        OperationSet, OperationView, PublicNeed,
    },
    structure::{KeyAddress, NodeKind},
};

mod deferred;
pub use deferred::Deferred;

/// Why the tree left its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Termination {
    /// The root ended during construction or a driver operation.
    Completed,
    /// The caller explicitly ended the tree.
    Ended,
    /// The unique polling handle was dropped while still live.
    DriverDropped,
    /// A driver entry or host transaction unwound.
    Panicked,
}

/// Protocol state stored alongside the tree.
pub trait DriverLifecycle<Q: Composition> {
    /// Called once under the state borrow after committing termination.
    /// Update the final summary and transfer waiters to `deferred` here.
    /// Avoid reentry, waker calls and panicking destructors.
    fn terminated(&mut self, reason: Termination, deferred: &mut Deferred<'_, Q>);
}

impl<Q: Composition> DriverLifecycle<Q> for () {
    fn terminated(&mut self, _: Termination, _: &mut Deferred<'_, Q>) {}
}

/// The polling right has already been claimed or the tree has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, snafu::Snafu)]
#[snafu(display("driver already claimed or terminated"))]
pub struct DriverClaimedError;

/// The passive state of one connection. Store it in [`nitori_sync::Exclusive`]
/// or any shared state wrapper. Claim once before handing out control handles.
///
/// [`Self::transact`] groups operations and waiter updates under one borrow.
/// Use [`Self::transact_deferred`] to delay cleanup past an enclosing borrow.
/// Closures run synchronously and must transfer external effects into [`Deferred`].
#[must_use = "claim the host to drive its tree and publish termination"]
pub struct DriverHost<Q: Composition, P: DriverLifecycle<Q>> {
    tree: Option<Driver<Q>>,
    claimed: bool,
    terminal: Option<Termination>,
    lifecycle: P,
}

impl<Q: Composition, P: DriverLifecycle<Q>> DriverHost<Q, P> {
    /// Adopts a tree, including any nodes ended during construction.
    /// A tree that has already stopped publishes its outcome immediately.
    pub fn new(tree: Driver<Q>, lifecycle: P) -> Self {
        let mut host = Self {
            tree: Some(tree),
            claimed: false,
            terminal: None,
            lifecycle,
        };
        let mut deferred = Deferred::new();
        host.collect(&mut deferred, Termination::Completed);
        host
    }

    /// Whether the polling right has ever been claimed.
    pub fn claimed(&self) -> bool {
        self.claimed
    }

    /// Whether the host has reached any terminal state.
    pub fn completed(&self) -> bool {
        self.terminal.is_some()
    }

    /// Whether an unwind stopped this tree.
    pub fn unwound(&self) -> bool {
        self.terminal == Some(Termination::Panicked)
    }

    /// The permanent outcome, once known.
    pub fn termination(&self) -> Option<Termination> {
        self.terminal
    }

    /// Reads the protocol state under an existing borrow.
    pub fn lifecycle(&self) -> &P {
        &self.lifecycle
    }

    /// Projects a queue for [`nitori_sync::Wait`] or [`nitori_sync::Turn`].
    /// Use [`Self::transact`] for changes requiring deferred work.
    pub fn lifecycle_mut(&mut self) -> &mut P {
        &mut self.lifecycle
    }

    /// Reads shared state without exposing a tree or extending the borrow.
    pub fn inspect<R>(
        state: &(impl SharedState<State = Self> + ?Sized),
        read: impl FnOnce(&Self) -> R,
    ) -> R {
        state.with(|host| read(host))
    }

    /// Claims the only polling right. Accepts an owned state, a shared
    /// reference or a shared handle without requiring `Clone`.
    pub fn claim<S: MutState<State = Self>>(
        mut state: S,
    ) -> Result<DriverClaim<S, Q, P>, DriverClaimedError> {
        state.with_mut(|host| {
            if host.claimed || host.completed() {
                return Err(DriverClaimedError);
            }
            host.claimed = true;
            Ok(())
        })?;
        Ok(DriverClaim {
            state,
            marker: core::marker::PhantomData,
        })
    }

    /// Runs one atomic borrow. With `std`, a callback panic is caught inside
    /// the borrow and resumed after cleanup, ahead of any cleanup failure.
    /// Changes are never rolled back. An unwind while live stops the tree.
    pub fn transact<'a, R>(
        mut state: impl MutState<State = Self>,
        f: impl FnOnce(&mut Transaction<'_, 'a, Q, P>) -> R,
    ) -> R {
        let mut deferred = Deferred::new();
        let result = state.with_mut(|host| catch(|| host.transact_deferred(&mut deferred, f)));
        let mut steps = Steps::new();
        steps.run(|| deferred.release());
        steps.finish_with(result)
    }

    /// Groups operations under an existing state borrow. The caller owns
    /// `deferred` outside every enclosing guard and releases it afterwards.
    /// Use this form to reserve wake capacity or to share a batch across
    /// nested layers. An unwind propagates through the caller's guard.
    pub fn transact_deferred<'a, R>(
        &mut self,
        deferred: &mut Deferred<'a, Q>,
        f: impl FnOnce(&mut Transaction<'_, 'a, Q, P>) -> R,
    ) -> R {
        let mut tx = Transaction {
            host: self,
            deferred,
            armed: true,
        };
        if let Some(tree) = &mut tx.host.tree {
            // Hold the registration even if protocol code panics before a loan.
            let _ = tree.with_deferred_wake(tx.deferred.outer());
        }
        let out = f(&mut tx);
        tx.host.collect(tx.deferred, Termination::Completed);
        tx.armed = false;
        out
    }

    fn collect(&mut self, deferred: &mut Deferred<'_, Q>, reason: Termination) {
        let Some(tree) = &mut self.tree else { return };
        if let Some(nodes) = tree.take_ended() {
            deferred.push_ended(nodes);
        }
        match tree.entry_status() {
            Ok(()) => {}
            Err(OperateError::Ended) => self.publish(reason, deferred),
            Err(OperateError::Panicked) => self.publish(Termination::Panicked, deferred),
        }
    }

    fn publish(&mut self, reason: Termination, deferred: &mut Deferred<'_, Q>) {
        let Some(mut tree) = self.tree.take() else {
            return;
        };
        self.terminal = Some(reason);
        if reason == Termination::Panicked {
            tree.abort_host_entry();
        }
        deferred.retire_tree(tree);
        self.lifecycle.terminated(reason, deferred);
    }

    /// Runs [`Driver::operate`] and releases ended nodes outside the borrow.
    pub fn operate<K: NodeKind, R>(
        state: impl MutState<State = Self>,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Q::View<'v>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: OperationView<K>,
    {
        let mut f = Some(f);
        Self::transact(state, |tx| {
            tx.operate(at, |v| f.take().expect("one operation")(v))
        })
    }

    /// Lends public needs. Authority evaluation precedes the state borrow.
    pub fn lend_public<K: NodeKind, N: PublicNeed, R>(
        state: impl MutState<State = Self>,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        Self::lend_authorized::<K, N, R>(state, at, N::public_proof(), f)
    }

    /// Checks the proof before borrowing and lends the authorized needs.
    pub fn lend_authorized<K: NodeKind, N: AuthorizedNeed, R>(
        state: impl MutState<State = Self>,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: N::Proof,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        let proof = AuthorizedProof::<N>::new(proof);
        let mut f = Some(f);
        Self::transact(state, |tx| {
            tx.lend_checked(at, proof, |v| f.take().expect("one loan")(v))
        })
    }

    /// Runs one [named batch](Driver::with_named_operations).
    pub fn with_named_operations<R>(
        state: impl MutState<State = Self>,
        f: impl FnOnce(Q::Operations<'_>) -> R,
    ) -> Result<R, OperateError>
    where
        Q: OperationSet,
    {
        let mut f = Some(f);
        Self::transact(state, |tx| {
            tx.with_named_operations(|ops| f.take().expect("one batch")(ops))
        })
    }

    /// Ends a live tree and publishes [`Termination::Ended`].
    pub fn end(state: impl MutState<State = Self>) {
        Self::transact(state, |tx| tx.end());
    }
}

/// Synchronous operations in one [host transaction](DriverHost::transact).
/// Each driver entry transfers its ended nodes before another can start.
/// Callbacks and proofs passed here are already inside the borrow.
pub struct Transaction<'b, 'a, Q: Composition, P: DriverLifecycle<Q>> {
    host: &'b mut DriverHost<Q, P>,
    deferred: &'b mut Deferred<'a, Q>,
    armed: bool,
}

impl<'a, Q: Composition, P: DriverLifecycle<Q>> Transaction<'_, 'a, Q, P> {
    /// Observes the current state, including any earlier entry in this borrow.
    pub fn host(&self) -> &DriverHost<Q, P> {
        self.host
    }

    /// Updates protocol state, including any queues, alongside deferred work.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut P, &mut Deferred<'a, Q>) -> R) -> R {
        f(&mut self.host.lifecycle, self.deferred)
    }

    fn run<R>(
        &mut self,
        f: impl FnOnce(&mut DeferredDriver<'_, Q>) -> Result<R, OperateError>,
    ) -> Result<R, OperateError> {
        // A caller may have caught a driver panic within the transaction.
        self.host.collect(self.deferred, Termination::Completed);
        let Some(tree) = &mut self.host.tree else {
            return Err(if self.host.unwound() {
                OperateError::Panicked
            } else {
                OperateError::Ended
            });
        };
        let result = f(&mut tree.with_deferred_wake(self.deferred.outer()));
        self.host.collect(self.deferred, Termination::Completed);
        result
    }

    /// Borrows the full operation view at a live address.
    pub fn operate<K: NodeKind, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Q::View<'v>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: OperationView<K>,
    {
        self.run(|d| d.operate(at, f))
    }

    /// Borrows public needs, evaluating nested capability proofs under the
    /// borrow. Use [`AuthorizedProof::public`] beforehand and [`Self::lend_checked`]
    /// here to keep those callbacks outside the borrow.
    pub fn lend_public<K: NodeKind, N: PublicNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.run(|d| d.lend_public::<K, N, R>(at, f))
    }

    /// Checks authority and lends needs under the state borrow. For proofs
    /// that may reenter or panic, use [`AuthorizedProof::new`] before the
    /// transaction and [`Self::lend_checked`] inside it.
    pub fn lend_authorized<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: N::Proof,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.run(|d| d.lend_authorized::<K, N, R>(at, proof, f))
    }

    /// Consumes a proof checked before the transaction and lends `N` without
    /// running any authority callbacks. The proof is spent even if the host
    /// has stopped or the address has no live node.
    pub fn lend_checked<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        _proof: AuthorizedProof<N>,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.run(|d| d.lend::<K, N, R>(at, f))
    }

    /// Runs a named batch as one driver entry.
    pub fn with_named_operations<R>(
        &mut self,
        f: impl FnOnce(Q::Operations<'_>) -> R,
    ) -> Result<R, OperateError>
    where
        Q: OperationSet,
    {
        self.run(|d| d.with_named_operations(f))
    }

    fn poll_with(&mut self, task: Waker, responder: &mut impl Respond<Q>) -> Poll<()> {
        let mut task = Some(task);
        let poll = self
            .run(|driver| Ok(driver.poll_with(task.take().expect("one poll"), responder)))
            .unwrap_or(Poll::Ready(()));
        // A stopped host skips the entry. Retire even an unused waker outside
        // the caller's outermost borrow.
        if let Some(task) = task {
            self.deferred.wakes().discard(task);
        }
        poll
    }

    fn stop(&mut self, reason: Termination) {
        self.host.collect(self.deferred, Termination::Completed);
        if let Some(tree) = &mut self.host.tree {
            tree.with_deferred_wake(self.deferred.outer()).end();
            self.host.collect(self.deferred, reason);
        }
    }

    /// Ends the tree and publishes its summary before returning.
    pub fn end(&mut self) {
        self.stop(Termination::Ended);
    }
}

impl<Q: Composition, P: DriverLifecycle<Q>> Drop for Transaction<'_, '_, Q, P> {
    fn drop(&mut self) {
        if self.armed {
            // Publish before leaving the borrow. Even a failing lifecycle
            // callback must not replace the original panic.
            let mut steps = Steps::new();
            steps.run(|| self.host.publish(Termination::Panicked, self.deferred));
        }
    }
}

/// A [`DriverClaim`] transaction that can poll and stop its own tree.
///
/// Use [`DriverClaim::transact_claim`] or [`DriverClaim::transact_claim_deferred`]
/// to check protocol state, poll and inspect the outcome under one borrow.
/// The underlying transaction stays private so callers cannot swap in a
/// transaction from another host.
///
/// If polling is conditional, keep the task waker outside the closure until
/// needed, or use [`Self::update`] to queue an unused waker for deferred release.
///
/// ```compile_fail,E0451
/// use nitori_driver::{call::Composition, host::{ClaimTransaction, Transaction}};
///
/// fn forge<Q: Composition>(tx: &mut Transaction<'_, '_, Q, ()>) {
///     let _ = ClaimTransaction { tx };
/// }
/// ```
pub struct ClaimTransaction<'c, 'b, 'a, Q: Composition, P: DriverLifecycle<Q>> {
    tx: &'c mut Transaction<'b, 'a, Q, P>,
}

impl<'a, Q: Composition, P: DriverLifecycle<Q>> ClaimTransaction<'_, '_, 'a, Q, P> {
    /// Observes the host, including the outcome of a poll in this transaction.
    pub fn host(&self) -> &DriverHost<Q, P> {
        self.tx.host()
    }

    /// Updates protocol state and queues work for release after the borrow.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut P, &mut Deferred<'a, Q>) -> R) -> R {
        self.tx.update(f)
    }

    /// Borrows the full operation view at a live address.
    pub fn operate<K: NodeKind, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Q::View<'v>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: OperationView<K>,
    {
        self.tx.operate(at, f)
    }

    /// Lends public needs, evaluating nested capability proofs under the borrow.
    pub fn lend_public<K: NodeKind, N: PublicNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.tx.lend_public::<K, N, R>(at, f)
    }

    /// Checks authority and lends needs under the borrow. Use [`Self::lend_checked`]
    /// with a proof prepared beforehand to keep authorization outside the borrow.
    pub fn lend_authorized<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: N::Proof,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.tx.lend_authorized::<K, N, R>(at, proof, f)
    }

    /// Consumes a prechecked proof as in [`Transaction::lend_checked`], without
    /// repeating authorization under the state borrow.
    pub fn lend_checked<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: AuthorizedProof<N>,
        f: impl for<'v> FnOnce(Lent<'v, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.tx.lend_checked(at, proof, f)
    }

    /// Runs a named batch as one driver entry.
    pub fn with_named_operations<R>(
        &mut self,
        f: impl FnOnce(Q::Operations<'_>) -> R,
    ) -> Result<R, OperateError>
    where
        Q: OperationSet,
    {
        self.tx.with_named_operations(f)
    }

    /// Polls with the composition's responder. Clone `task` before borrowing.
    pub fn poll(&mut self, task: Waker) -> Poll<()> {
        self.poll_with(task, &mut CompositionResponder)
    }

    /// Polls with a synchronous responder and publishes termination before
    /// returning. Clone `task` before borrowing. If the host has stopped,
    /// returns ready and queues the unused waker for release after the borrow.
    pub fn poll_with(&mut self, task: Waker, responder: &mut impl Respond<Q>) -> Poll<()> {
        self.tx.poll_with(task, responder)
    }

    /// Stops a live tree and publishes `reason` once. Destruction and
    /// notifications wait for the transaction's deferred work to be released.
    pub fn stop(&mut self, reason: Termination) {
        self.tx.stop(reason);
    }

    /// Ends a live tree and publishes [`Termination::Ended`] before returning.
    pub fn end(&mut self) {
        self.tx.end();
    }
}

/// The single owner of polling. Dropping a live claim ends the tree and
/// publishes [`Termination::DriverDropped`]. A completed claim cannot restart.
#[must_use = "poll this claim, dropping it tears down the live connection"]
pub struct DriverClaim<S, Q, P>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
    state: S,
    marker: core::marker::PhantomData<fn() -> DriverHost<Q, P>>,
}

// Polling accesses the wrapper through MutState only. It is never pinned.
impl<S, Q, P> Unpin for DriverClaim<S, Q, P>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
}

impl<S, Q, P> DriverClaim<S, Q, P>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
    /// Accesses the same transactions when this claim owns the only state handle.
    pub fn transact<'a, R>(&mut self, f: impl FnOnce(&mut Transaction<'_, 'a, Q, P>) -> R) -> R {
        DriverHost::transact(&mut self.state, f)
    }

    /// Runs a [host transaction](DriverHost::transact_deferred) with caller-owned
    /// cleanup. Create `deferred` before taking any enclosing guards and release
    /// it after all guards are gone. Unwinds propagate through the guards.
    pub fn transact_deferred<'a, R>(
        &mut self,
        deferred: &mut Deferred<'a, Q>,
        f: impl FnOnce(&mut Transaction<'_, 'a, Q, P>) -> R,
    ) -> R {
        self.state
            .with_mut(|host| host.transact_deferred(deferred, f))
    }

    /// Runs operations and polls under one state borrow, releasing deferred
    /// work after that borrow as in [`Self::transact`]. Prepare wakers and
    /// [`AuthorizedProof`] values before entering the transaction.
    pub fn transact_claim<'a, R>(
        &mut self,
        f: impl FnOnce(&mut ClaimTransaction<'_, '_, 'a, Q, P>) -> R,
    ) -> R {
        self.transact(|tx| f(&mut ClaimTransaction { tx }))
    }

    /// Runs operations and polls under one state borrow with caller-owned
    /// cleanup. Prepare wakers, proofs and `deferred` before taking any guards.
    /// Release the batch after all guards are gone. Unwinds propagate through
    /// the guards as in [`Self::transact_deferred`].
    pub fn transact_claim_deferred<'a, R>(
        &mut self,
        deferred: &mut Deferred<'a, Q>,
        f: impl FnOnce(&mut ClaimTransaction<'_, '_, 'a, Q, P>) -> R,
    ) -> R {
        self.transact_deferred(deferred, |tx| f(&mut ClaimTransaction { tx }))
    }

    /// Polls with a caller-supplied synchronous responder. Clones the task
    /// waker before borrowing and retires it outside the borrow.
    pub fn poll_with(&mut self, cx: &mut Context<'_>, responder: &mut impl Respond<Q>) -> Poll<()> {
        let task = cx.waker().clone();
        self.transact(|tx| tx.poll_with(task, responder))
    }

    /// Polls with a synchronous responder under an enclosing borrow. Clone
    /// `task` and create `deferred` before borrowing. Release the batch after
    /// leaving every borrow, as for [`Self::transact_deferred`].
    pub fn poll_with_deferred(
        &mut self,
        task: Waker,
        responder: &mut impl Respond<Q>,
        deferred: &mut Deferred<'_, Q>,
    ) -> Poll<()> {
        self.transact_deferred(deferred, |tx| tx.poll_with(task, responder))
    }

    /// Like [`Self::poll_with_deferred`], using the composition's responder.
    /// Clone `task` before taking any guards and release `deferred` after them.
    pub fn poll_deferred(&mut self, task: Waker, deferred: &mut Deferred<'_, Q>) -> Poll<()> {
        self.poll_with_deferred(task, &mut CompositionResponder, deferred)
    }

    /// Ends a live tree and publishes `reason` once. The tree and notifications
    /// stay in `deferred` for release outside all guards. Dropping this claim
    /// afterwards cannot end the tree again.
    pub fn stop_deferred(&mut self, reason: Termination, deferred: &mut Deferred<'_, Q>) {
        self.transact_deferred(deferred, |tx| tx.stop(reason));
    }
}

impl<S, Q, P> Future for DriverClaim<S, Q, P>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.get_mut().poll_with(cx, &mut CompositionResponder)
    }
}

impl<S, Q, P> Drop for DriverClaim<S, Q, P>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
    fn drop(&mut self) {
        let mut steps = Steps::new();
        steps.run(|| self.transact(|tx| tx.stop(Termination::DriverDropped)));
    }
}
