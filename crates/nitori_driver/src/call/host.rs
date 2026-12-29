//! What the driver keeps of a call and lends with it: the priority its
//! waker is handled at, and the waits for the requests it put in.
use alloc::{
    sync::{Arc, Weak},
    task::Wake,
    vec::Vec,
};
use core::{
    cell::Cell,
    future::Future,
    panic::{RefUnwindSafe, UnwindSafe},
    pin::Pin,
    ptr,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    task::{Context, Poll, RawWakerVTable, Waker},
};

use crate::driver::{CallWaker, OuterWake, SettleSlot};

/// The driver borrows the waker for the poll while lending the host.
pub(crate) struct HostedCall<P> {
    pub(crate) waker: Waker,
    pub(crate) host: CallHost<P>,
}

impl<P> HostedCall<P> {
    pub(crate) fn new(p: P, call: Arc<CallWaker>) -> Self {
        let waker = Waker::from(call.clone());
        let state = CallState {
            wake_priority: Cell::new(p),
            deferred: Vec::new(),
            call,
            root: WakerId::of(&waker),
            inline: Cell::new(None),
            others: Cell::default(),
        };
        Self {
            waker,
            host: CallHost { state: Some(state) },
        }
    }
}

/// The driver's side of one call. Its state moves into the loan and
/// back, then travels with any waits until the batch is complete.
///
/// The pack names this type in its public traits.
pub struct CallHost<P> {
    state: Option<CallState<P>>,
}

pub(crate) struct CallState<P> {
    wake_priority: Cell<P>,
    // OuterWake can cover multiple entries, even released out of order.
    deferred: Vec<(P, Arc<AtomicBool>)>,
    call: Arc<CallWaker>,
    root: WakerId,
    inline: Cell<Option<P>>,
    others: Cell<Vec<(P, Arc<SettleSlot>)>>,
}

impl<P: Copy> CallHost<P> {
    #[cfg(test)]
    pub(crate) fn state(&self) -> &CallState<P> {
        // The driver handles one item at a time and restores its state
        // before handling any more marks or polling another call.
        self.state.as_ref().expect("the call is between loans")
    }

    pub(super) fn lend<R>(&mut self, f: impl FnOnce(CallState<P>) -> (R, CallState<P>)) -> R {
        // The pack invokes the lending closure once, with exclusive access.
        let (result, state) = f(self.state.take().expect("the call is between loans"));
        self.state = Some(state);
        result
    }

    pub(crate) fn take_wake_priority(&mut self) -> P
    where
        P: Ord,
    {
        self.state
            .as_mut()
            .expect("the call is between loans")
            .take_wake_priority()
    }

    pub(crate) fn take_settles(&mut self, pending: bool) -> Option<Settles<P>> {
        let state = self
            .state
            .take_if(|state| state.inline.get().is_some() || !state.others.get_mut().is_empty())?;
        Some(Settles { state, pending })
    }
}

impl<P: Copy> CallState<P> {
    pub(crate) fn take_wake_priority(&mut self) -> P
    where
        P: Ord,
    {
        let mut priority = self.wake_priority.get();
        self.deferred.retain(|(p, delivered)| {
            if delivered.load(SeqCst) {
                priority = priority.max(*p);
                false
            } else {
                true
            }
        });
        priority
    }

    pub(super) fn set_wake_priority(&self, p: P) {
        self.wake_priority.set(p);
    }

    pub(crate) fn settle(&self, p: P) -> Settle {
        let other = if self.call.settle.claim() {
            self.inline.set(Some(p));
            None
        } else {
            let mut others = self.others.take();
            // Successive cancellations during one loan can reuse a slot.
            let slot = if let Some((priority, slot)) = others.last_mut()
                && slot.claim()
            {
                *priority = p;
                slot.clone()
            } else {
                let slot = Arc::new(SettleSlot::default());
                slot.state.store(CREATED, SeqCst);
                others.push((p, slot.clone()));
                slot
            };
            self.others.set(others);
            Some(slot)
        };
        Settle {
            call: self.call.clone(),
            root: self.root,
            other,
            registration: None,
        }
    }
}

/// The driver owns the priorities, so the future is independent of the
/// composition's priority type. The state keeps the slots alive even if
/// a request removes their node.
pub(crate) struct Settles<P> {
    state: CallState<P>,
    pending: bool,
}

