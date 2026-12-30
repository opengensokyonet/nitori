# nitori_clock_tokio

The `nitori_clock` monotonic clock of a tokio runtime, `TokioClock`. It is
experimental and builds on stable Rust.

It reads tokio's time as standard library instants and sleeps on tokio's
timer, so it follows the runtime it is used in, including a runtime whose
time is paused. Its timer granularity is one millisecond.

`sleep_until` returns a resettable `tokio::time::Sleep`. Use `checked_add`
to reject deadlines without one millisecond of headroom for Tokio's
rounding. A direct deadline in that final millisecond is clamped to
the latest instant accepted by `checked_add`. This is a finite timer.
When calling `Sleep::reset` directly, supply a checked deadline too.

## Example

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_clock_tokio::TokioClock;

let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_time()
    .build()
    .unwrap();

runtime.block_on(async {
    let clock = TokioClock;
    let start = clock.now();
    let deadline = clock.checked_add(start, Duration::from_millis(5)).unwrap();
    clock.sleep_until(deadline).await;
    assert!(clock.now() >= deadline);

    // Deadlines beyond Tokio's representable range return `None` instead of panicking.
    assert_eq!(clock.checked_add(start, Duration::MAX), None);
});
```
