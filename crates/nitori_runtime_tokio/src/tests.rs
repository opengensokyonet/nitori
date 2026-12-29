use super::*;
use nitori_runtime::{TaskTracker, TaskTrackerClosedError};
use std::{
    error::Error,
    future::{pending, poll_fn},
    panic::panic_any,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    task::{Wake, Waker},
    thread,
};
use tokio::{runtime::Builder, time::timeout};

const LIMIT: Duration = Duration::from_secs(5);

fn host() -> tokio::runtime::Runtime {
    Builder::new_current_thread().enable_time().build().unwrap()
}

#[test]
fn context_lookup_preserves_the_handle_or_the_error_source() {
    let error = TokioRuntime::try_current().unwrap_err();
    assert!(matches!(error, CurrentRuntimeError::MissingContext { .. }));
    assert!(
        error
            .source()
            .unwrap()
            .downcast_ref::<TryCurrentError>()
            .unwrap()
            .is_missing_context()
    );
    let host = host();
    host.block_on(async {
        let runtime = TokioRuntime::try_current().unwrap();
        assert_eq!(runtime.handle().id(), host.handle().id());
    });
}

#[test]
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn context_lookup_reports_destroyed_thread_local() {
    struct Probe(mpsc::Sender<Result<TokioRuntime, CurrentRuntimeError>>);

    impl Drop for Probe {
        fn drop(&mut self) {
            // Keep assertions out of the thread-local destructor.
            let _ = self.0.send(TokioRuntime::try_current());
        }
    }

    thread_local! {
        static PROBE: std::cell::Cell<Option<Probe>> = const { std::cell::Cell::new(None) };
    }

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        // glibc runs the destructors in reverse registration order.
        PROBE.set(Some(Probe(tx)));
        assert!(Handle::try_current().unwrap_err().is_missing_context());
    })
    .join()
    .unwrap();
    let error = rx.recv_timeout(LIMIT).unwrap().unwrap_err();
    let CurrentRuntimeError::ThreadLocalDestroyed { source } = error else {
        panic!("unexpected context error: {error:?}");
    };
    assert!(source.is_thread_local_destroyed());
}

#[test]
fn use_the_bound_runtime_from_a_thread_with_no_context() {
    let host = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .unwrap();
    let handle = host.handle().clone();
    let (task, blocking, timer) = thread::spawn(move || {
        assert!(Handle::try_current().is_err());
        let runtime = TokioRuntime::from_handle(handle);
        let task = runtime.spawn(async { Handle::current().id() });
        let blocking = runtime.spawn_blocking(|| Handle::current().id());
        let clock = runtime.clock();
        let now = clock.now();
        assert_eq!(clock.checked_add(now, Duration::MAX), None);
        let timer: tokio::time::Sleep =
            clock.sleep_until(clock.checked_add(now, clock.timer_granularity()).unwrap());
        assert!(Handle::try_current().is_err());
        (task, blocking, timer)
    })
    .join()
    .unwrap();
    host.block_on(async {
        timeout(LIMIT, async {
            assert_eq!(task.await, Ok(host.handle().id()));
            assert_eq!(blocking.await, Ok(host.handle().id()));
            timer.await;
        })
        .await
        .unwrap();
    });
}

#[test]
fn a_timer_created_inside_another_runtime_follows_only_its_own_paused_clock() {
    let a = Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let b = host();
    let clock = TokioRuntime::from(a.handle().clone()).clock();
    let hour = Duration::from_secs(3600);
    a.block_on(tokio::time::advance(hour));
    let now = clock.now();
    let mut timer = {
        let _guard = b.enter();
        assert_eq!(clock.now(), now);
        let mut timer = Box::pin(clock.sleep_until(now + hour));
        assert_eq!(Handle::current().id(), b.handle().id());
        assert!(
            timer
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        timer
    };
    a.block_on(tokio::time::advance(hour + clock.timer_granularity()));
    b.block_on(async {
        assert!(clock.now() >= now + hour);
        timeout(LIMIT, &mut timer).await.unwrap();
    });
}

#[test]
fn abort_and_panic_have_distinct_join_errors() {
    let host = host();
    let runtime = TokioRuntime::from(host.handle().clone());
    host.block_on(async {
        let mut task = runtime.spawn(pending::<()>());
        task.abort();
        assert_eq!(
            timeout(LIMIT, &mut task).await.unwrap(),
            Err(TaskJoinError::Cancelled)
        );
        assert!(task.inner.is_none());
        let mut panic_task = runtime.spawn(async { panic!("async task") });
        assert_eq!((&mut panic_task).await, Err(TaskJoinError::Panicked));
        assert!(panic_task.inner.is_none());
    });
}

struct PanickingDrop(Arc<AtomicBool>);

impl Drop for PanickingDrop {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
        panic!("panic payload destructor failed");
    }
}

#[test]
fn async_join_isolates_a_panicking_payload_destructor() {
    let host = host();
    let runtime = TokioRuntime::from(host.handle().clone());
    let dropped = Arc::new(AtomicBool::new(false));
    let payload = PanickingDrop(dropped.clone());
    let task = runtime.spawn(async move { panic_any(payload) });
    assert_eq!(host.block_on(task), Err(TaskJoinError::Panicked));
    assert!(dropped.load(SeqCst));
}

#[test]
fn blocking_join_isolates_a_panicking_payload_destructor() {
    let host = host();
    let runtime = TokioRuntime::from(host.handle().clone());
    let dropped = Arc::new(AtomicBool::new(false));
    let payload = PanickingDrop(dropped.clone());
    let work = runtime.spawn_blocking(move || panic_any(payload));
    assert_eq!(host.block_on(work), Err(TaskJoinError::Panicked));
    assert!(dropped.load(SeqCst));
}

