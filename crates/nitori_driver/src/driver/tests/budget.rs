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
    __private::calls::*,
    component::Part,
    composition,
    driver::{Driver, PollBudget, PollWork, ViewField},
    id::Numbered,
    part,
    structure::{KeyAddress, NodeKind},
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
part! {
    impl<L> Part<L> for Counters {
        type Args = ();
        components [Root: [Total, Count]];
    }
}

macro_rules! test_composition {
    ($budget:ident) => {
        struct Q;

        composition! {
            impl for Q: Root, TickingClock, u8;
            parts [Counters];
            views { RootView for Root; }
            budget [$budget]
        }

        fn with_wakes(first: u8, second: u8) -> Driver<Q> {
            let mut d = Driver::<Q>::new(TickingClock::default(), (), list![()], 0);
            d.operate(&KeyAddress::here(), |view| {
                view.wakes.wake(&ViewField::<Total>::waker(&view), first);
                view.wakes.wake(&ViewField::<Count>::waker(&view), second);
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
    fn deferred_budget_yield_notifies_after_release() {
        let mut d = with_wakes(1, 1);
        let (count, w) = outer();
        let mut slot = crate::driver::OuterWake::new();
        assert!(d.with_deferred_wake(&mut slot).poll(w.clone()).is_pending());
        assert_eq!(core(&mut d).poll_work.items, 1);
        assert_eq!(count.0.load(core::sync::atomic::Ordering::SeqCst), 0);
        drop(slot);
        assert_eq!(count.0.load(core::sync::atomic::Ordering::SeqCst), 1);
        assert!(poll(&mut d, &w).is_pending());
        assert!(core(&mut d).ready.is_empty());
    }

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
