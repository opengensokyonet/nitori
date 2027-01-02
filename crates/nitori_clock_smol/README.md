# nitori_clock_smol

`SmolClock` implements `nitori_clock::MonotonicClock` for smol using
`std::time::Instant` and the async-io reactor. It is experimental.

`sleep_until` returns a one-shot `SmolSleep`. It passes the absolute
deadline to `async_io::Timer::at` and discards the instant the timer
returns. An elapsed deadline is ready on the first poll. Use
`checked_add` for unbounded durations to detect instant overflow.

Timer resolution varies by platform. The clock estimates 16 milliseconds
on Windows and one millisecond elsewhere. Scheduling can add latency.

## Example

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_clock_smol::SmolClock;

async_io::block_on(async {
    let clock = SmolClock;
    let start = clock.now();
    let deadline = clock.checked_add(start, Duration::from_millis(5)).unwrap();
    clock.sleep_until(deadline).await;
    assert!(clock.now() >= deadline);
    assert_eq!(clock.checked_add(start, Duration::MAX), None);
});
```