impl<P: Ord + Copy> Settles<P> {
    /// Complete every wait, including those moved out of a call that
    /// returned or whose node ended. Only suspended waits rank a call.
    pub(crate) fn finish(
        mut self,
        host: Option<&mut CallHost<P>>,
        outer: Option<&mut OuterWake>,
    ) -> Option<P> {
        let state = &mut self.state;
        // A wait can outlive the driver. If a branch wake unwinds, the
        // requests have still been handled, so finish the rest of the batch.
        struct Remaining<'a, P> {
            slots: alloc::vec::Drain<'a, (P, Arc<SettleSlot>)>,
            outer: Option<&'a mut OuterWake>,
        }
        impl<P> Drop for Remaining<'_, P> {
            fn drop(&mut self) {
                for (_, slot) in &mut self.slots {
                    slot.finish(self.outer.as_deref_mut());
                }
            }
        }
        let mut remaining = Remaining {
            slots: state.others.get_mut().drain(..),
            outer,
        };
        let mut priority = None;
        let mut deferred = None;
        let mut rank = |p, completion| match completion {
            Completion::Immediate => priority = priority.max(Some(p)),
            Completion::Deferred => deferred = deferred.max(Some(p)),
            Completion::Idle => {}
        };
        if let Some(p) = state.inline.take() {
            rank(p, state.call.settle.finish(remaining.outer.as_deref_mut()));
        }
        for (p, slot) in &mut remaining.slots {
            rank(p, slot.finish(remaining.outer.as_deref_mut()));
        }
        if self.pending
            && host.is_some()
            && let (Some(p), Some(outer)) = (deferred, remaining.outer.as_deref_mut())
        {
            let delivered = outer.resume_after_branches(state.call.clone());
            state.deferred.push((p, delivered));
        }
        drop(remaining);

        // The call keeps its head alive, so the node number cannot be
        // reused during this batch. Only a live node still has a host.
        let host = host?;
        host.state = Some(self.state);
        if self.pending { priority } else { None }
    }
}

// One future owns a slot from creation through drop, even if it lives
// across several loans. Only the driver can publish READY. POISONED
// is a separate bit that survives both completion and cancellation.
const FREE: usize = 0;
const CREATED: usize = 1;
const DIRECT: usize = 2;
const BRANCH: usize = 3;
const READY: usize = 4;
const CANCELLED: usize = 5;
const POISONED: usize = 8;

/// A panic cloning a waker interrupts registration.
/// Preserve a concurrent completion when retiring the slot.
struct Registering<'a>(&'a SettleSlot);

impl Drop for Registering<'_> {
    fn drop(&mut self) {
        self.0.state.fetch_or(POISONED, SeqCst);
    }
}

enum Completion {
    Idle,
    Immediate,
    Deferred,
}

/// Only the latest registration may wake. Older wakers travel with it
/// to the end of the loan, including when the wait switches to direct.
struct Registration {
    current: Waker,
    retired: Vec<Waker>,
}
impl Wake for Registration {
    fn wake(self: Arc<Self>) {
        match Arc::try_unwrap(self) {
            Ok(registration) => registration.current.wake(),
            Err(shared) => shared.current.wake_by_ref(),
        }
    }
}

impl SettleSlot {
    fn claim(&self) -> bool {
        // The driver is the sole claimant and never claims during finish.
        // Only a healthy slot returns to FREE. From that read until the
        // new future is handed out, the driver has sole access.
        if self.state.load(SeqCst) != FREE {
            return false;
        }
        self.state.store(CREATED, SeqCst);
        true
    }

    fn register(&self, previous: &mut Option<Weak<Registration>>, waker: &Waker) {
        let guard = Registering(self);
        let old = previous.as_ref().and_then(Weak::upgrade);
        if old.as_ref().is_some_and(|old| old.current.will_wake(waker)) {
            core::mem::forget(guard);
            return;
        }
        let current = waker.clone();
        // The slot owns the only strong reference between polls. Recover
        // its vector for reuse unless finish concurrently took ownership.
        drop(self.branch.take());
        let mut retired = Vec::new();
        if let Some(old) = old.and_then(Arc::into_inner) {
            retired = old.retired;
            retired.push(old.current);
        }
        let registration = Arc::new(Registration { current, retired });
        *previous = Some(Arc::downgrade(&registration));
        self.branch.register(&Waker::from(registration));
        core::mem::forget(guard);
    }