async fn wait_for_idle_notification(tracker: &TaskTracker) {
    struct CountWake {
        wakes: Arc<AtomicUsize>,
        task: Waker,
    }

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.wakes.fetch_add(1, SeqCst);
            self.task.wake_by_ref();
        }
    }

    let mut wait = tracker.wait_idle();
    assert!(
        Pin::new(&mut wait)
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let notified = poll_fn(|cx| {
        let waker = Waker::from(Arc::new(CountWake {
            wakes: wakes.clone(),
            task: cx.waker().clone(),
        }));
        Pin::new(&mut wait).poll(&mut Context::from_waker(&waker))
    });
    // A timer-driven poll can see Ready even if the tracker never woke us.
    timeout(LIMIT, notified).await.unwrap();
    assert_eq!(wakes.load(SeqCst), 1);
}

#[test]
fn dropping_cancels_while_detaching_allows_completion() {
    let host = host();
    let runtime = TokioRuntime::from(host.handle().clone());
    let cancelled = Arc::new(AtomicBool::new(false));
    let detached = Arc::new(AtomicBool::new(false));
    let tracker = TaskTracker::new();
    let ran = cancelled.clone();
    drop(
        tracker
            .spawn(&runtime, async move { ran.store(true, SeqCst) })
            .unwrap(),
    );
    let ran = detached.clone();
    tracker
        .spawn(&runtime, async move { ran.store(true, SeqCst) })
        .unwrap()
        .detach();
    tracker.close();
    host.block_on(wait_for_idle_notification(&tracker));
    assert!(!cancelled.load(SeqCst));
    assert!(detached.load(SeqCst));
}

#[test]
fn tracker_drains_joined_detached_and_aborted_tasks() {
    let host = host();
    host.block_on(async {
        let runtime = TokioRuntime::try_current().unwrap();
        let tracker = TaskTracker::new();
        let finished = Arc::new(AtomicBool::new(false));
        let flag = finished.clone();
        let task = tracker.spawn(&runtime, async { 17 }).unwrap();
        let mut aborted = tracker.spawn(&runtime, pending::<()>()).unwrap();
        tracker
            .spawn_detached(&runtime, async move {
                tokio::task::yield_now().await;
                flag.store(true, SeqCst);
            })
            .unwrap();
        tracker.close();
        assert_eq!(
            tracker.spawn_detached(&runtime, async {}),
            Err(TaskTrackerClosedError)
        );
        aborted.abort();
        wait_for_idle_notification(&tracker).await;
        assert!(finished.load(SeqCst));
        assert_eq!(task.await, Ok(17));
        assert_eq!(aborted.await, Err(TaskJoinError::Cancelled));
    });
}

#[test]
fn blocking_returns_values_and_reports_panic_and_shutdown() {
    let first = host();
    let runtime = TokioRuntime::from(first.handle().clone());
    let mut work = runtime.spawn_blocking(|| 42);
    assert_eq!(first.block_on(&mut work), Ok(42));
    assert!(work.inner.is_none());
    let mut failed = runtime.spawn_blocking(|| panic!("blocking task"));
    assert_eq!(first.block_on(&mut failed), Err(TaskJoinError::Panicked));
    assert!(failed.inner.is_none());
    drop(first);
    let cancelled = runtime.spawn_blocking(|| 99);
    assert_eq!(host().block_on(cancelled), Err(TaskJoinError::Cancelled));
}

#[test]
fn dropping_completed_blocking_work_drops_the_unclaimed_result_on_the_caller() {
    struct ReportDrop(mpsc::Sender<thread::ThreadId>);

    impl Drop for ReportDrop {
        fn drop(&mut self) {
            self.0.send(thread::current().id()).unwrap();
        }
    }

    let host = Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let runtime = TokioRuntime::from(host.handle().clone());
    let (tx, rx) = mpsc::channel();
    let work = runtime.spawn_blocking(move || ReportDrop(tx));
    // A second job on the sole worker cannot finish before the first.
    host.block_on(runtime.spawn_blocking(|| ())).unwrap();
    drop(work);
    assert_eq!(rx.try_recv().unwrap(), thread::current().id());
}

#[test]
fn dropping_blocking_work_skips_queued_jobs_and_never_waits_for_running_work() {
    let host = Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let runtime = TokioRuntime::from(host.handle().clone());
    let (started, ready) = mpsc::channel();
    let (release, hold) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let running = runtime.spawn_blocking(move || {
        started.send(()).unwrap();
        let released = hold.recv_timeout(LIMIT * 2);
        done.send(released).unwrap();
    });
    ready.recv_timeout(LIMIT).unwrap();

    let ran = Arc::new(AtomicBool::new(false));
    let flag = ran.clone();
    drop(runtime.spawn_blocking(move || flag.store(true, SeqCst)));
    let (returned, dropped) = mpsc::channel();
    let worker = thread::spawn(move || {
        drop(running);
        returned.send(()).unwrap();
    });
    dropped
        .recv_timeout(LIMIT)
        .expect("Drop waited for the running closure");
    release.send(()).unwrap();
    finished.recv_timeout(LIMIT).unwrap().unwrap();
    worker.join().unwrap();
    // With one worker, the next completion also fences the cancelled queue entry.
    host.block_on(runtime.spawn_blocking(|| ())).unwrap();
    assert!(!ran.load(SeqCst));
}
