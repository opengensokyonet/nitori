//! Dispatch of the last poll's waker across an enclosing borrow.
use super::{
    AuthorizedNeed, Driver, Lend, Lent, OperateError, OperationSet, OperationView, Phase,
    PublicNeed,
};
use crate::{
    call::{Composition, Respond, RootOf},
    need::Need,
    structure::{KeyAddress, NodeKind},
};
use alloc::{sync::Arc, task::Wake, vec::Vec};
use core::{
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    task::{Poll, Waker},
};
use nitori_sync::unwinding::Steps;

/// Holds notifications and replaced wakers until the enclosing borrow ends.
///
/// Declare this **before** taking any locks or borrowing the connection.
/// Pass it to [`Driver::with_deferred_wake`] and drop it (or call
/// [`notify`](Self::notify)) after releasing all guards. A single slot
/// can cover multiple entries and drivers. Repeated requests on one
/// registration coalesce. A replacement keeps any earlier notification.
///
/// On unwind, the driver records the wake and the slot dispatches on drop.
/// With `std` and unwinding enabled, each action is isolated. The first
/// panic is resumed after dispatch unless already unwinding. Without
/// `std` a panic can interrupt cleanup.
#[derive(Default)]
#[must_use = "release the slot only after leaving all enclosing borrows"]
pub struct OuterWake {
    branches: Vec<Waker>,
    resumes: Vec<Resume>,
    held: Vec<Hold>,
    retired: Vec<Waker>,
}

impl Drop for OuterWake {
    fn drop(&mut self) {
        // Forwarded branch wakes coalesce while the registrations are held.
        let mut steps = Steps::new();
        for branch in self.branches.drain(..) {
            steps.run(|| branch.wake());
        }
        for resume in self.resumes.drain(..) {
            steps.run(|| {
                resume.delivered.store(true, SeqCst);
                resume.call.wake_by_ref();
            });
            steps.run(|| drop(resume));
        }
        for hold in self.held.drain(..) {
            steps.run(|| hold.release());
            // The final registration can itself own a panicking destructor.
            steps.run(|| drop(hold));
        }
        for old in self.retired.drain(..) {
            steps.run(|| drop(old));
        }
        steps.finish();
    }
}

// These run after the branch callbacks, before releasing outer holds.
// Publish a mark even if a concurrent poll consumed the forwarded wake.
struct Resume {
    call: Arc<super::CallWaker>,
    delivered: Arc<AtomicBool>,
}
impl OuterWake {
    pub(crate) fn resume_after_branches(&mut self, call: Arc<super::CallWaker>) -> Arc<AtomicBool> {
        let delivered = Arc::new(AtomicBool::new(false));
        self.resumes.push(Resume {
            call,
            delivered: delivered.clone(),
        });
        delivered
    }

    pub(crate) fn retire_branch(&mut self, waker: Waker) {
        self.retired.push(waker);
    }

    pub(crate) fn branch(&mut self, waker: Waker) {
        self.branches.push(waker);
    }

    /// Create an empty slot outside the shared borrow.
    pub const fn new() -> Self {
        Self {
            branches: Vec::new(),
            resumes: Vec::new(),
            held: Vec::new(),
            retired: Vec::new(),
        }
    }

    /// Release the registrations and dispatch pending wakes now.
    pub fn notify(self) {
        drop(self)
    }

    pub(super) fn retire<Q: Composition>(&mut self, core: &mut super::Core<Q>) {
        if let Some(outer) = core.outer.take() {
            self.retired.push(match outer {
                Outer::Direct(waker) => waker,
                Outer::Shared(registration) => Waker::from(registration),
            });
        }
        if let Some(waker) = core.shared.take_outer() {
            self.retired.push(waker);
        }
    }

    fn hold(&mut self, registration: &Arc<Registration>) {
        if self
            .held
            .last()
            .is_some_and(|last| Arc::ptr_eq(&last.0, registration))
        {
            return;
        }
        registration.state.fetch_add(HOLD, SeqCst);
        self.held.push(Hold(registration.clone()));
    }
}

// The low bit means a wake is due. Each outstanding slot adds two. One
// atomic transition orders a racing call wake against the last release:
// either the release sees the bit or the caller sees no holds.
const PENDING: usize = 1;
const HOLD: usize = 2;

pub(super) struct Registration {
    waker: Waker,
    state: AtomicUsize,
}

impl Registration {
    fn held(waker: Waker, slot: &mut OuterWake) -> Arc<Self> {
        let registration = Arc::new(Self {
            waker,
            state: AtomicUsize::new(0),
        });
        slot.hold(&registration);
        registration
    }

    fn request(&self) {
        if self
            .state
            .try_update(SeqCst, SeqCst, |state| {
                (state >= HOLD).then_some(state | PENDING)
            })
            .is_err()
        {
            self.waker.wake_by_ref();
        }
    }
}

// Only the atomic call-waker slot needs a Waker. It can signal synchronously
// from a call being polled, including during registration itself.
impl Wake for Registration {
    fn wake(self: Arc<Self>) {
        self.request();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.request();
    }
}

struct Hold(Arc<Registration>);
impl Hold {
    fn release(&self) {
        let old = self.0.state.update(SeqCst, SeqCst, |state| {
            if state < 2 * HOLD { 0 } else { state - HOLD }
        });
        if old == (HOLD | PENDING) {
            self.0.waker.wake_by_ref();
        }
    }
}

#[derive(Clone)]
pub(super) enum Outer {
    Direct(Waker),
    Shared(Arc<Registration>),
}

impl Outer {
    pub(super) fn wake(self) {
        match self {
            Self::Direct(waker) => waker.wake(),
            Self::Shared(registration) => registration.request(),
        }
    }