    fn finish(&self, outer: Option<&mut OuterWake>) -> Completion {
        // A concurrent drop must leave the slot free or retired. A poll
        // that wins the race decides which branch, if any, to wake.
        let mut old = self.state.load(SeqCst);
        loop {
            if old & !POISONED == FREE {
                return Completion::Idle;
            }
            let ready = READY | (old & POISONED);
            match self.state.compare_exchange_weak(old, ready, SeqCst, SeqCst) {
                Ok(_) => break,
                Err(changed) => old = changed,
            }
        }
        let branch = self.branch.take();
        if old & !POISONED == CANCELLED {
            self.state.store(old & POISONED, SeqCst);
        }
        if let Some(waker) = branch {
            match (old == BRANCH, outer) {
                (true, Some(slot)) => {
                    slot.branch(waker);
                    return Completion::Deferred;
                }
                (true, None) => waker.wake(),
                (false, Some(slot)) => slot.retire_branch(waker),
                (false, None) => drop(waker),
            }
        }
        if matches!(old & !POISONED, DIRECT | BRANCH) {
            Completion::Immediate
        } else {
            Completion::Idle
        }
    }
}

/// The same data and vtable identity that `Waker::will_wake` compares.
/// The wait owns the Arc behind this waker, so the address cannot be
/// reused. The address is only compared, never dereferenced.
#[derive(Clone, Copy)]
struct WakerId {
    data: usize,
    vtable: &'static RawWakerVTable,
}

impl WakerId {
    fn of(waker: &Waker) -> Self {
        Self {
            data: waker.data().addr(),
            vtable: waker.vtable(),
        }
    }

    fn matches(self, waker: &Waker) -> bool {
        self.data == waker.data().addr() && ptr::eq(self.vtable, waker.vtable())
    }
}

/// Waits for the driver to handle the requests from the loan that
/// created this future. See [`Loan::settle`](super::Loan::settle).
///
/// Every poll before the driver finishes that batch returns `Pending`,
/// including repeated polls in the same loan. The wait becomes ready
/// even if a request ends the call's node.
///
/// A direct `.await` queues the suspended call at the requested priority
/// `p` without waking the outer task. The driver also wakes any registered
/// branch. With [deferred wakes](crate::driver::OuterWake), the branch
/// runs only when the slot is released, possibly after the next call poll.
/// When an intermediate executor such as `FuturesUnordered`
/// forwards that wake to the call's standard waker, the call is queued at
/// the higher of `p` and its wake priority. The outer task may receive one
/// extra wake.
///
/// Dropping the future cancels only this wait. Replaced and cancelled
/// wakers are released with the batch, or with its deferred notifications.
/// Requests already submitted and other waits are unaffected.
///
/// If a panic during branch registration is caught, each subsequent
/// pending poll wakes its own task until the batch finishes.
///
/// If waking a branch panics, the driver completes the remaining waits
/// in this batch as it unwinds. A second panic then aborts the process.
#[must_use = "await the wait to resume after the driver handles the requests"]
pub struct Settle {
    call: Arc<CallWaker>,
    root: WakerId,
    other: Option<Arc<SettleSlot>>,
    registration: Option<Weak<Registration>>,
}

// A shared reference exposes no mutable state. Only the driver publishes
// READY, before it wakes a branch. Polling is exclusive, and an unwind
// during registration permanently disqualifies the slot from reuse.
// Further polls can still observe READY and otherwise wake themselves
// without relying on the interrupted registration.
impl UnwindSafe for Settle {}
impl RefUnwindSafe for Settle {}

impl Settle {
    fn slot(&self) -> &SettleSlot {
        self.other.as_deref().unwrap_or(&self.call.settle)
    }
}
impl Future for Settle {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        let slot = this.other.as_deref().unwrap_or(&this.call.settle);
        let old = slot.state.load(SeqCst);
        if old & READY != 0 {
            return Poll::Ready(());
        }
        let next = if old & POISONED != 0 {
            // Keep the wait's priority without registering another waker.
            cx.waker().wake_by_ref();
            POISONED | DIRECT
        } else if this.root.matches(cx.waker()) {
            DIRECT
        } else {
            slot.register(&mut this.registration, cx.waker());
            BRANCH
        };
        // A wait can be moved outside the call. If the driver finished
        // concurrently with registration, no wake is needed to make progress.
        if slot
            .state
            .compare_exchange(old, next, SeqCst, SeqCst)
            .is_err()
        {
            if next == BRANCH {
                drop(slot.branch.take());
            }
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

impl Drop for Settle {
    fn drop(&mut self) {
        let slot = self.slot();
        // Revoke the registration immediately. Until finish drains it,
        // the slot must not be reused by another wait in the same loan.
        slot.state.update(SeqCst, SeqCst, |old| {
            if old & READY == 0 && self.registration.is_some() {
                CANCELLED | (old & POISONED)
            } else {
                old & POISONED
            }
        });
    }
}
