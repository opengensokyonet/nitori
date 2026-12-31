use crate::{
    SharedState, transact,
    wakes::{HeldWakes, Wakes},
};
use alloc::{sync::Arc, task::Wake, vec::Vec};
use core::task::Waker;
use std::sync::Mutex;

#[derive(Default)]
struct Events(Mutex<Vec<u8>>);

struct Action {
    log: Arc<Events>,
    id: u8,
    fail: bool,
}

impl Action {
    fn record(&mut self) {
        self.log.0.lock().unwrap().push(self.id);
        if core::mem::take(&mut self.fail) {
            std::panic::panic_any(self.id);
        }
    }
}

impl Wake for Action {
    fn wake(mut self: Arc<Self>) {
        Arc::get_mut(&mut self).unwrap().record();
    }
}

impl Drop for Action {
    fn drop(&mut self) {
        self.record();
    }
}

fn task(log: &Arc<Events>, id: u8, fail: bool) -> Waker {
    Waker::from(Arc::new(Action {
        log: log.clone(),
        id,
        fail,
    }))
}

#[test]
fn nested_batches_hold_both_wake_and_release_until_outer_drop() {
    let log = Arc::new(Events::default());
    let outer = core::cell::RefCell::new(());
    let mut held = HeldWakes::new();
    outer.with(|_| {
        let mut inner = Wakes::new();
        inner.wake(task(&log, 1, false));
        inner.discard(task(&log, 2, false));
        let mut token = inner.hold();
        held.wakes().collect(token.wakes());
        held.wakes().wake(task(&log, 3, false));
        assert!(log.0.lock().unwrap().is_empty());
    });
    assert!(log.0.lock().unwrap().is_empty());
    drop(held);
    // A wake consumes its waker and also drops the last task reference.
    assert_eq!(*log.0.lock().unwrap(), [1, 1, 2, 3, 3]);
}

#[test]
fn deferred_callbacks_see_the_released_state_before_wakes() {
    let state = core::cell::RefCell::new(0);
    let log = Arc::new(Events::default());
    let old = task(&log, 2, false);
    let wake = task(&log, 3, false);
    let value = transact(&state, |n, later, wakes| {
        *n = 1;
        wakes.wake(wake);
        later.defer(|| log.0.lock().unwrap().push(state.with(|n| *n)));
        later.discard(old);
        *n
    });
    assert_eq!(value, 1);
    assert_eq!(*log.0.lock().unwrap(), [1, 2, 3, 3]);
}

#[cfg(feature = "std")]
mod isolation {
    use super::*;
    use crate::{Wait, WaitQueue, unwinding::Steps};
    use alloc::boxed::Box;
    use core::{
        future::Future,
        panic::AssertUnwindSafe,
        pin::pin,
        task::{Context, Poll},
    };
    use std::panic::{catch_unwind, panic_any};

    #[test]
    fn transaction_failure_precedes_cleanup_and_does_not_poison() {
        let state = Mutex::new(0);
        let log = Arc::new(Events::default());
        let bad = task(&log, 2, true);
        let good = task(&log, 3, false);
        let error = catch_unwind(AssertUnwindSafe(|| {
            transact(&state, |n, later, wakes| {
                *n = 1;
                later.defer(|| panic!("cleanup"));
                later.defer(|| log.0.lock().unwrap().push(*state.try_lock().unwrap()));
                wakes.discard(bad);
                wakes.wake(good);
                panic!("operation");
            });
        }))
        .unwrap_err();
        assert!(!state.is_poisoned());
        assert_eq!(error.downcast_ref::<&str>(), Some(&"operation"));
        assert_eq!(*log.0.lock().unwrap(), [1, 2, 3, 3]);
    }

    #[test]
    fn wake_and_release_failures_never_starve_later_actions() {
        for unwind in [false, true] {
            let log = Arc::new(Events::default());
            let error = catch_unwind(AssertUnwindSafe(|| {
                let mut held = HeldWakes::new();
                held.wakes().wake(task(&log, 1, true));
                held.wakes().discard(task(&log, 2, true));
                held.wakes().wake(task(&log, 3, false));
                if unwind {
                    panic_any(4u8);
                }
            }))
            .unwrap_err();
            assert_eq!(*error.downcast::<u8>().unwrap(), if unwind { 4 } else { 1 });
            assert_eq!(*log.0.lock().unwrap(), [1, 1, 2, 3, 3]);
        }
    }

