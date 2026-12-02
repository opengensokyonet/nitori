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

/// The timer call's named borrowing plan for migration.
/// Remove at the end of phase 3.
#[doc(hidden)]
#[macro_export]
macro_rules! __migration_timer_operations {
    (operations [$($callback:tt)+] ($($state:tt)*) ($composition:ty)) => {
        $($callback)+! {
            $($state)* => [
                call [$crate::FireTimers<
                    $crate::__driver::call::ClockOf<$composition>,
                    $crate::__driver::call::PriorityOf<$composition>,
                >] [TimerPollLoan]
                    needs [<
                        $crate::FireTimers<
                            $crate::__driver::call::ClockOf<$composition>,
                            $crate::__driver::call::PriorityOf<$composition>,
                        > as $crate::__driver::call::CallKind<
                            $composition,
                            $crate::__driver::call::RootOf<$composition>,
                        >
                    >::Needs]
                    on [$crate::__driver::call::RootOf<$composition>]
                    from_root output [list] {
                        poll TimerPollView {
                            mut timers: $crate::TimerTable<
                                $crate::__driver::call::ClockOf<$composition>,
                                $crate::__driver::call::PriorityOf<$composition>
                            >,
                            ref clock: $crate::__driver::need::LentClock<
                                $crate::__driver::call::ClockOf<$composition>
                            >,
                            copy wakes: $crate::__driver::need::WakeBox<
                                'a, $crate::__driver::call::PriorityOf<$composition>
                            >,
                        }
                    }
            ]
        }
    };
}

/// The timer part's root component name and type for migration.
/// Remove at the end of phase 3.
#[doc(hidden)]
#[macro_export]
macro_rules! __migration_timer_root_view {
    ([$($callback:tt)+] ($($state:tt)*) ($composition:ty)) => {
        $($callback)+! {
            $($state)* => [
                timers: $crate::TimerTable<
                    $crate::__driver::call::ClockOf<$composition>,
                    $crate::__driver::call::PriorityOf<$composition>
                >,
            ]
        }
    };
}
