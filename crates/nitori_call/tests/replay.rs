//! Integration tests for `nitori_call` (replay).

#![feature(impl_trait_in_assoc_type)]
mod support;

use nitori_call::{Call, CallPoll, Direct, DirectView, Lend, ReceiverAccess, call};
use std::{
    future::poll_fn,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::{Pin, pin},
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
use support::WakeCount;

#[call]
async fn ask_in_branches(io: &mut impl ReceiverAccess, branches: Vec<Waker>) {
    poll_fn(|_| {
        for branch in &branches {
            if io
                .poll_access(&mut Context::from_waker(branch), |_, _| Poll::Ready(()))
                .is_ready()
            {
                return Poll::Ready(());
            }
        }
        Poll::Pending
    })
    .await
}

#[test]
fn a_panicking_branch_does_not_skip_the_next_wake() {
    struct Panics;
    impl Wake for Panics {
        fn wake(self: Arc<Self>) {
            panic!("branch wake");
        }
    }
    let (count, next) = WakeCount::new();
    let mut call = pin!(Call::<Direct<()>, _>::new(AskInBranches::new(vec![
        Waker::from(Arc::new(Panics)),
        next
    ])));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        call.as_mut().poll_return_with(None, &mut cx),
        CallPoll::NeedsView
    );
    assert_eq!(count.get(), 0);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut value = ();
        let view = pin!(DirectView(Pin::new(&mut value)));
        call.as_mut()
            .poll_return_with(Some(Lend::Fixed(view)), &mut cx)
    }));
    assert!(result.is_err());
    assert_eq!(count.get(), 1);
}

#[test]
fn the_lock_is_free_while_replaying_even_on_unwind() {
    use std::sync::Mutex;
    struct Probe(Arc<Mutex<Vec<u8>>>, bool);
    impl Wake for Probe {
        fn wake(self: Arc<Self>) {
            self.0.try_lock().expect("branch woke under lock").push(1);
            assert!(!self.1, "branch panic");
        }
    }
    for panics in [false, true] {
        let lock = Arc::new(Mutex::new(Vec::new()));
        let branches = vec![
            Waker::from(Arc::new(Probe(lock.clone(), panics))),
            Waker::from(Arc::new(Probe(lock.clone(), false))),
        ];
        let mut host = &*lock;
        let mut operation = pin!(host.ask_in_branches_unpin(branches));
        let result = catch_unwind(AssertUnwindSafe(|| support::poll_once(operation.as_mut())));
        if panics {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), Poll::Ready(()));
        }
        assert_eq!(*lock.try_lock().unwrap(), [1, 1]);
    }
}

struct Unit;
impl nitori_call::ReceiverFamily for Unit {
    type ReceiverView<'a> = ();
}

