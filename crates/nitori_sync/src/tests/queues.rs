use crate::{SharedState, Turn, TurnQueue, Wait, WaitQueue, transact};
use alloc::{boxed::Box, sync::Arc, task::Wake, vec::Vec};
use core::{
    cell::RefCell,
    future::Future,
    mem,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use std::sync::Mutex;

#[derive(Default)]
struct Log(Mutex<Vec<usize>>);

struct Record(Arc<Log>, usize);

impl Wake for Record {
    fn wake(self: Arc<Self>) {
        self.0.0.lock().unwrap().push(self.1);
    }
}

fn poll_once<F: Future>(future: Pin<&mut F>, log: &Arc<Log>, id: usize) -> Poll<F::Output> {
    let waker = Waker::from(Arc::new(Record(log.clone(), id)));
    future.poll(&mut Context::from_waker(&waker))
}

#[test]
fn fifo_survives_cancelling_middle_head_tail_and_moving_queue() {
    let log = Arc::new(Log::default());
    let state = RefCell::new(WaitQueue::new());
    let mut waits: Vec<_> = (0..7)
        .map(|id| {
            let mut wait = Box::pin(Wait::new(&state, |q| q));
            assert!(poll_once(wait.as_mut(), &log, id).is_pending());
            wait
        })
        .collect();
    drop(waits.remove(3));
    drop(waits.remove(0));
    drop(waits.pop());
    let mut moved = WaitQueue::new();
    state.with(|q| mem::swap(q, &mut moved));
    let mut held = crate::wakes::HeldWakes::new();
    assert!(moved.wake_one(held.wakes()));
    assert!(log.0.lock().unwrap().is_empty());
    held.release();
    assert_eq!(*log.0.lock().unwrap(), [1]);
    state.with(|q| mem::swap(q, &mut moved));
    transact(&state, |q, _, wakes| q.wake_all(wakes));
    assert_eq!(*log.0.lock().unwrap(), [1, 2, 4, 5]);
    assert!(state.with(|q| q.is_empty()));
    for mut wait in waits {
        assert_eq!(poll_once(wait.as_mut(), &log, 8), Poll::Ready(true));
    }
}

#[test]
fn queue_drop_disconnects_without_touching_tasks() {
    let state = RefCell::new(WaitQueue::new());
    let log = Arc::new(Log::default());
    let mut first = pin!(Wait::new(&state, |q| q));
    let mut second = pin!(Wait::new(&state, |q| q));
    assert!(poll_once(first.as_mut(), &log, 1).is_pending());
    assert!(poll_once(second.as_mut(), &log, 2).is_pending());
    state.with(|q| *q = WaitQueue::new());
    assert_eq!(Arc::strong_count(&log), 3);
    assert_eq!(poll_once(first.as_mut(), &log, 1), Poll::Ready(false));
    second.as_mut().cancel();
    assert_eq!(Arc::strong_count(&log), 1);
    assert!(log.0.lock().unwrap().is_empty());
}

#[test]
fn check_and_register_share_a_borrow_and_close_is_terminal() {
    struct State {
        ready: bool,
        queue: WaitQueue,
    }
    let state = RefCell::new(State {
        ready: false,
        queue: WaitQueue::new(),
    });
    let mut wait = pin!(Wait::new(&state, |s| &mut s.queue));
    let cx = &mut Context::from_waker(Waker::noop());
    assert!(wait.as_mut().poll_if(cx, |s| !s.ready).is_pending());
    state.with(|s| s.ready = true);
    assert_eq!(wait.as_mut().poll_if(cx, |s| !s.ready), Poll::Ready(true));
    assert!(state.with(|s| s.queue.is_empty()));
    let log = Arc::new(Log::default());
    let mut next = pin!(Wait::new(&state, |s| &mut s.queue));
    assert!(poll_once(next.as_mut(), &log, 9).is_pending());
    transact(&state, |s, _, wakes| s.queue.close(wakes));
    assert_eq!(*log.0.lock().unwrap(), [9]);
    assert_eq!(next.as_mut().poll(cx), Poll::Ready(false));
    assert_eq!(
        pin!(Wait::new(&state, |s| &mut s.queue)).poll(cx),
        Poll::Ready(false)
    );
}

#[test]
fn cancelling_a_grant_before_repoll_passes_it_on() {
    let state = RefCell::new(TurnQueue::new());
    let log = Arc::new(Log::default());
    let mut turns: Vec<_> = (0..5)
        .map(|id| {
            let mut turn = Box::pin(Turn::new(&state, |q| q));
            let waker = Waker::from(Arc::new(Record(log.clone(), id)));
            let result = turn.as_mut().poll_turn(&mut Context::from_waker(&waker));
            assert_eq!(
                result,
                if id == 0 {
                    Poll::Ready(true)
                } else {
                    Poll::Pending
                }
            );
            turn
        })
        .collect();
    turns[2].as_mut().abandon();
    let mut moved = TurnQueue::new();
    state.with(|q| mem::swap(q, &mut moved));
    state.with(|q| mem::swap(q, &mut moved));
    turns[0].as_mut().finish();
    assert_eq!(*log.0.lock().unwrap(), [1]);
    drop(turns.remove(1));
    assert_eq!(*log.0.lock().unwrap(), [1, 3]);
    assert_eq!(
        turns[2]
            .as_mut()
            .poll_turn(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(true)
    );
    turns[2].as_mut().abandon();
    assert_eq!(*log.0.lock().unwrap(), [1, 3, 4]);
    drop(turns);
    assert!(state.with(|q| q.is_empty()));
}

#[test]
fn dropping_turn_queue_revokes_head_and_disconnects_tail() {
    let state = RefCell::new(TurnQueue::new());
    let mut head = pin!(Turn::new(&state, |q| q));
    let mut tail = pin!(Turn::new(&state, |q| q));
    let cx = &mut Context::from_waker(Waker::noop());
    assert_eq!(head.as_mut().poll_turn(cx), Poll::Ready(true));
    assert!(tail.as_mut().poll_turn(cx).is_pending());
    state.with(|q| *q = TurnQueue::new());
    assert_eq!(head.as_mut().poll_turn(cx), Poll::Ready(false));
    assert_eq!(tail.as_mut().poll_turn(cx), Poll::Ready(false));
}

#[cfg(feature = "std")]
#[test]
fn turns_serialize_concurrent_messages_without_polling_for_progress() {
    use core::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        time::Duration,
    };
    use std::{
        sync::{Barrier, mpsc},
        thread,
        time::Instant,
    };

    struct Notify(mpsc::Sender<()>);
    impl Wake for Notify {
        fn wake(self: Arc<Self>) {
            self.0.send(()).unwrap();
        }
    }

    const WRITERS: usize = 3;
    const ROUNDS: usize = if cfg!(miri) { 4 } else { 256 };
    let queue = Mutex::new(TurnQueue::new());
    let start = Barrier::new(WRITERS);
    let active = AtomicBool::new(false);
    let completed = AtomicUsize::new(0);
    let waited = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..WRITERS {
            scope.spawn(|| {
                let deadline = Instant::now() + Duration::from_secs(30);
                for round in 0..ROUNDS {
                    let (tx, rx) = mpsc::channel();
                    let waker = Waker::from(Arc::new(Notify(tx)));
                    let cx = &mut Context::from_waker(&waker);
                    let mut turn = pin!(Turn::new(&queue, |q| q));
                    let mut result = turn.as_mut().poll_turn(cx);
                    if round == 0 {
                        start.wait();
                    }
                    while result.is_pending() {
                        waited.fetch_add(1, SeqCst);
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                            .unwrap_or_else(|err| {
                                panic!(
                                    "{err:?} at round {round}, completed {}",
                                    completed.load(SeqCst)
                                )
                            });
                        result = turn.as_mut().poll_turn(cx);
                    }
                    assert_eq!(result, Poll::Ready(true));
                    assert!(!active.swap(true, SeqCst));
                    thread::yield_now();
                    completed.fetch_add(1, SeqCst);
                    assert!(active.swap(false, SeqCst));
                    turn.as_mut().finish();
                }
            });
        }
    });
    assert!(waited.load(SeqCst) >= WRITERS - 1);
    assert_eq!(completed.load(SeqCst), WRITERS * ROUNDS);
    assert!(queue.with(|q| q.is_empty()));
}

