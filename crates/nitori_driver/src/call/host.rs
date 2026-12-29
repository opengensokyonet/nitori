//! What the driver keeps of a call and lends with it: the priority its
//! waker is handled at, and the waits for the requests it put in.
use alloc::{sync::Arc, vec::Vec};
use core::{
    cell::Cell,
    future::Future,
    panic::{RefUnwindSafe, UnwindSafe},
    pin::Pin,
    ptr,
    sync::atomic::Ordering::SeqCst,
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
    call: Arc<CallWaker>,
    root: WakerId,
    inline: Cell<Option<P>>,
    others: Cell<Vec<(P, Arc<SettleSlot>)>>,
}

impl<P: Copy> CallHost<P> {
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

    pub(crate) fn take_settles(&mut self, pending: bool) -> Option<Settles<P>> {
        let state = self
            .state
            .take_if(|state| state.inline.get().is_some() || !state.others.get_mut().is_empty())?;
        Some(Settles { state, pending })
    }
}

impl<P: Copy> CallState<P> {
    pub(crate) fn wake_priority(&self) -> P {
        self.wake_priority.get()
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

impl<P: Ord> Settles<P> {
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
        let mut priority = state
            .inline
            .take()
            .filter(|_| state.call.settle.finish(remaining.outer.as_deref_mut()));
        for (p, slot) in &mut remaining.slots {
            if slot.finish(remaining.outer.as_deref_mut()) {
                priority = priority.max(Some(p));
            }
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
const POISONED: usize = 8;

/// A panic cloning a waker can leave AtomicWaker locked for registration.
/// Preserve a concurrent completion when retiring the slot.
struct Registering<'a>(&'a SettleSlot);

impl Drop for Registering<'_> {
    fn drop(&mut self) {
        self.0.state.fetch_or(POISONED, SeqCst);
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

    fn register(&self, old: usize, waker: &Waker) {
        let guard = Registering(self);
        if old == BRANCH {
            // Keep the cell empty across either a panicking drop of the
            // old waker or a panicking clone of its replacement.
            drop(self.branch.take());
        }
        self.branch.register(waker);
        core::mem::forget(guard);
    }

    fn finish(&self, outer: Option<&mut OuterWake>) -> bool {
        // A concurrent drop must leave the slot free or retired. A poll
        // that wins the race decides which branch, if any, to wake.
        let mut old = self.state.load(SeqCst);
        loop {
            if old & !POISONED == FREE {
                return false;
            }
            let ready = READY | (old & POISONED);
            match self.state.compare_exchange_weak(old, ready, SeqCst, SeqCst) {
                Ok(_) => break,
                Err(changed) => old = changed,
            }
        }
        if old == BRANCH
            && let Some(waker) = self.branch.take()
        {
            match outer {
                Some(slot) => slot.branch(waker),
                None => waker.wake(),
            }
        }
        matches!(old & !POISONED, DIRECT | BRANCH)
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
/// Dropping the future cancels only this wait and releases its branch
/// waker. Requests already submitted and other waits are unaffected.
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
        let slot = self.slot();
        let old = slot.state.load(SeqCst);
        if old & READY != 0 {
            return Poll::Ready(());
        }
        let next = if old & POISONED != 0 {
            // Keep the wait's priority without registering another waker.
            cx.waker().wake_by_ref();
            POISONED | DIRECT
        } else if self.root.matches(cx.waker()) {
            if old == BRANCH {
                drop(slot.branch.take());
            }
            DIRECT
        } else {
            slot.register(old, cx.waker());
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
        let old = slot.state.load(SeqCst);
        if old == BRANCH {
            drop(slot.branch.take());
        }
        slot.state.store(old & POISONED, SeqCst);
    }
}
