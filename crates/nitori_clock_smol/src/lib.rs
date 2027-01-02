#![doc = include_str!("../README.md")]

use core::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use std::time::Instant;

use async_io::Timer;
use nitori_clock::MonotonicClock;

/// A monotonic clock for smol using the async-io reactor.
#[derive(Clone, Copy, Debug, Default)]
pub struct SmolClock;

/// A one-shot [`Timer`] that completes with `()` at the requested instant.
#[derive(Debug)]
#[must_use = "a sleep does nothing unless polled"]
pub struct SmolSleep(Timer);

impl Future for SmolSleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        Pin::new(&mut self.0).poll(cx).map(|_| ())
    }
}

impl MonotonicClock for SmolClock {
    type Instant = Instant;
    type Sleep = SmolSleep;

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn checked_add(&self, at: Instant, by: Duration) -> Option<Instant> {
        at.checked_add(by)
    }

    fn sleep_until(&self, at: Instant) -> Self::Sleep {
        SmolSleep(Timer::at(at))
    }

    /// Estimated timer precision. The actual resolution depends on the OS.
    fn timer_granularity(&self) -> Duration {
        Duration::from_millis(if cfg!(windows) { 16 } else { 1 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::task::Waker;

    #[test]
    fn a_sleep_ends_no_earlier_than_its_instant() {
        let at = SmolClock.now() + Duration::from_millis(5);
        let mut sleep = SmolClock.sleep_until(at);
        let mut timeout = Timer::after(Duration::from_secs(5));
        async_io::block_on(core::future::poll_fn(|cx| {
            assert!(
                Pin::new(&mut timeout).poll(cx).is_pending(),
                "sleep timed out at {:?}",
                SmolClock.now()
            );
            Pin::new(&mut sleep).poll(cx)
        }));
        assert!(SmolClock.now() >= at);
    }

    #[test]
    fn a_sleep_until_the_past_ends_at_once() {
        let mut sleep = SmolClock.sleep_until(SmolClock.now());
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(Pin::new(&mut sleep).poll(&mut cx), Poll::Ready(()));
    }

    #[test]
    fn checked_add_agrees_with_plus_and_rejects_overflow() {
        let start = SmolClock.now();
        let by = Duration::from_secs(3);
        assert_eq!(SmolClock.checked_add(start, by), Some(start + by));
        assert_eq!(SmolClock.checked_add(start, Duration::MAX), None);
    }
}