#[test]
fn guard_covers_message_and_dropping_pending_acquire_relays_the_grant() {
    let queue = RefCell::new(TurnQueue::new());
    let log = Arc::new(Log::default());
    let mut a = pin!(Turn::new(&queue, |q| q));
    let mut b = pin!(Turn::new(&queue, |q| q));
    let mut c = pin!(Turn::new(&queue, |q| q));
    let mut first = a.as_mut().acquire();
    let mut middle = b.as_mut().acquire();
    let mut last = c.as_mut().acquire();
    let Poll::Ready(Some(grant)) = poll_once(Pin::new(&mut first), &log, 1) else {
        panic!("first writer did not acquire");
    };
    drop(first);
    assert!(poll_once(Pin::new(&mut middle), &log, 2).is_pending());
    assert!(poll_once(Pin::new(&mut last), &log, 3).is_pending());
    grant.finish();
    assert_eq!(*log.0.lock().unwrap(), [2]);
    drop(middle);
    assert_eq!(*log.0.lock().unwrap(), [2, 3]);
    let Poll::Ready(Some(grant)) = poll_once(Pin::new(&mut last), &log, 3) else {
        panic!("last writer did not acquire");
    };
    grant.abandon();
    assert!(queue.with(|q| q.is_empty()));
}

#[test]
fn debug_uses_metadata_without_reborrowing_or_formatting_the_state() {
    use alloc::format;
    struct State {
        waits: WaitQueue,
        turns: TurnQueue,
    }
    let state = RefCell::new(State {
        waits: WaitQueue::new(),
        turns: TurnQueue::new(),
    });
    let mut wait = pin!(Wait::new(&state, |s| &mut s.waits));
    let mut turn = pin!(Turn::new(&state, |s| &mut s.turns));
    let mut acquire = turn.as_mut().acquire();
    let cx = &mut Context::from_waker(Waker::noop());
    assert!(wait.as_mut().poll(cx).is_pending());
    let Poll::Ready(Some(grant)) = Pin::new(&mut acquire).poll(cx) else {
        panic!("first turn was not granted");
    };
    transact(&state, |s, later, _| {
        later.defer(|| {});
        assert!(format!("{later:?}").contains("len: 1"));
        assert!(format!("{:?}", s.waits).contains("is_empty: false"));
        assert!(format!("{:?}", s.turns).contains("is_empty: false"));
        assert!(format!("{wait:?}").contains("linked"));
        assert!(format!("{acquire:?}").contains("None"));
        assert!(format!("{grant:?}").contains("linked"));
    });
}

