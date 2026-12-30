# nitori_runtime

Runtime capability traits for spawning asynchronous tasks (`Spawn`), offloading
synchronous work (`SpawnBlocking`), and pairing task spawning with a monotonic
clock (`Runtime`). Built with `#![no_std]` and `#![forbid(unsafe_code)]`;
disable default features for a `core`-only build, or keep the default `std`
feature for `TaskTracker`.

For a Tokio-backed implementation, see `nitori_runtime_tokio`.

## Capabilities

- `Spawn` — spawns `Send + 'static` futures and returns a `TaskHandle<T>` that
  cancels the task on drop unless awaited or explicitly detached via `detach()`.
- `SpawnBlocking` — offloads blocking closures to a thread pool; dropping the
  returned future cancels waiting without blocking the executor.
- `Runtime` — extends `Spawn` with a `nitori_clock::MonotonicClock` in the same
  time domain (`Runtime::clock`).
- `TaskJoinError` — distinguishes `Cancelled` from `Panicked`.
- `TaskTracker` (`std` feature) — tracks tasks and external `TaskTrackerToken`s
  across completion, panic, and cancellation, and provides `close()` +
  `wait_idle()` for graceful shutdown.

## Examples

### Offloading blocking work generically

```rust
use nitori_runtime::{SpawnBlocking, TaskJoinError};

async fn sum(pool: &impl SpawnBlocking, values: Vec<u64>) -> Result<u64, TaskJoinError> {
    pool.spawn_blocking(move || values.into_iter().sum()).await
}
```

### Pairing task spawning with a runtime clock

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_runtime::{Runtime, TaskJoinError};

async fn delayed_value<R: Runtime>(runtime: &R, delay: Duration) -> Result<u32, TaskJoinError> {
    let clock = runtime.clock();
    let handle = runtime.spawn(async move {
        if let Some(deadline) = clock.checked_add(clock.now(), delay) {
            clock.sleep_until(deadline).await;
        }
        42
    });
    handle.await
}
```

### Graceful drain with `TaskTracker` (`std` feature)

```rust
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};
use nitori_runtime::TaskTracker;

let tracker = TaskTracker::new();
let token = tracker.token().unwrap();
tracker.close();
// New registrations are rejected once closed.
assert!(tracker.token().is_err());

drop(token);
let mut idle = tracker.wait_idle();
let mut cx = Context::from_waker(Waker::noop());
assert!(Pin::new(&mut idle).poll(&mut cx).is_ready());
```
