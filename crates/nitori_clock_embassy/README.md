# nitori_clock_embassy

`EmbassyClock` implements `nitori_clock::MonotonicClock` without the
standard library or a heap. It is experimental and requires nightly Rust
for the associated sleep future.

The application supplies an Embassy time driver and a compatible timer
queue. The driver or application selects the tick rate. An elapsed
deadline completes on the first poll. Future deadlines use
`embassy_time::Timer::at`.

`EmbassyInstant` converts to and from `embassy_time::Instant` with
`From`. Adding a `core::time::Duration` rounds up to the next whole tick.
Use `checked_add` to detect overflow. The `+` operator saturates at the
last tick. Subtraction rounds elapsed time down to whole nanoseconds
and returns zero for reversed instants. The reported timer granularity
is one tick rounded up to whole nanoseconds.

## Example

```rust
use core::time::Duration;
use nitori_clock::MonotonicClock;
use nitori_clock_embassy::{EmbassyClock, EmbassyInstant};

async fn wait() {
    let clock = EmbassyClock;
    let start = EmbassyInstant::from(embassy_time::Instant::now());
    let deadline = clock.checked_add(start, Duration::from_millis(5)).unwrap();
    clock.sleep_until(deadline).await;
    assert!(clock.now() >= deadline);
    assert_eq!(clock.checked_add(start, Duration::MAX), None);
}
```
