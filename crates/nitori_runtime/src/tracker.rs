use alloc::{boxed::Box, collections::BTreeMap, sync::Arc};
use core::{
    fmt, mem,
    pin::Pin,
    ptr,
    task::{Context, Poll, Waker},
};
use std::{
    panic::{catch_unwind, resume_unwind},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
};

use snafu::Snafu;

use crate::{Spawn, TaskHandle};

/// Registration failed because the tracker has closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("task tracker is closed"))]
pub struct TaskTrackerClosedError;

/// Tracks tasks through completion, panic and cancellation. Clones share
/// the same registrations. Closing stops admission without cancelling tasks.
///
/// ```
/// use nitori_runtime::TaskTracker;
///
/// let tracker = TaskTracker::new();
/// let token = tracker.token().unwrap();
/// tracker.close();
/// assert!(tracker.token().is_err());
/// drop(token);
/// let mut idle = tracker.wait_idle();
/// let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
/// assert!(std::pin::Pin::new(&mut idle).poll(&mut cx).is_ready());
/// ```
#[derive(Clone, Default)]
pub struct TaskTracker {
    state: Arc<Mutex<State>>,
}

type Waiters = BTreeMap<usize, Waker>;

#[derive(Default)]
struct State {
    active: usize,
    closed: bool,
    waiters: Waiters,
}

impl State {
    fn idle(&self) -> bool {
        self.closed && self.active == 0
    }

    fn take_if_idle(&mut self) -> Waiters {
        if self.idle() {
            mem::take(&mut self.waiters)
        } else {
            Waiters::new()
        }
    }
}

impl fmt::Debug for TaskTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (active, closed) = {
            let state = self.lock();
            (state.active, state.closed)
        };
        f.debug_struct("TaskTracker")
            .field("active", &active)
            .field("closed", &closed)
            .finish_non_exhaustive()
    }
}

impl TaskTracker {
    /// An open tracker with no tasks.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Register a task before submitting it. If closed, drop the future
    /// without calling the spawner and return [`TaskTrackerClosedError`].
    pub fn spawn<S, F>(
        &self,
        spawner: &S,
        future: F,
    ) -> Result<S::TaskHandle<F::Output>, TaskTrackerClosedError>
    where
        S: Spawn,
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let task = Tracked {
            future,
            _token: self.token()?,
        };
        Ok(spawner.spawn(task.run()))
    }

    /// Register and detach a task. It must arrange its own exit.
    /// The tracker observes exit only, so handle errors inside the task.
    pub fn spawn_detached<S, F>(&self, spawner: &S, future: F) -> Result<(), TaskTrackerClosedError>
    where
        S: Spawn,
        F: Future<Output = ()> + Send + 'static,
    {
        self.spawn(spawner, future)?.detach();
        Ok(())
    }

    /// Register work managed elsewhere. Hold the token until cleanup ends.
    pub fn token(&self) -> Result<TaskTrackerToken, TaskTrackerClosedError> {
        let mut state = self.lock();
        if state.closed {
            return Err(TaskTrackerClosedError);
        }
        // Every active token owns a strong reference, so the Arc reference
        // count bounds the counter even when tokens are forgotten.
        let token = TaskTrackerToken {
            tracker: self.clone(),
        };
        state.active += 1;
        Ok(token)
    }

    /// Permanently reject new registrations. Repeated calls have no effect.
    pub fn close(&self) {
        let waiters = {
            let mut state = self.lock();
            state.closed = true;
            state.take_if_idle()
        };
        broadcast(waiters);
    }

    /// Wait for both closure and the release of every registration.
    /// Each call can be cancelled independently by dropping its future.
    pub fn wait_idle(&self) -> WaitIdle {
        WaitIdle {
            tracker: Box::new(self.clone()),
        }
    }
}

// Before the first poll, field order drops the future before the token.
// Once polled, the awaited future is destroyed before the rest of self.
struct Tracked<F> {
    future: F,
    _token: TaskTrackerToken,
}

impl<F: Future> Tracked<F> {
    async fn run(self) -> F::Output {
        self.future.await
    }
}

/// One registration. Dropping the last token after closure wakes all waiters.
#[must_use = "dropping the token releases the registration"]
#[derive(Debug)]
pub struct TaskTrackerToken {
    tracker: TaskTracker,
}

impl Drop for TaskTrackerToken {
    fn drop(&mut self) {
        let waiters = {
            let mut state = self.tracker.lock();
            state.active -= 1;
            state.take_if_idle()
        };
        broadcast(waiters);
    }
}

/// An independent wait for a closed tracker to drain.
#[must_use = "await the future to wait for all registrations to be released"]
#[derive(Debug)]
pub struct WaitIdle {
    tracker: Box<TaskTracker>,
}

impl WaitIdle {
    // The box stays at a unique address across moves until Drop removes
    // the entry. No generation counter or history of cancelled waits.
    fn key(&self) -> usize {
        ptr::from_ref(&*self.tracker).addr()
    }
}

impl Future for WaitIdle {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let waker = cx.waker().clone();
        let old = {
            let mut state = self.tracker.lock();
            if state.idle() {
                return Poll::Ready(());
            }
            state.waiters.insert(self.key(), waker)
        };
        release(old);
        Poll::Pending
    }
}

impl Drop for WaitIdle {
    fn drop(&mut self) {
        let old = self.tracker.lock().waiters.remove(&self.key());
        release(old);
    }
}

fn release(old: Option<Waker>) {
    if thread::panicking() {
        if let Err(payload) = catch_unwind(|| drop(old)) {
            discard_secondary(payload);
        }
    } else {
        drop(old);
    }
}

fn discard_secondary(payload: Box<dyn core::any::Any + Send>) {
    // A secondary panic payload can itself panic on drop.
    if let Err(nested) = catch_unwind(core::panic::AssertUnwindSafe(|| drop(payload))) {
        mem::forget(nested);
    }
}

// A broken executor must not strand the other waiters. Propagate the first
// panic after notification, unless already unwinding through a token's Drop.
fn broadcast(waiters: Waiters) {
    let mut first = None;
    for waker in waiters.into_values() {
        // Keep the last strong reference alive until wake has finished
        // unwinding, so a panicking destructor cannot cause a double panic.
        let wake = catch_unwind(|| waker.wake_by_ref());
        let release = catch_unwind(|| drop(waker));
        for payload in [wake, release].into_iter().filter_map(Result::err) {
            if first.is_none() && !thread::panicking() {
                first = Some(payload);
            } else {
                discard_secondary(payload);
            }
        }
    }
    if let Some(payload) = first {
        resume_unwind(payload);
    }
}

#[cfg(test)]
mod tests;
