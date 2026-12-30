# nitori_runtime_tokio

Tokio implementation of the `nitori_runtime` traits (`Spawn`,
`SpawnBlocking`, and `Runtime`), `#![forbid(unsafe_code)]`.

`TokioRuntime` wraps a `tokio::runtime::Handle` so libraries written against
`nitori_runtime` can spawn async tasks, offload blocking work, and read/sleep
on the runtime's monotonic clock (`TokioHandleClock`) from any thread.

- `TokioRuntime::from_handle(handle)` binds to an existing Tokio runtime.
- `TokioRuntime::try_current()` captures the runtime entered on the current
  thread, returning `CurrentRuntimeError::MissingContext` or
  `CurrentRuntimeError::ThreadLocalDestroyed` otherwise.
- `TokioTaskHandle<T>` cancels the spawned task on drop unless awaited or
  detached via `TaskHandle::detach`.
- Keep the host Tokio runtime alive and driven while work is outstanding, and
  enable its time driver (`enable_time()`) before using `Runtime::clock()`
  timers.

## Examples

### Spawning async tasks and blocking work on a Tokio runtime

```rust
use nitori_runtime::{Spawn, SpawnBlocking};
use nitori_runtime_tokio::TokioRuntime;

let host = tokio::runtime::Builder::new_current_thread()
    .enable_time()
    .build()
    .unwrap();
let runtime = TokioRuntime::from_handle(host.handle().clone());

let task = runtime.spawn(async { 21 });
let value = host.block_on(task).unwrap();
assert_eq!(host.block_on(runtime.spawn_blocking(move || value * 2)), Ok(42));
```

### Capturing the current runtime and using its clock

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_runtime::Runtime;
use nitori_runtime_tokio::TokioRuntime;

let host = tokio::runtime::Builder::new_current_thread()
    .enable_time()
    .build()
    .unwrap();

host.block_on(async {
    let runtime = TokioRuntime::try_current().unwrap();
    let clock = runtime.clock();
    let start = clock.now();
    let deadline = clock.checked_add(start, Duration::from_millis(5)).unwrap();
    clock.sleep_until(deadline).await;
    assert!(clock.now() >= deadline);
});
```
