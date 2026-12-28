use super::*;
use crate::TaskJoinError;
use alloc::task::Wake;
use core::{
    future::pending,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    time::Duration,
};
use std::sync::mpsc;

#[test]
fn public_bounds() {
    fn shared<T: Send + Sync + fmt::Debug + 'static>() {}
    fn wait<T: Future<Output = ()>>() {}
    shared::<TaskTrackerToken>();
    shared::<WaitIdle>();
    wait::<WaitIdle>();
}

fn poll_once<F: Future + Unpin>(future: &mut F, waker: &Waker) -> Poll<F::Output> {
    Pin::new(future).poll(&mut Context::from_waker(waker))
}

fn run_ready<F: Future + Unpin>(mut future: F) -> F::Output {
    let Poll::Ready(output) = poll_once(&mut future, Waker::noop()) else {
        panic!("expected immediate completion")
    };
    output
}

#[derive(Default)]
struct Counter(AtomicUsize);

impl Wake for Counter {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, SeqCst);
    }
}

#[test]
fn cancelling_one_of_two_waits_for_the_same_task_releases_only_its_waker() {
    let tracker = TaskTracker::new();
    let mut first = tracker.wait_idle();
    let mut second = tracker.wait_idle();
    let count = Arc::new(Counter::default());
    let waker = Waker::from(count.clone());
    assert!(poll_once(&mut first, &waker).is_pending());
    assert!(poll_once(&mut second, &waker).is_pending());
    assert_eq!(Arc::strong_count(&count), 4);
    drop(first);
    assert_eq!(Arc::strong_count(&count), 3);
    tracker.close();
    tracker.close();
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(Arc::strong_count(&count), 2);
    run_ready(second);
    run_ready(tracker.wait_idle());
}

#[test]
fn changing_executors_releases_the_old_waker_and_only_wakes_the_new_one() {
    let tracker = TaskTracker::new();
    let token = tracker.token().unwrap();
    let mut wait = tracker.wait_idle();
    let old = Arc::new(Counter::default());
    let new = Arc::new(Counter::default());
    assert!(poll_once(&mut wait, &old.clone().into()).is_pending());
    assert_eq!(Arc::strong_count(&old), 2);
    assert!(poll_once(&mut wait, &new.clone().into()).is_pending());
    assert_eq!(Arc::strong_count(&old), 1);
    tracker.close();
    assert_eq!(new.0.load(SeqCst), 0);
    drop(token);
    assert_eq!(new.0.load(SeqCst), 1);
    assert_eq!(old.0.load(SeqCst), 0);
    run_ready(wait);
}

#[test]
fn last_token_wakes_all_waiters_without_repolling() {
    let tracker = TaskTracker::new();
    let first = tracker.token().unwrap();
    let last = tracker.token().unwrap();
    tracker.close();
    let mut waits = [tracker.wait_idle(), tracker.wait_idle()];
    let counts = [Arc::new(Counter::default()), Arc::new(Counter::default())];
    for (wait, count) in waits.iter_mut().zip(&counts) {
        assert!(poll_once(wait, &count.clone().into()).is_pending());
    }
    drop(first);
    assert_eq!(counts.each_ref().map(|c| c.0.load(SeqCst)), [0, 0]);
    let (tx, rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        drop(last);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|error| {
            panic!(
                "token drop {error}, wakes {:?}",
                counts.each_ref().map(|c| c.0.load(SeqCst))
            )
        });
    worker.join().unwrap();
    assert_eq!(counts.each_ref().map(|c| c.0.load(SeqCst)), [1, 1]);
    for wait in waits {
        run_ready(wait);
    }
}

#[test]
fn cancelled_slots_do_not_accumulate() {
    let tracker = TaskTracker::new();
    let mut keep = tracker.wait_idle();
    assert!(poll_once(&mut keep, Waker::noop()).is_pending());
    for _ in 0..1000 {
        let mut wait = tracker.wait_idle();
        assert!(poll_once(&mut wait, Waker::noop()).is_pending());
        drop(wait);
        assert_eq!(tracker.lock().waiters.len(), 1);
    }
}

struct Reenter(TaskTracker, Arc<AtomicUsize>);

impl Reenter {
    fn probe(&self) {
        assert!(
            self.0.state.try_lock().is_ok(),
            "tracker locked during callback"
        );
        drop(self.0.token());
        self.1.fetch_add(1, SeqCst);
    }
}

impl Wake for Reenter {
    fn wake(self: Arc<Self>) {
        self.probe();
    }
}

impl Drop for Reenter {
    fn drop(&mut self) {
        self.probe();
    }
}

