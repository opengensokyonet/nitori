#![feature(impl_trait_in_assoc_type)]
#![doc = include_str!("../README.md")]

use core::time::Duration;
use std::time::Instant;

use nitori_clock::MonotonicClock;

/// A monotonic clock for the current Compio runtime.
///
/// Create and poll sleeps on the runtime thread. The timer is local to
/// that thread and can panic outside a runtime.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompioClock;

impl MonotonicClock for CompioClock {
    type Instant = Instant;
    type Sleep = impl Future<Output = ()>;

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn checked_add(&self, at: Instant, by: Duration) -> Option<Instant> {
        at.checked_add(by)
    }

    fn sleep_until(&self, at: Instant) -> Self::Sleep {
        compio_runtime::time::sleep_until(at)
    }

    /// Estimated timer precision. The actual resolution depends on the OS.
    fn timer_granularity(&self) -> Duration {
        Duration::from_millis(if cfg!(windows) { 16 } else { 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use compio_runtime::Runtime;
    use core::{
        pin::pin,
        task::{Context, Poll, Waker},
    };

    #[test]
    fn a_sleep_ends_no_earlier_than_its_instant() {
        Runtime::new().unwrap().block_on(async {
            let at = CompioClock.now() + Duration::from_millis(5);
            compio_runtime::time::timeout(Duration::from_secs(5), CompioClock.sleep_until(at))
                .await
                .expect("the sleep should finish before the timeout");
            assert!(CompioClock.now() >= at);
        });
    }

    #[test]
    fn a_sleep_until_the_past_ends_at_once() {
        Runtime::new().unwrap().block_on(async {
            let sleep = pin!(CompioClock.sleep_until(CompioClock.now()));
            let mut cx = Context::from_waker(Waker::noop());
            assert_eq!(sleep.poll(&mut cx), Poll::Ready(()));
        });
    }

    #[test]
    fn checked_add_agrees_with_plus_and_rejects_overflow() {
        let start = CompioClock.now();
        let by = Duration::from_secs(3);
        assert_eq!(CompioClock.checked_add(start, by), Some(start + by));
        assert_eq!(CompioClock.checked_add(start, Duration::MAX), None);
    }
}