    // The slot already owns the registration. During a shared entry this
    // only transfers the obligation to wake, without cloning or dispatching.
    pub(super) fn on_unwind(&self) {
        match self {
            Self::Direct(waker) => {
                let mut steps = Steps::new();
                steps.run(|| waker.wake_by_ref());
            }
            Self::Shared(registration) => registration.request(),
        }
    }
}

// The poll may unwind before it has registered the waker with the calls.
struct PollEntry<'a>(&'a Registration);
impl Drop for PollEntry<'_> {
    fn drop(&mut self) {
        self.0.state.fetch_or(PENDING, SeqCst);
    }
}

pub(super) enum PollOuter<'a> {
    Direct(&'a Waker),
    Shared(&'a Arc<Registration>, &'a mut OuterWake),
}

/// An entry to a driver whose outer notifications belong to an [`OuterWake`].
/// The operations have the same results and panic boundaries as on [`Driver`].
#[must_use = "use this entry to defer notifications until the outer borrow ends"]
pub struct DeferredDriver<'a, Q: Composition> {
    driver: &'a mut Driver<Q>,
    slot: &'a mut OuterWake,
}

impl<Q: Composition> Driver<Q> {
    /// Defer settle branch wakes, outer wakes and disposal of replaced wakers until `slot` is
    /// released. Keep `slot` outside the outermost lock or borrow, including
    /// on panic. Use [`Driver::take_ended`] separately for ended nodes.
    ///
    /// ```
    /// use nitori_driver::{call::Composition, driver::{Driver, OuterWake}};
    /// use std::{cell::RefCell, task::{Context, Poll}};
    /// fn poll<Q: Composition>(cell: &RefCell<Driver<Q>>, cx: &Context<'_>) -> Poll<()> {
    ///     let mut slot = OuterWake::new();
    ///     let waker = cx.waker().clone();
    ///     let result = cell.borrow_mut().with_deferred_wake(&mut slot).poll(waker);
    ///     slot.notify();
    ///     result
    /// }
    /// ```
    pub fn with_deferred_wake<'a>(&'a mut self, slot: &'a mut OuterWake) -> DeferredDriver<'a, Q> {
        match &mut self.phase {
            Phase::Ended(Some(ended)) => ended.retire_outer(slot),
            Phase::Ended(None) | Phase::Panicked => {}
            // An unwound entry left the tree for the next entry to drop.
            // No call on that tree can run again.
            Phase::Live(core) if core.running => slot.retire(core),
            Phase::Live(core) => match core.outer.take() {
                None => {}
                Some(Outer::Shared(registration)) => {
                    slot.hold(&registration);
                    core.outer = Some(Outer::Shared(registration));
                }
                Some(Outer::Direct(waker)) => {
                    let registration = Registration::held(waker, slot);
                    // Migrate both registrations on the first shared entry.
                    // A call that marks in the gap must still get a poll.
                    if let Some(old) = core.shared.take_outer() {
                        slot.retired.push(old);
                        core.shared.begin_poll(&Waker::from(registration.clone()));
                        if core.shared.has_marks() {
                            registration.request();
                        }
                    }
                    core.outer = Some(Outer::Shared(registration));
                }
            },
        }
        DeferredDriver { driver: self, slot }
    }
}

impl<Q: Composition> DeferredDriver<'_, Q> {
    /// [`Driver::operate`] with deferred notification.
    pub fn operate<K: NodeKind, O>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(<Q as OperationView<K>>::View<'a>) -> O,
    ) -> Result<Option<O>, OperateError>
    where
        Q: OperationView<K>,
    {
        self.driver.operate(at, f)
    }

    /// [`Driver::lend`] with deferred notification.
    pub fn lend<K: NodeKind, N: Need, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.driver.lend::<K, N, R>(at, f)
    }

    /// [`Driver::lend_authorized`] with deferred notification.
    pub fn lend_authorized<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: N::Proof,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.driver.lend_authorized::<K, N, R>(at, proof, f)
    }

    /// [`Driver::lend_public`] with deferred notification.
    pub fn lend_public<K: NodeKind, N: PublicNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.driver.lend_public::<K, N, R>(at, f)
    }

    /// [`Driver::operate_named`] with deferred notification.
    pub fn operate_named(&mut self) -> Q::Operations<'_>
    where
        Q: OperationSet,
    {
        self.driver.operate_named()
    }

    /// [`Driver::with_named_operations`] with deferred notification.
    pub fn with_named_operations<R>(
        &mut self,
        f: impl FnOnce(Q::Operations<'_>) -> R,
    ) -> Result<R, OperateError>
    where
        Q: OperationSet,
    {
        self.driver.with_named_operations(f)
    }

    /// [`Driver::end`] with deferred notification.
    pub fn end(&mut self) {
        self.driver.end()
    }

    /// Poll once. Clone the task waker before borrowing the driver.
    pub fn poll(&mut self, waker: Waker) -> Poll<()> {
        self.poll_with(waker, &mut crate::call::CompositionResponder)
    }

    /// [`Driver::poll_with`] with a waker acquired before borrowing the driver.
    pub fn poll_with(&mut self, waker: Waker, responder: &mut impl Respond<Q>) -> Poll<()> {
        let registration = if let Phase::Live(core) = &self.driver.phase
            && let Some(Outer::Shared(current)) = &core.outer
            && current.waker.will_wake(&waker)
        {
            self.slot.retired.push(waker);
            current.clone()
        } else {
            Registration::held(waker, self.slot)
        };
        let entry = PollEntry(&registration);
        let result = self
            .driver
            .poll_outer(PollOuter::Shared(&registration, self.slot), responder);
        core::mem::forget(entry);
        result
    }
}