#[test]
fn a_reacquisition_that_always_suspends_once_delivers_the_view() {
    use nitori_call::{AcquisitionState, drive};
    use std::cell::Cell;
    for suspensions in [1, 2, 4] {
        let starts = Cell::new(0);
        let source = AcquisitionState::<Unit, _, _>::new(|| {
            starts.set(starts.get() + 1);
            assert!(starts.get() <= 2, "restarted an answered request");
            let mut remaining = suspensions;
            poll_fn(move |cx| {
                if remaining > 0 {
                    remaining -= 1;
                    cx.waker().wake_by_ref();
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            })
        });
        let (count, branch) = WakeCount::new();
        let mut call = pin!(drive(source, AskInBranches::new(vec![branch])));
        for _ in 0..2 * suspensions {
            assert!(support::poll_once(call.as_mut()).is_pending());
        }
        assert!(support::poll_once(call.as_mut()).is_ready());
        assert_eq!(count.get(), suspensions);
        assert_eq!(starts.get(), 2);
    }
}

struct SecondThenFirst;
impl<A: nitori_call::Receivers, B: nitori_call::Receivers> nitori_call::Operation<(A, B)>
    for SecondThenFirst
{
    type Output = ();
    type Yield = ();
}
impl<'s, A: ReceiverAccess, B: ReceiverAccess> nitori_call::Start<'s, (A, B)> for SecondThenFirst {
    type Fut = impl Future<Output = ()>;
    fn start(self, (mut a, mut b): (A, B), _: nitori_call::Emitter<'s, ()>) -> Self::Fut {
        async move {
            poll_fn(|cx| b.poll_access(cx, |_, _| Poll::Ready(()))).await;
            support::only_when_woken(poll_fn(|cx| a.poll_access(cx, |_, _| Poll::Ready(())))).await;
        }
    }
}

#[test]
fn replay_relocks_in_request_order_even_when_tuple_order_differs() {
    use nitori_call::{AcquisitionState, Guarded, Locked, drive, drive_composed};
    use std::{cell::RefCell, sync::Mutex};
    for composed in [false, true] {
        let (a, b) = (Mutex::new(()), Mutex::new(()));
        let log = RefCell::new(Vec::new());
        let a = AcquisitionState::<Locked<Mutex<()>>, _, _>::new(|| {
            log.borrow_mut().push('A');
            std::future::ready(a.lock().unwrap())
        });
        let b = AcquisitionState::<Locked<Mutex<()>>, _, _>::new(|| {
            log.borrow_mut().push('B');
            std::future::ready(b.lock().unwrap())
        });
        if composed {
            support::run_ready(drive_composed((a, b), (Guarded, Guarded), SecondThenFirst));
        } else {
            support::run_ready(drive((a, b), SecondThenFirst));
        }
        assert_eq!(*log.borrow(), ['B', 'A', 'B', 'A']);
    }
}

#[test]
fn scope_dispatches_before_acquiring_the_guard() {
    use nitori_call::{AcquiredScope, LockAcquisition, Locked, ReceiverScope};
    use std::sync::Mutex;
    struct Check(Arc<Mutex<usize>>);
    impl Wake for Check {
        fn wake(self: Arc<Self>) {
            *self.0.try_lock().expect("scope retained its guard") += 1;
        }
    }
    let lock = Arc::new(Mutex::new(0));
    let branch = Waker::from(Arc::new(Check(lock.clone())));
    let mut source = pin!(LockAcquisition::new(&*lock));
    let mut scope = pin!(AcquiredScope::new(source.as_mut()));
    let mut call = pin!(Call::<Locked<Mutex<usize>>, _>::new(AskInBranches::new(
        vec![branch]
    )));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(scope.as_mut().poll_view(&mut cx).is_ready());
    assert!(scope.as_mut().poll_call(call.as_mut(), &mut cx).is_ready());
    assert!(scope.release());
    assert_eq!(*lock.try_lock().unwrap(), 1);
}

#[test]
fn caller_replacement_runs_before_constructing_tuple_views() {
    use nitori_call::{AcquisitionState, Constructed, Receiver, ReceiverFamily, drive};
    use std::sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    };
    struct Host(Arc<Mutex<()>>);
    impl ReceiverFamily for Host {
        type ReceiverView<'v> = MutexGuard<'v, ()>;
    }
    impl Receiver for Host {
        type Family = Host;
        fn view<'v>(self: Pin<&'v mut Self>) -> MutexGuard<'v, ()>
        where
            Self: 'v,
        {
            self.get_mut().0.lock().unwrap()
        }
    }
    struct Caller(Arc<Mutex<()>>, Arc<AtomicBool>);
    impl Wake for Caller {
        fn wake(self: Arc<Self>) {
            panic!("unexpected caller wake")
        }
    }
    impl Drop for Caller {
        fn drop(&mut self) {
            assert!(
                self.0.try_lock().is_ok(),
                "view constructed before registration"
            );
            self.1.store(true, Ordering::SeqCst);
        }
    }

    let lock = Arc::new(Mutex::new(()));
    let dropped = Arc::new(AtomicBool::new(false));
    let mut host = Host(lock.clone());
    let source = AcquisitionState::<Unit, _, _>::new(std::future::pending);
    let mut call = pin!(drive(
        (source, Constructed::new(Pin::new(&mut host))),
        SecondThenFirst
    ));
    assert!(support::poll_once(call.as_mut()).is_pending());
    let caller = Waker::from(Arc::new(Caller(lock, dropped.clone())));
    assert!(
        call.as_mut()
            .poll(&mut Context::from_waker(&caller))
            .is_pending()
    );
    drop(caller);
    assert!(!dropped.load(Ordering::SeqCst));
    assert!(support::poll_once(call.as_mut()).is_pending());
    assert!(dropped.load(Ordering::SeqCst));
}

#[cfg(feature = "tokio-sync")]
#[test]
fn two_fifo_waiters_do_not_keep_yielding_the_guard_to_each_other() {
    use nitori_call::{LockAcquisition, drive};
    let lock = tokio::sync::Mutex::new(());
    let held = lock.try_lock().unwrap();
    let (one, first) = WakeCount::new();
    let (two, second) = WakeCount::new();
    let wait = |waker| drive(LockAcquisition::new(&lock), AskInBranches::new(vec![waker]));
    let mut a = pin!(wait(first));
    let mut b = pin!(wait(second));
    assert!(support::poll_once(a.as_mut()).is_pending());
    assert!(support::poll_once(b.as_mut()).is_pending());
    drop(held);
    // Both contenders release for replay and rejoin the FIFO once.
    assert!(support::poll_once(a.as_mut()).is_pending());
    assert!(support::poll_once(b.as_mut()).is_pending());
    assert!(support::poll_once(a.as_mut()).is_ready());
    assert!(support::poll_once(b.as_mut()).is_ready());
    assert_eq!((one.get(), two.get()), (1, 1));
    assert!(lock.try_lock().is_ok());
}

#[test]
fn an_unrelated_pending_retry_does_not_discard_a_ready_view() {
    use nitori_call::{AcquisitionState, drive};
    let a = AcquisitionState::<Unit, _, _>::new(|| std::future::ready(()));
    let mut first = true;
    let b = AcquisitionState::<Unit, _, _>::new(|| {
        let ready = std::mem::take(&mut first);
        poll_fn(move |cx| {
            if ready {
                Poll::Ready(())
            } else {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        })
    });
    // B was used before A's branch asked. Only A is needed after replay.
    support::run_ready(drive((a, b), SecondThenFirst));
}
