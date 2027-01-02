#![no_std]
#![feature(impl_trait_in_assoc_type)]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![doc = include_str!("../README.md")]

#[cfg(test)]
extern crate alloc;
#[cfg(test)]
extern crate std;

use core::{
    hash::{Hash, Hasher},
    ops::{Add, Sub},
    time::Duration,
};

use embassy_time::{Instant, TICK_HZ, Timer};
use nitori_clock::MonotonicClock;

const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// The monotonic clock of the application's Embassy time driver.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmbassyClock;

/// An Embassy instant with arithmetic in [`core::time::Duration`].
///
/// Addition rounds up to a whole tick and saturates at the last instant.
/// Use [`MonotonicClock::checked_add`] to detect overflow. Subtraction
/// rounds down to whole nanoseconds and saturates at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EmbassyInstant(Instant);

impl From<Instant> for EmbassyInstant {
    fn from(at: Instant) -> Self {
        Self(at)
    }
}

impl From<EmbassyInstant> for Instant {
    fn from(at: EmbassyInstant) -> Self {
        at.0
    }
}

impl Hash for EmbassyInstant {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.as_ticks().hash(state);
    }
}

// Split off whole seconds before scaling. Only the fractional part needs
// a wider intermediate, even for durations spanning the entire tick range.
fn ticks_ceil(by: Duration, hz: u64) -> Option<u64> {
    let seconds = by.as_secs().checked_mul(hz)?;
    let fraction =
        (u128::from(by.subsec_nanos()) * u128::from(hz)).div_ceil(u128::from(NANOS_PER_SECOND));
    // The rounded fraction is at most one second (hz ticks).
    seconds.checked_add(fraction as u64)
}

fn elapsed(ticks: u64, hz: u64) -> Duration {
    let nanos = u128::from(ticks % hz) * u128::from(NANOS_PER_SECOND) / u128::from(hz);
    // The remainder is strictly less than a second.
    Duration::new(ticks / hz, nanos as u32)
}

impl Add<Duration> for EmbassyInstant {
    type Output = Self;

    fn add(self, by: Duration) -> Self {
        EmbassyClock
            .checked_add(self, by)
            .unwrap_or(Self(Instant::MAX))
    }
}

impl Sub for EmbassyInstant {
    type Output = Duration;

    fn sub(self, earlier: Self) -> Duration {
        elapsed(
            self.0.as_ticks().saturating_sub(earlier.0.as_ticks()),
            TICK_HZ,
        )
    }
}

impl MonotonicClock for EmbassyClock {
    type Instant = EmbassyInstant;
    type Sleep = impl Future<Output = ()>;

    fn now(&self) -> EmbassyInstant {
        EmbassyInstant(Instant::now())
    }

    fn checked_add(&self, at: EmbassyInstant, by: Duration) -> Option<EmbassyInstant> {
        let ticks = ticks_ceil(by, TICK_HZ)?;
        at.0.checked_add(embassy_time::Duration::from_ticks(ticks))
            .map(EmbassyInstant)
    }

    fn sleep_until(&self, at: EmbassyInstant) -> Self::Sleep {
        async move {
            // Embassy timers always yield once, even for an elapsed deadline.
            if at.0 > Instant::now() {
                Timer::at(at.0).await;
            }
        }
    }

    /// One tick, rounded up to whole nanoseconds.
    fn timer_granularity(&self) -> Duration {
        Duration::from_nanos(NANOS_PER_SECOND.div_ceil(TICK_HZ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{sync::Arc, task::Wake};
    use core::{
        pin::pin,
        task::{Context, Poll, Waker},
    };
    use std::sync::mpsc;

    #[test]
    fn fractional_ticks_never_shorten_a_deadline() {
        let hz = 32_768;
        assert_eq!(ticks_ceil(Duration::ZERO, hz), Some(0));
        assert_eq!(ticks_ceil(Duration::from_nanos(1), hz), Some(1));
        assert_eq!(ticks_ceil(Duration::from_nanos(30_518), hz), Some(2));
        assert_eq!(ticks_ceil(Duration::from_millis(1500), hz), Some(49_152));
        assert_eq!(elapsed(1, hz), Duration::from_nanos(30_517));
        assert_eq!(ticks_ceil(elapsed(u64::MAX, hz), hz), Some(u64::MAX));
        assert_eq!(ticks_ceil(Duration::MAX, 1), None);
    }

    #[test]
    fn arithmetic_preserves_the_last_tick_and_never_wraps() {
        let last = EmbassyInstant::from(Instant::MAX);
        let before = EmbassyInstant::from(Instant::from_ticks(u64::MAX - 1));
        let tick = EmbassyClock.timer_granularity();
        assert_eq!(tick, Duration::from_micros(1));
        assert_eq!(
            EmbassyClock.checked_add(before, Duration::from_nanos(1)),
            Some(last)
        );
        assert_eq!(before + tick, last);
        assert_eq!(last - before, tick);
        assert_eq!(before - last, Duration::ZERO);
        assert_eq!(EmbassyClock.checked_add(last, Duration::ZERO), Some(last));
        assert_eq!(EmbassyClock.checked_add(last, tick), None);
        assert_eq!(EmbassyClock.checked_add(before, Duration::MAX), None);
        assert_eq!(before + Duration::MAX, last);
        assert_eq!(Instant::from(last), Instant::MAX);
    }

    #[test]
    fn a_sleep_until_the_past_ends_at_once() {
        let sleep = pin!(EmbassyClock.sleep_until(EmbassyClock.now()));
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(sleep.poll(&mut cx), Poll::Ready(()));
    }

    struct Notify(mpsc::Sender<()>);

    impl Wake for Notify {
        fn wake(self: Arc<Self>) {
            let _ = self.0.send(());
        }
    }

    #[test]
    fn a_sleep_ends_no_earlier_than_its_instant() {
        let (tx, rx) = mpsc::channel();
        let waker = Waker::from(Arc::new(Notify(tx)));
        let mut cx = Context::from_waker(&waker);
        let start = EmbassyClock.now();
        let at = start + Duration::from_millis(5);
        let mut sleep = pin!(EmbassyClock.sleep_until(at));
        while sleep.as_mut().poll(&mut cx).is_pending() {
            let elapsed = EmbassyClock.now() - start;
            let remaining = Duration::from_secs(5).saturating_sub(elapsed);
            assert!(
                !remaining.is_zero() && rx.recv_timeout(remaining).is_ok(),
                "sleep still pending at {:?}, deadline {at:?}",
                EmbassyClock.now()
            );
        }
        assert!(EmbassyClock.now() >= at);
    }
}