#[test]
fn waker_drop_and_wake_can_reenter_on_replacement_cancellation_and_broadcast() {
    let tracker = TaskTracker::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let waker = || Waker::from(Arc::new(Reenter(tracker.clone(), calls.clone())));
    let mut wait = tracker.wait_idle();
    assert!(poll_once(&mut wait, &waker()).is_pending());
    assert!(poll_once(&mut wait, &waker()).is_pending());
    assert_eq!(calls.load(SeqCst), 1);
    drop(wait);
    assert_eq!(calls.load(SeqCst), 2);
    let mut wait = tracker.wait_idle();
    assert!(poll_once(&mut wait, &waker()).is_pending());
    tracker.close();
    assert_eq!(calls.load(SeqCst), 4);
    run_ready(wait);
}

struct Broken(Arc<AtomicUsize>);

impl Wake for Broken {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, SeqCst);
        panic!("wake failed");
    }
}

#[test]
fn broken_waiters_cannot_interrupt_broadcast_or_replace_an_unwinding_panic() {
    for unwinding in [false, true] {
        let tracker = TaskTracker::new();
        let mut waits = [
            tracker.wait_idle(),
            tracker.wait_idle(),
            tracker.wait_idle(),
        ];
        let failures = Arc::new(AtomicUsize::new(0));
        let good = Arc::new(Counter::default());
        for wait in &mut waits[..2] {
            assert!(poll_once(wait, &Arc::new(Broken(failures.clone())).into()).is_pending());
        }
        assert!(poll_once(&mut waits[2], &good.clone().into()).is_pending());
        let token = tracker.token().unwrap();
        tracker.close();
        let error = catch_unwind(move || {
            let _token = token;
            if unwinding {
                panic!("task failed");
            }
        })
        .unwrap_err();
        let expected = if unwinding {
            "task failed"
        } else {
            "wake failed"
        };
        assert_eq!(error.downcast_ref::<&str>(), Some(&expected));
        assert_eq!(failures.load(SeqCst), 2);
        assert_eq!(good.0.load(SeqCst), 1);
        for wait in waits {
            run_ready(wait);
        }
    }
}

#[test]
fn last_waker_reference_can_panic_on_both_wake_and_drop() {
    struct BrokenOnBoth(Arc<AtomicBool>);

    impl Wake for BrokenOnBoth {
        fn wake(self: Arc<Self>) {
            panic!("wake failed");
        }
    }

    impl Drop for BrokenOnBoth {
        fn drop(&mut self) {
            self.0.store(true, SeqCst);
            panic!("waker drop failed");
        }
    }

    let tracker = TaskTracker::new();
    let mut waits = [
        tracker.wait_idle(),
        tracker.wait_idle(),
        tracker.wait_idle(),
    ];
    // Put the faulty waker first in broadcast order.
    waits.sort_unstable_by_key(WaitIdle::key);
    let dropped = Arc::new(AtomicBool::new(false));
    let broken = Arc::new(BrokenOnBoth(dropped.clone()));
    let weak = Arc::downgrade(&broken);
    assert!(poll_once(&mut waits[0], &broken.into()).is_pending());
    assert_eq!(weak.strong_count(), 1);
    let counts = [Arc::new(Counter::default()), Arc::new(Counter::default())];
    for (wait, count) in waits[1..].iter_mut().zip(&counts) {
        assert!(poll_once(wait, &count.clone().into()).is_pending());
    }

    let error = catch_unwind(|| tracker.close()).unwrap_err();
    assert_eq!(error.downcast_ref::<&str>(), Some(&"wake failed"));
    assert!(dropped.load(SeqCst));
    assert_eq!(counts.each_ref().map(|c| c.0.load(SeqCst)), [1, 1]);
    for wait in waits {
        run_ready(wait);
    }
}

#[test]
fn unwinding_cancellation_preserves_the_original_panic_if_waker_drop_panics() {
    struct PanicOnDrop(Arc<AtomicBool>);

    impl Wake for PanicOnDrop {
        fn wake(self: Arc<Self>) {
            self.0.store(true, SeqCst);
        }
    }

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("waker drop failed");
        }
    }

    let tracker = TaskTracker::new();
    let woke = Arc::new(AtomicBool::new(false));
    let error = catch_unwind(|| {
        let mut wait = tracker.wait_idle();
        let waker = Waker::from(Arc::new(PanicOnDrop(woke.clone())));
        assert!(poll_once(&mut wait, &waker).is_pending());
        drop(waker);
        panic!("task failed");
    })
    .unwrap_err();
    assert_eq!(error.downcast_ref::<&str>(), Some(&"task failed"));
    assert!(!woke.load(SeqCst));
    assert!(tracker.lock().waiters.is_empty());
    tracker.close();
    run_ready(tracker.wait_idle());
}

