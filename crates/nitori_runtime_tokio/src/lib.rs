#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! Use an existing Tokio runtime for async tasks, blocking work and timers.
//! Keep the runtime alive and drive it while work is outstanding. Enable
//! its time driver before using timers.
//!
//! ```
//! use nitori_runtime::{Spawn, SpawnBlocking};
//! use nitori_runtime_tokio::TokioRuntime;
//!
//! let host = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
//! let runtime = TokioRuntime::from_handle(host.handle().clone());
//! let task = runtime.spawn(async { 21 });
//! let value = host.block_on(task).unwrap();
//! assert_eq!(host.block_on(runtime.spawn_blocking(move || value * 2)), Ok(42));
//! ```

use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    task::{Context, Poll, ready},
    time::{Duration, Instant},
};

use nitori_clock::MonotonicClock;
use nitori_clock_tokio::TokioClock;
use nitori_runtime::{Runtime, Spawn, SpawnBlocking, TaskHandle, TaskJoinError};
use snafu::Snafu;
use tokio::{
    runtime::{Handle, TryCurrentError},
    task::JoinHandle,
};

/// Why [`TokioRuntime::try_current`] could not capture the thread's runtime.
#[derive(Debug, Snafu)]
pub enum CurrentRuntimeError {
    /// The thread has no current Tokio runtime.
    #[snafu(display("no tokio runtime context on the current thread"))]
    MissingContext {
        /// Tokio's context lookup error.
        source: TryCurrentError,
    },
    /// The thread's runtime context has already been destroyed.
    #[snafu(display("tokio runtime thread-local context has been destroyed"))]
    ThreadLocalDestroyed {
        /// Tokio's context lookup error.
        source: TryCurrentError,
    },
}

/// A handle to one Tokio runtime, usable from other threads and runtimes.
#[derive(Clone, Debug)]
pub struct TokioRuntime {
    handle: Handle,
}

impl TokioRuntime {
    /// Bind to an existing runtime. Enable time on it to use the clock's timers.
    pub fn from_handle(handle: Handle) -> Self {
        Self { handle }
    }

    /// Capture the runtime currently entered on this thread.
    pub fn try_current() -> Result<Self, CurrentRuntimeError> {
        Handle::try_current()
            .map(Self::from_handle)
            .map_err(|source| {
                if source.is_missing_context() {
                    CurrentRuntimeError::MissingContext { source }
                } else {
                    debug_assert!(source.is_thread_local_destroyed());
                    CurrentRuntimeError::ThreadLocalDestroyed { source }
                }
            })
    }

    /// Access the underlying handle, for example to enter its context.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}

impl From<Handle> for TokioRuntime {
    fn from(handle: Handle) -> Self {
        Self::from_handle(handle)
    }
}

impl Spawn for TokioRuntime {
    type TaskHandle<T: Send + 'static> = TokioTaskHandle<T>;

    fn spawn<F>(&self, future: F) -> TokioTaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        TokioTaskHandle {
            inner: Some(self.handle.spawn(future)),
        }
    }
}

impl SpawnBlocking for TokioRuntime {
    type Blocking<T: Send + 'static> = TokioBlocking<T>;

    fn spawn_blocking<F, T>(&self, work: F) -> TokioBlocking<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        TokioBlocking {
            inner: Some(self.handle.spawn_blocking(work)),
        }
    }
}

impl Runtime for TokioRuntime {
    type Clock = TokioHandleClock;

    fn clock(&self) -> TokioHandleClock {
        TokioHandleClock {
            handle: self.handle.clone(),
        }
    }
}

/// A monotonic clock bound to the runtime that supplied it. Reading the clock
/// and creating a timer each enter that runtime for the duration of the call.
/// Creating a timer requires Tokio's time driver and panics if it is disabled.
#[derive(Clone, Debug)]
pub struct TokioHandleClock {
    handle: Handle,
}

impl MonotonicClock for TokioHandleClock {
    type Instant = Instant;
    type Sleep = <TokioClock as MonotonicClock>::Sleep;

    fn now(&self) -> Instant {
        let _guard = self.handle.enter();
        TokioClock.now()
    }

    fn checked_add(&self, at: Instant, by: Duration) -> Option<Instant> {
        TokioClock.checked_add(at, by)
    }

    fn sleep_until(&self, at: Instant) -> Self::Sleep {
        let _guard = self.handle.enter();
        TokioClock.sleep_until(at)
    }

    fn timer_granularity(&self) -> Duration {
        TokioClock.timer_granularity()
    }
}

fn poll_join<T>(
    inner: &mut Option<JoinHandle<T>>,
    cx: &mut Context<'_>,
) -> Poll<Result<T, TaskJoinError>> {
    let handle = inner.as_mut().expect("polled after completion");
    let result = ready!(Pin::new(handle).poll(cx));
    *inner = None;
    Poll::Ready(result.map_err(|error| {
        if error.is_panic() {
            let payload = error.into_panic();
            if let Err(secondary) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                // The secondary payload may have the same panicking destructor.
                std::mem::forget(secondary);
            }
            TaskJoinError::Panicked
        } else {
            TaskJoinError::Cancelled
        }
    }))
}

/// A task that is cancelled on drop unless explicitly detached.
#[must_use = "dropping a task handle cancels the task; await or detach it"]
pub struct TokioTaskHandle<T> {
    inner: Option<JoinHandle<T>>,
}

impl<T> fmt::Debug for TokioTaskHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokioTaskHandle")
            .field("id", &self.inner.as_ref().map(JoinHandle::id))
            .finish()
    }
}

impl<T: Send + 'static> TaskHandle<T> for TokioTaskHandle<T> {
    fn abort(&mut self) {
        if let Some(handle) = &self.inner {
            handle.abort();
        }
    }

    fn detach(mut self) {
        drop(self.inner.take());
    }
}

impl<T> Future for TokioTaskHandle<T> {
    type Output = Result<T, TaskJoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        poll_join(&mut self.inner, cx)
    }
}

impl<T> Drop for TokioTaskHandle<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.inner.take() {
            handle.abort();
        }
    }
}

/// The result of blocking work. Dropping this future requests cancellation
/// of queued work without waiting for the closure to finish.
///
/// As with [`TokioTaskHandle`], if the closure has already returned a result
/// that the caller has not collected, dropping the future drops `T` synchronously
/// on the dropping thread. Its destructor should not block the async executor.
#[must_use = "futures do nothing unless you `.await` or poll them"]
pub struct TokioBlocking<T> {
    inner: Option<JoinHandle<T>>,
}

impl<T> fmt::Debug for TokioBlocking<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokioBlocking")
            .field("id", &self.inner.as_ref().map(JoinHandle::id))
            .finish()
    }
}

impl<T> Future for TokioBlocking<T> {
    type Output = Result<T, TaskJoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        poll_join(&mut self.inner, cx)
    }
}

impl<T> Drop for TokioBlocking<T> {
    fn drop(&mut self) {
        if let Some(handle) = self.inner.take() {
            handle.abort();
        }
    }
}

#[cfg(test)]
mod tests;
