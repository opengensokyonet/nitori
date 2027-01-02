# nitori_clock_compio

`CompioClock` implements `nitori_clock::MonotonicClock` using
`std::time::Instant` and Compio's thread-local timer. It is experimental
and requires nightly Rust for the associated sleep future.

Create and await the sleep on a Compio runtime thread. On Linux the
application selects a Compio driver such as `polling` or `io-uring`.
The clock passes absolute deadlines to `compio_runtime::time::sleep_until`.
Use `checked_add` for unbounded durations to detect instant overflow.

Timer resolution varies by driver and platform. The clock estimates
16 milliseconds on Windows and one millisecond elsewhere. Scheduling
can add latency.

## Example

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_clock_compio::CompioClock;

compio_runtime::Runtime::new().unwrap().block_on(async {
    let clock = CompioClock;
    let start = clock.now();
    let deadline = clock.checked_add(start, Duration::from_millis(5)).unwrap();
    clock.sleep_until(deadline).await;
    assert!(clock.now() >= deadline);
    assert_eq!(clock.checked_add(start, Duration::MAX), None);
});
```