#[test]
fn poisoned_lock_still_allows_cleanup() {
    let tracker = TaskTracker::new();
    let token = tracker.token().unwrap();
    assert!(
        catch_unwind(|| {
            let _guard = tracker.lock();
            panic!("poison");
        })
        .is_err()
    );
    tracker.close();
    drop(token);
    run_ready(tracker.wait_idle());
}

// Drive a single task by polling its handle. Erase only the submitted
// future because the handle type depends on its output alone.
#[derive(Clone)]
enum Manual {
    Poll,
    Reject(TaskTracker),
}

struct Handle<T>(Option<Pin<Box<dyn Future<Output = T> + Send>>>);

impl Spawn for Manual {
    type TaskHandle<T: Send + 'static> = Handle<T>;

    fn spawn<F>(&self, future: F) -> Handle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        if let Self::Reject(tracker) = self {
            assert!(tracker.state.try_lock().is_ok());
            tracker.close();
            assert!(poll_once(&mut tracker.wait_idle(), Waker::noop()).is_pending());
            panic!("spawner failed");
        }
        Handle(Some(Box::pin(future)))
    }
}

impl<T> Future for Handle<T> {
    type Output = Result<T, TaskJoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(task) = &mut self.0 else {
            return Poll::Ready(Err(TaskJoinError::Cancelled));
        };
        let result = core::task::ready!(task.as_mut().poll(cx));
        self.0 = None;
        Poll::Ready(Ok(result))
    }
}

impl<T: Send + 'static> TaskHandle<T> for Handle<T> {
    fn abort(&mut self) {
        self.0 = None;
    }

    fn detach(self) {
        assert!(run_ready(self).is_ok());
    }
}

#[test]
fn close_is_irreversible_and_rejects_all_forms_of_admission() {
    let tracker = TaskTracker::default();
    let spawner = Manual::Reject(tracker.clone());
    tracker.close();
    tracker.clone().close();
    assert_eq!(tracker.token().unwrap_err(), TaskTrackerClosedError);
    assert!(matches!(
        tracker.spawn(&spawner, async {}),
        Err(TaskTrackerClosedError)
    ));
    assert_eq!(
        tracker.spawn_detached(&spawner, async {}),
        Err(TaskTrackerClosedError)
    );
    run_ready(tracker.wait_idle());
}

#[test]
fn spawner_panic_releases_the_registration() {
    for detached in [false, true] {
        let tracker = TaskTracker::new();
        let spawner = Manual::Reject(tracker.clone());
        let error = catch_unwind(|| {
            if detached {
                tracker.spawn_detached(&spawner, async {}).unwrap();
            } else {
                drop(tracker.spawn(&spawner, async {}).unwrap());
            }
        })
        .unwrap_err();
        assert_eq!(error.downcast_ref::<&str>(), Some(&"spawner failed"));
        run_ready(tracker.wait_idle());
    }
}

#[test]
fn task_panic_and_normal_exit_release_registrations() {
    let tracker = TaskTracker::new();
    assert!(
        catch_unwind(|| {
            let handle = tracker
                .spawn(&Manual::Poll, async { panic!("task failed") })
                .unwrap();
            let _ = run_ready(handle);
        })
        .is_err()
    );
    tracker.spawn_detached(&Manual::Poll, async {}).unwrap();
    let task = tracker.spawn(&Manual::Poll, async { 42 }).unwrap();
    tracker.close();
    assert_eq!(run_ready(task), Ok(42));
    run_ready(tracker.wait_idle());
}

struct Cleanup(TaskTracker, Arc<AtomicBool>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        assert!(poll_once(&mut self.0.wait_idle(), Waker::noop()).is_pending());
        self.1.store(true, SeqCst);
    }
}

#[test]
fn abort_before_or_after_first_poll_drops_the_future_before_releasing_its_token() {
    for started in [false, true] {
        let tracker = TaskTracker::new();
        let cleaned = Arc::new(AtomicBool::new(false));
        let cleanup = Cleanup(tracker.clone(), cleaned.clone());
        let mut task = tracker
            .spawn(&Manual::Poll, async move {
                let _cleanup = cleanup;
                pending::<()>().await
            })
            .unwrap();
        tracker.close();
        if started {
            assert!(poll_once(&mut task, Waker::noop()).is_pending());
        }
        task.abort();
        assert!(cleaned.load(SeqCst));
        assert_eq!(run_ready(task), Err(TaskJoinError::Cancelled));
        run_ready(tracker.wait_idle());
    }
}
