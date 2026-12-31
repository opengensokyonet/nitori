//! The part that keeps the timer table at the root.

use core::marker::PhantomData;

use nitori_driver::{id::Numbered, part};

use crate::TimerCallPriority;

/// The part that keeps the timer table, and the call that wakes what is
/// due, at the root of the composition `Q`, with its clock and its
/// priority. It is written in `Q`'s own list of parts, and has no
/// arguments; on every other kind it keeps nothing. The composition's
/// priority type gives the priority the call is woken at
/// ([`TimerCallPriority`]).
///
/// It has a number ([`Numbered`]), as every part of a composition has,
/// the same whatever `Q` is. A composition has one timer part, its own, and
/// `Part<Q>` is written only among the parts of `Q`, so the parts of two
/// compositions having one number does not matter; `Q` need not have a
/// number.
///
/// Requires a monotonic clock. Clockless compositions cannot store a timer table.
///
/// ```compile_fail,E0277
/// use nitori_driver::clock::NoClock;
/// use nitori_driver_timer::TimerTable;
/// fn table(_: &TimerTable<NoClock, u8>) {}
/// ```
///
/// ```compile_fail,E0277
/// use nitori_driver::{call::Composition, clock::NoClock, component::Part};
/// use nitori_driver_timer::TimerCallPriority;
/// fn require<L, T: Part<L>>() {}
/// fn clockless<Q: Composition<Clock = NoClock, Priority: TimerCallPriority>>() {
///     require::<Q::Parts, nitori_driver_timer::Part<Q>>();
/// }
/// ```
pub struct Part<Q>(PhantomData<fn() -> Q>);

mod number {
    use nitori_driver::id::Numbered;
    /// What the number of [`Part`](super::Part) is: one for every
    /// composition. Public only so that the number can be taken from it;
    /// not reachable from outside.
    #[derive(Numbered)]
    pub struct TimerPart;
}
impl<Q> Numbered for Part<Q> {
    type Number = <number::TimerPart as Numbered>::Number;
}

part! {
    pub impl<L, Q> nitori_driver::component::Part<L> for Part<Q>
    where
        Q: nitori_driver::call::Composition,
        nitori_driver::call::ClockOf<Q>: nitori_clock::MonotonicClock,
        nitori_driver::call::PriorityOf<Q>: TimerCallPriority,
    {
        type Args = ();
        components [nitori_driver::call::RootOf<Q>: [
            nitori_driver_timer::TimerTable<
                nitori_driver::call::ClockOf<Q>,
                nitori_driver::call::PriorityOf<Q>
            >
        ]];
        calls [nitori_driver::call::RootOf<Q>: [
            nitori_driver_timer::FireTimers<
                nitori_driver::call::ClockOf<Q>,
                nitori_driver::call::PriorityOf<Q>
            >
        ]];
    }
}