    #[test]
    fn payload_and_output_destructors_cannot_replace_the_first_failure() {
        struct Payload;
        impl Drop for Payload {
            fn drop(&mut self) {
                panic_any(Payload);
            }
        }
        let log = Arc::new(Events::default());
        let error = catch_unwind(AssertUnwindSafe(|| {
            let mut steps = Steps::new();
            steps.run(|| panic!("first"));
            steps.run(|| panic_any(Payload));
            steps.run(|| log.0.lock().unwrap().push(1));
            drop(steps.finish_with(Ok(task(&log, 2, true))));
        }))
        .unwrap_err();
        assert_eq!(error.downcast_ref::<&str>(), Some(&"first"));
        assert_eq!(*log.0.lock().unwrap(), [1, 2]);
    }

    struct Probe {
        queue: Arc<Mutex<WaitQueue>>,
        log: Arc<Events>,
        id: u8,
    }

    impl Wake for Probe {
        fn wake(self: Arc<Self>) {
            assert!(self.queue.try_lock().is_ok());
            self.log.0.lock().unwrap().push(10 + self.id);
            if self.id == 3 {
                panic!("wake");
            }
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            assert!(self.queue.try_lock().is_ok());
            self.log.0.lock().unwrap().push(self.id);
            if self.id == 1 {
                panic!("obsolete");
            }
        }
    }

    #[test]
    fn queue_drop_in_predicate_releases_the_old_task_before_poll_returns() {
        let queue = Arc::new(Mutex::new(WaitQueue::new()));
        let log = Arc::new(Events::default());
        let mut wait = pin!(Wait::new(&queue, |q| q));
        let probe = Arc::new(Probe {
            queue: queue.clone(),
            log: log.clone(),
            id: 2,
        });
        let task = Arc::downgrade(&probe);
        let waker = Waker::from(probe);
        assert!(
            wait.as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(waker);
        assert_eq!(task.strong_count(), 1);

        let result = wait
            .as_mut()
            .poll_if(&mut Context::from_waker(Waker::noop()), |q| {
                *q = WaitQueue::new();
                assert_eq!(task.strong_count(), 1);
                true
            });
        assert_eq!(result, Poll::Ready(false));
        assert_eq!(task.strong_count(), 0);
        assert_eq!(*log.0.lock().unwrap(), [2]);
    }

    #[test]
    fn panicking_task_release_preserves_unwind_when_queue_disappears() {
        for close_before_drop in [true, false] {
            let queue = Arc::new(Mutex::new(WaitQueue::new()));
            let log = Arc::new(Events::default());
            let error = catch_unwind(AssertUnwindSafe(|| {
                let mut wait = pin!(Wait::new(&queue, |q| {
                    // On the cancellation projection, replace the list after
                    // cancel observed LINKED but before it checks membership.
                    if !q.is_empty() {
                        *q = WaitQueue::new();
                    }
                    q
                }));
                let waker = Waker::from(Arc::new(Probe {
                    queue: queue.clone(),
                    log: log.clone(),
                    id: 1,
                }));
                assert!(
                    wait.as_mut()
                        .poll(&mut Context::from_waker(&waker))
                        .is_pending()
                );
                drop(waker);
                if close_before_drop {
                    queue.with(|q| *q = WaitQueue::new());
                }
                assert!(log.0.lock().unwrap().is_empty());
                panic!("outer");
            }))
            .unwrap_err();
            assert_eq!(error.downcast_ref::<&str>(), Some(&"outer"));
            assert_eq!(*log.0.lock().unwrap(), [1]);
        }
    }

    #[test]
    fn replacement_cancellation_and_broadcast_release_outside_the_lock() {
        let queue = Arc::new(Mutex::new(WaitQueue::new()));
        let log = Arc::new(Events::default());
        let register = |mut wait: core::pin::Pin<&mut Wait<&Arc<Mutex<WaitQueue>>>>, id| {
            let waker = Waker::from(Arc::new(Probe {
                queue: queue.clone(),
                log: log.clone(),
                id,
            }));
            assert!(
                wait.as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
        };
        let new = || Box::pin(Wait::new(&queue, |q| q));
        let mut wait = new();
        register(wait.as_mut(), 1);
        let err = catch_unwind(AssertUnwindSafe(|| register(wait.as_mut(), 2))).unwrap_err();
        assert_eq!(err.downcast_ref::<&str>(), Some(&"obsolete"));
        drop(wait);
        let mut first = new();
        let mut second = new();
        register(first.as_mut(), 3);
        register(second.as_mut(), 4);
        let err = catch_unwind(AssertUnwindSafe(|| {
            transact(&queue, |q, _, wakes| q.wake_all(wakes));
        }))
        .unwrap_err();
        assert_eq!(err.downcast_ref::<&str>(), Some(&"wake"));
        assert_eq!(*log.0.lock().unwrap(), [1, 2, 13, 3, 14, 4]);
        assert!(!queue.is_poisoned());
        assert!(queue.with(|q| q.is_empty()));
    }
}
