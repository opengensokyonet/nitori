//! Transfer owned wakers out of critical sections. Clone before borrowing,
//! move wakers into a batch while borrowed and release it after the last borrow.

use crate::unwinding::Steps;
use alloc::vec::Vec;
use core::task::Waker;

/// Delivers notifications immediately, isolating each vtable call with [`Steps`].
/// Drop or finish the batch outside all critical sections.
#[derive(Debug, Default)]
#[must_use = "keep the batch alive until every notification has run"]
pub struct WakeBatch(Steps);

impl WakeBatch {
    /// Starts a batch with no recorded panic.
    pub const fn new() -> Self {
        Self(Steps::new())
    }

    /// Wakes a task now, deferring panic propagation until the batch ends.
    pub fn wake(&mut self, task: Waker) {
        self.0.run(|| task.wake());
    }

    /// Releases a waker now under the same panic policy.
    pub fn discard(&mut self, task: Waker) {
        self.0.run(|| drop(task));
    }

    /// Ends delivery and resumes the first panic, if appropriate.
    pub fn finish(self) {
        self.0.finish();
    }
}

#[derive(Debug)]
enum Action {
    Wake(Waker),
    Discard(Waker),
}

/// A FIFO of deferred notifications and releases. The first two fit inline,
/// so replacing a registration or passing one turn needs no allocation.
/// Larger bursts use a vector. Dropping the FIFO delivers all pending actions.
#[derive(Debug, Default)]
#[must_use = "release pending wakers outside all state borrows"]
pub struct Wakes {
    first: Option<Action>,
    second: Option<Action>,
    rest: Vec<Action>,
}

impl Wakes {
    /// Creates an empty FIFO.
    pub const fn new() -> Self {
        Self {
            first: None,
            second: None,
            rest: Vec::new(),
        }
    }

    /// Reserves space for a known burst before entering the critical section.
    /// Up to two actions need no heap storage.
    pub fn with_capacity(actions: usize) -> Self {
        Self {
            first: None,
            second: None,
            rest: Vec::with_capacity(actions.saturating_sub(2)),
        }
    }

    fn push(&mut self, action: Action) {
        if self.first.is_none() {
            self.first = Some(action);
        } else if self.second.is_none() {
            self.second = Some(action);
        } else {
            self.rest.push(action);
        }
    }

    /// Schedules a wake without calling the waker.
    pub fn wake(&mut self, task: Waker) {
        self.push(Action::Wake(task));
    }

    /// Retains an obsolete waker until it can be dropped outside the borrow.
    pub fn discard(&mut self, task: Waker) {
        self.push(Action::Discard(task));
    }

    fn drain(&mut self) -> impl Iterator<Item = Action> + '_ {
        self.first
            .take()
            .into_iter()
            .chain(self.second.take())
            .chain(self.rest.drain(..))
    }

    /// Appends all actions from another FIFO without delivering them.
    pub fn collect(&mut self, other: &mut Self) {
        for action in other.drain() {
            self.push(action);
        }
    }

    /// Moves pending actions into a token for release by an outer caller.
    pub fn hold(&mut self) -> HeldWakes {
        HeldWakes(core::mem::take(self))
    }

    /// Delivers the pending actions outside the borrow, retaining spare capacity.
    pub fn flush(&mut self) {
        let mut batch = WakeBatch::new();
        for action in self.drain() {
            match action {
                Action::Wake(task) => batch.wake(task),
                Action::Discard(task) => batch.discard(task),
            }
        }
        batch.finish();
    }
}

impl Drop for Wakes {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Owns deferred actions across layers. Pass [`wakes`](Self::wakes) down
/// explicitly and let the token drop only after releasing the outermost borrow.
#[derive(Debug, Default)]
#[must_use = "dropping the token delivers all held notifications"]
pub struct HeldWakes(Wakes);

impl HeldWakes {
    /// Starts holding notifications.
    pub const fn new() -> Self {
        Self(Wakes::new())
    }

    /// Returns the destination for inner operations.
    pub fn wakes(&mut self) -> &mut Wakes {
        &mut self.0
    }

    /// Delivers all held actions now.
    pub fn release(self) {
        drop(self);
    }
}
