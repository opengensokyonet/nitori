/// A deterministic time source for loans that explicitly request Clock.
#[derive(Clone, Debug)]
pub struct TestClock;

impl nitori_clock::MonotonicClock for TestClock {
    type Instant = core::time::Duration;
    type Sleep = core::future::Pending<()>;
    fn now(&self) -> Self::Instant {
        Self::Instant::ZERO
    }
    fn checked_add(&self, at: Self::Instant, by: core::time::Duration) -> Option<Self::Instant> {
        at.checked_add(by)
    }
    fn sleep_until(&self, _: Self::Instant) -> Self::Sleep {
        core::future::pending()
    }
    fn timer_granularity(&self) -> core::time::Duration {
        core::time::Duration::ZERO
    }
}
