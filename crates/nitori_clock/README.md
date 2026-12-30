# nitori_clock

A monotonic clock and its timer as a trait. It is experimental and builds
without the standard library and without `alloc`; the repository pins a
nightly toolchain for its other crates.

`MonotonicClock` gives the current instant and a timer that ends at an
instant. It is not calendar time. `nitori_driver` reads it before each item
it handles and each lending from outside, and lends what it read; the timer
call of `nitori_driver_timer` sleeps on it until the earliest instant a
component set. Which clock that is is chosen by the code that composes the
driver, so each runtime provides its own implementation;
`nitori_clock_tokio` provides the one for tokio.

Adding a duration that has no bound is checked on the clock
(`MonotonicClock::checked_add`), so that a deadline past the last
representable instant is `None` rather than a panic.

## Example

Write time-sensitive logic generically over `MonotonicClock`, using
`checked_add` so unbounded durations cannot overflow, and supply a lightweight
clock in tests or `no_std` environments:

```rust
use core::{future::Ready, time::Duration};
use nitori_clock::MonotonicClock;

#[derive(Clone)]
struct FixedClock(Duration);

impl MonotonicClock for FixedClock {
    type Instant = Duration;
    type Sleep = Ready<()>;

    fn now(&self) -> Duration {
        self.0
    }

    fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> {
        at.checked_add(by)
    }

    fn sleep_until(&self, _at: Duration) -> Self::Sleep {
        core::future::ready(())
    }

    fn timer_granularity(&self) -> Duration {
        Duration::from_millis(1)
    }
}

fn deadline_after<C: MonotonicClock>(clock: &C, timeout: Duration) -> Option<C::Instant> {
    clock.checked_add(clock.now(), timeout)
}

let clock = FixedClock(Duration::from_secs(10));
assert_eq!(deadline_after(&clock, Duration::from_secs(5)), Some(Duration::from_secs(15)));
assert_eq!(deadline_after(&clock, Duration::MAX), None);
```
