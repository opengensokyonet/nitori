//! A composition can yield by elapsed time or the next item's priority.
#![allow(
    dead_code,
    reason = "the generated plans expose more fields than the budget tests use"
)]

use alloc::rc::Rc;
use core::{cell::Cell, future, time::Duration};

use nitori_clock::MonotonicClock;
use nitori_hetero::{List, list};

use super::{core, outer, poll};
use crate::{
    __migration_composition,
    __private::calls::{Count, Total},
    call::NoNeeds,
    component::Part,
    driver::{Driver, PollBudget, PollWork},
    id::Numbered,
    structure::{KeyAddress, NodeKind, Share},
};

#[derive(Clone, Default)]
struct TickingClock(Rc<Cell<Duration>>);

impl MonotonicClock for TickingClock {
    type Instant = Duration;
    type Sleep = future::Pending<()>;

    fn now(&self) -> Duration {
        let now = self.0.get();
        self.0.set(now + Duration::from_millis(1));
        now
    }

    fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> {
        at.checked_add(by)
    }

    fn sleep_until(&self, _: Duration) -> Self::Sleep {
        future::pending()
    }

    fn timer_granularity(&self) -> Duration {
        Duration::from_millis(1)
    }
}

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Counters;
impl<L> Part<L> for Counters {
    type Args = ();
    type Shares = List![Share<Root, List![Total, Count]>];
}

macro_rules! fields {
    ([$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [total: Total, count: Count] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [TotalState] [TotalLoan] owner [Counters] state [Total]
                on [Root] from [RootView<'a>] output [list] {
                    lend TotalFields { mut total: Total }
                }
            component [CountState] [CountLoan] owner [Counters] state [Count]
                on [Root] from [RootView<'a>] output [list] {
                    lend CountFields { mut count: Count }
                }
        ] }
    };
}

macro_rules! test_composition {
    ($budget:ty) => {
        struct Q;

        __migration_composition! {
            impl for Q: Root, List![Counters], TickingClock, u8;
            root_view RootView, RootWakers from RootStorage { [fields]() }
            operations Operations { [fields]() }
            component_rows Rows {
                RootStorage for [Root] { [fields]() }
            }
            kind_tables Pack, Tables {
                root: Root [(), ()] handler [NoNeeds] components [TotalState, CountState],
            }
            budget [$budget]
        }

        fn with_wakes(first: u8, second: u8) -> Driver<Q> {
            let mut d = Driver::<Q>::new(TickingClock::default(), (), list![()], 0);
            d.operate(&KeyAddress::here(), |view| {
                view.wakes.wake(&view.wakers.total, first);
                view.wakes.wake(&view.wakers.count, second);
            })
            .unwrap();
            d
        }
    };
}

mod time {
    use super::*;

    #[derive(Default)]
    struct TimeLimit(Duration);
    impl PollBudget<Q> for TimeLimit {
        fn begin(&mut self, now: Duration) {
            self.0 = now;
        }

        fn go_on(&mut self, _: u8, now: Duration, spent: &PollWork) -> bool {
            now - self.0 < Duration::from_millis(1) && spent.items < 8
        }
    }

    test_composition!(TimeLimit);

    #[test]
    fn time_runs_out_and_the_next_poll_starts_a_new_budget() {
        let mut d = with_wakes(1, 1);
        let (count, w) = outer();
        assert!(poll(&mut d, &w).is_pending());
        assert_eq!(core(&mut d).poll_work.items, 1);
        assert!(!core(&mut d).ready.is_empty());
        assert_eq!(count.0.load(core::sync::atomic::Ordering::SeqCst), 1);

        assert!(poll(&mut d, &w).is_pending());
        assert_eq!(core(&mut d).poll_work.items, 1);
        assert!(core(&mut d).ready.is_empty());
    }
}

mod priority {
    use super::*;

    #[derive(Default)]
    struct HighContinues;
    impl PollBudget<Q> for HighContinues {
        fn begin(&mut self, _: Duration) {}

        fn go_on(&mut self, next: u8, _: Duration, spent: &PollWork) -> bool {
            spent.items == 0 || next >= 2
        }
    }

    test_composition!(HighContinues);

    #[test]
    fn high_priority_work_can_continue_after_the_first_item() {
        let (_, w) = outer();
        let mut low_second = with_wakes(1, 2);
        assert!(poll(&mut low_second, &w).is_pending());
        assert_eq!(core(&mut low_second).poll_work.items, 1);
        assert_eq!(core(&mut low_second).ready.next_priority(), Some(1));

        let mut high_second = with_wakes(2, 2);
        assert!(poll(&mut high_second, &w).is_pending());
        assert_eq!(core(&mut high_second).poll_work.items, 2);
        assert!(core(&mut high_second).ready.is_empty());
    }
}
