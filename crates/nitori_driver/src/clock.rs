//! A composition may omit time entirely.

use crate::need::LentClock;
use nitori_clock::MonotonicClock;

mod sealed {
    pub trait Sealed {}
    impl<C: nitori_clock::MonotonicClock + 'static> Sealed for C {}
    impl Sealed for super::NoClock {}
}

/// A real [monotonic clock](MonotonicClock) or [`NoClock`]. Sealed.
///
/// A poll budget receives the clock's instant for a timed composition and
/// unit for a clockless one. Only real clocks can satisfy a clock need.
pub trait ClockSlot: sealed::Sealed + Clone + 'static {
    /// Input to the poll budget at each scheduling decision.
    type Reading: Copy;
    /// The context field shared by views of the same lending.
    type Loan;
    #[doc(hidden)]
    fn read(&self) -> Self::Reading;
    #[doc(hidden)]
    fn loan(self, reading: Self::Reading) -> Self::Loan;
    #[doc(hidden)]
    fn refresh(loan: &mut Self::Loan, reading: Self::Reading);
}

impl<C: MonotonicClock + 'static> ClockSlot for C {
    type Reading = C::Instant;
    type Loan = LentClock<C>;
    fn read(&self) -> Self::Reading {
        self.now()
    }
    fn loan(self, reading: Self::Reading) -> Self::Loan {
        LentClock::new(self, reading)
    }
    fn refresh(loan: &mut Self::Loan, reading: Self::Reading) {
        loan.set_now(reading);
    }
}

/// A zero-sized clock slot for compositions without time-dependent work.
///
/// Use `impl for Q: Root, NoClock, Priority;` and pass `NoClock` to
/// [driver construction](crate::driver::Driver::new).
///
/// ```compile_fail,E0277
/// use nitori_driver::{clock::NoClock, need::{Clock, Need}};
/// fn require<N: Need>() {}
/// require::<Clock<NoClock>>();
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoClock;

impl ClockSlot for NoClock {
    type Reading = ();
    type Loan = Self;
    fn read(&self) {}
    fn loan(self, (): ()) -> Self {
        self
    }
    fn refresh(_: &mut Self, (): ()) {}
}