#[test]
fn queues_move_but_registrations_stay_pinned() {
    fn movable<T: Unpin + Send>() {}
    movable::<WaitQueue>();
    movable::<TurnQueue>();
    trait Check<Tag> {
        fn check() {}
    }
    impl<T> Check<()> for T {}
    impl<T: Unpin> Check<u8> for T {}
    <Wait<RefCell<WaitQueue>> as Check<_>>::check();
    <Turn<RefCell<TurnQueue>> as Check<_>>::check();
}

#[cfg(all(unix, not(miri)))]
#[test]
fn reentrant_borrow_during_withdrawal_aborts() {
    use std::{env, os::unix::process::ExitStatusExt, process::Command};
    const CHILD: &str = "NITORI_SYNC_TEST_REENTRANT_DROP";
    if env::var_os(CHILD).is_some() {
        let queue = RefCell::new(WaitQueue::new());
        let mut wait = Box::pin(Wait::new(&queue, |q| q));
        assert!(
            wait.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        queue.with(|_| drop(wait));
        return;
    }
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::queues::reentrant_borrow_during_withdrawal_aborts",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap()
        .status;
    assert_eq!(status.signal(), Some(6), "child status {status}");
}

#[test]
fn a_changed_projection_cannot_splice_an_unrelated_queue() {
    let state = RefCell::new(WaitQueue::new());
    let mut first = pin!(Wait::new(&state, |q| q));
    let mut other = pin!(Wait::new(&state, |q| q));
    let log = Arc::new(Log::default());
    assert!(poll_once(first.as_mut(), &log, 1).is_pending());
    let mut moved = state.take();
    assert!(poll_once(other.as_mut(), &log, 2).is_pending());
    assert!(poll_once(first.as_mut(), &log, 3).is_pending());
    let mut wakes = crate::wakes::Wakes::with_capacity(3);
    moved.wake_all(&mut wakes);
    state.with(|q| q.wake_all(&mut wakes));
    wakes.flush();
    assert_eq!(*log.0.lock().unwrap(), [1, 2]);
}

#[cfg(feature = "std")]
#[test]
fn dropping_a_moved_queue_can_race_repoll_of_its_nodes() {
    use std::thread;
    let state = Mutex::new(WaitQueue::new());
    let log = Arc::new(Log::default());
    let mut waits: Vec<_> = (0..4)
        .map(|id| {
            let mut wait = Box::pin(Wait::new(&state, |q| q));
            assert!(poll_once(wait.as_mut(), &log, id).is_pending());
            wait
        })
        .collect();
    let moved = state.with(mem::take);
    let worker = thread::spawn(move || drop(moved));
    for wait in &mut waits {
        assert_ne!(poll_once(wait.as_mut(), &log, 9), Poll::Ready(true));
    }
    worker.join().unwrap();
    for mut wait in waits {
        assert_eq!(poll_once(wait.as_mut(), &log, 9), Poll::Ready(false));
    }
    assert_eq!(Arc::strong_count(&log), 1);
}
