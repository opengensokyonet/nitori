#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]

//! Spawn async tasks with [`Spawn`] or offload synchronous work with
//! [`SpawnBlocking`]. [`Runtime`] pairs task spawning with a monotonic clock.
//! Each trait works with `core` alone. The default `std` feature adds
//! `TaskTracker` for waiting until a group of tasks has exited.
//!
//! ```
//! use nitori_runtime::{SpawnBlocking, TaskJoinError};
//!
//! async fn sum(pool: &impl SpawnBlocking, values: Vec<u64>) -> Result<u64, TaskJoinError> {
//!     pool.spawn_blocking(move || values.into_iter().sum()).await
//! }
//! ```

#[cfg(feature = "std")]
extern crate alloc;
#[cfg(all(feature = "std", not(test)))]
extern crate std;

use snafu::Snafu;

#[cfg(feature = "std")]
mod tracker;
#[cfg(feature = "std")]
pub use tracker::{TaskTracker, TaskTrackerClosedError, TaskTrackerToken, WaitIdle};

/// Why an async task or blocking closure ended without a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub enum TaskJoinError {
    /// The task was cancelled or its runtime shut down.
    #[snafu(display("task was cancelled or runtime shut down"))]
    Cancelled,
    /// The task or closure panicked.
    #[snafu(display("task panicked"))]
    Panicked,
}

const _: () = {
    fn assert_error<T: core::error::Error + Copy + Eq + Send + Sync + 'static>() {}
    let _ = assert_error::<TaskJoinError>;
};

/// Exclusive control of an async task. Await it to observe its result.
///
/// Dropping the handle requests cancellation without waiting for cleanup.
/// If the task has already produced an unclaimed result, dropping the
/// handle can drop `T` synchronously. Its destructor should not block the executor.
/// To wait for cleanup, call [`abort`](Self::abort) and then await the handle.
/// Use [`detach`](Self::detach) to let the task run independently.
#[must_use = "dropping a task handle cancels the task; await or detach it"]
pub trait TaskHandle<T>: Future<Output = Result<T, TaskJoinError>> + Send + 'static {
    /// Request cancellation without blocking. The task may finish first.
    fn abort(&mut self);

    /// Give up the result and leave the task running until it exits or the runtime stops.
    fn detach(self);
}

/// Spawn tasks that can move between threads.
pub trait Spawn: Clone + Send + Sync + 'static {
    /// The handle for a task producing `T`.
    type TaskHandle<T: Send + 'static>: TaskHandle<T>;

    /// Schedule the future and return its handle.
    fn spawn<F>(&self, future: F) -> Self::TaskHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static;
}

/// Run synchronous work on a blocking thread pool.
///
/// Cancelling the wait by dropping [`Self::Blocking`] must never block
/// waiting for the closure to finish.
pub trait SpawnBlocking: Clone + Send + Sync + 'static {
    /// Dropping this future stops waiting and should cancel queued work
    /// when possible. A running closure must arrange its own timeout or shutdown.
    ///
    /// As with [`TaskHandle`], if the closure has already returned a result
    /// that the caller has not collected, dropping the future drops `T`
    /// synchronously. Callers should keep `T`'s destructor nonblocking.
    type Blocking<T: Send + 'static>: Future<Output = Result<T, TaskJoinError>> + Send + 'static;

    /// Submit `work` and return a future for its result.
    fn spawn_blocking<F, T>(&self, work: F) -> Self::Blocking<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static;
}

/// Task spawning and a clock in the same time domain.
/// Add a [`SpawnBlocking`] bound when blocking work is also required.
pub trait Runtime: Spawn {
    /// Tasks can carry both instants and pending timers across threads.
    type Clock: nitori_clock::MonotonicClock<Sleep: Send + 'static, Instant: Send + Sync + 'static>
        + Clone
        + Send
        + Sync
        + 'static;

    /// A handle to this runtime's monotonic clock.
    fn clock(&self) -> Self::Clock;
}

#[cfg(test)]
#[test]
fn join_errors_distinguish_cancellation_from_panic() {
    assert_eq!(
        TaskJoinError::Cancelled.to_string(),
        "task was cancelled or runtime shut down"
    );
    assert_eq!(TaskJoinError::Panicked.to_string(), "task panicked");
}
