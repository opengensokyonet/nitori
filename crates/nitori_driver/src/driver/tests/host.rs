//! Ownership, cleanup and queue handoff through the public host API.

use core::{
    cell::RefCell,
    pin::{Pin, pin},
    sync::atomic::Ordering::SeqCst,
    task::Context,
};
use nitori_hetero::list;
use nitori_sync::{Exclusive, TurnQueue, Wait, WaitQueue, wakes::HeldWakes};

use super::{
    fixture::{Hub, Level, QT, Top, TopAsk, clock},
    outer,
};
use crate::{
    driver::{Driver, OperateError},
    host::{Deferred, DriverClaim, DriverHost, DriverLifecycle, Termination},
    need::Ref,
    request::NodeRequest,
    structure::KeyAddress,
};

#[derive(Default)]
struct Protocol {
    waiters: WaitQueue,
    turns: TurnQueue,
    summary: Option<Termination>,
}

impl DriverLifecycle<QT> for Protocol {
    fn terminated(&mut self, reason: Termination, deferred: &mut Deferred<'_, QT>) {
        assert!(self.summary.replace(reason).is_none());
        self.waiters.close(deferred.wakes());
        self.turns.close(deferred.wakes());
    }
}

type Host = DriverHost<QT, Protocol>;

fn host() -> Host {
    Host::new(
        Driver::new(clock(), (), list![()], Level::Low),
        Protocol::default(),
    )
}

#[test]
fn owned_claim_drives_and_publishes_normal_completion() {
    let mut state = Exclusive::new(host());
    let mut claim = Host::claim(&mut state).unwrap();
    let (_, task) = outer();
    let mut cx = Context::from_waker(&task);
    assert!(Pin::new(&mut claim).poll(&mut cx).is_pending());
    claim.transact(|tx| {
        assert!(tx.host().claimed());
        tx.operate(&KeyAddress::here(), |view| {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), TopAsk::EndSelf));
        })
        .unwrap()
        .unwrap();
        assert_eq!(tx.host().termination(), Some(Termination::Completed));
    });
    assert!(Pin::new(&mut claim).poll(&mut cx).is_ready());
    drop(claim);
    assert_eq!(state.0.lifecycle().summary, Some(Termination::Completed));
    assert!(Host::claim(&mut state).is_err());
}

#[test]
fn one_shared_claim_closes_waiters_on_drop() {
    let state = RefCell::new(host());
    let claim = Host::claim(&state).unwrap();
    assert!(Host::claim(&state).is_err());
    let (count, task) = outer();
    let mut cx = Context::from_waker(&task);
    let mut wait = pin!(Wait::new(&state, |host| &mut host.lifecycle_mut().waiters));
    assert!(wait.as_mut().poll(&mut cx).is_pending());
    drop(claim);
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(wait.as_mut().poll(&mut cx), core::task::Poll::Ready(false));
    assert_eq!(
        Host::inspect(&state, |h| h.lifecycle().summary),
        Some(Termination::DriverDropped)
    );
    assert!(Host::claim(&state).is_err());
    assert_eq!(
        Host::lend_public::<Top, Ref<Hub>, _>(&state, &KeyAddress::here(), |_| ()),
        Err(OperateError::Ended)
    );
}

#[test]
fn explicit_end_is_idempotent_and_actions_run_after_borrow() {
    let state = RefCell::new(host());
    let claim = Host::claim(&state).unwrap();
    let (count, task) = outer();
    let mut held = HeldWakes::new();
    Host::transact(&state, |tx| {
        tx.lend_public::<Top, Ref<Hub>, _>(&KeyAddress::here(), |_| ())
            .unwrap()
            .unwrap();
        tx.update(|_, deferred| {
            deferred.wakes().wake(task);
            deferred.hold_wakes(&mut held);
            deferred
                .later()
                .defer(|| assert_eq!(state.borrow().termination(), Some(Termination::Ended)));
        });
        tx.end();
    });
    Host::end(&state);
    drop(claim);
    assert_eq!(count.0.load(SeqCst), 0);
    held.release();
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(
        Host::with_named_operations(&state, |_| ()),
        Err(OperateError::Ended)
    );
}

#[cfg(feature = "std")]
#[test]
fn a_transaction_panic_precedes_cleanup_and_does_not_poison_the_mutex() {
    use super::std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::Mutex,
    };
    let state = Mutex::new(host());
    let mut claim = Host::claim(&state).unwrap();
    let (count, task) = outer();
    let mut cx = Context::from_waker(&task);
    assert!(Pin::new(&mut claim).poll(&mut cx).is_pending());
    let (waiter, wake) = outer();
    let failure = catch_unwind(AssertUnwindSafe(|| {
        Host::transact(&state, |tx| {
            tx.update(|_, deferred| {
                deferred.later().defer(|| panic!("cleanup"));
                deferred.wakes().wake(wake);
            });
            let _ = tx.with_named_operations::<()>(|_| panic!("operation"));
        });
    }))
    .unwrap_err();
    assert_eq!(failure.downcast_ref::<&str>(), Some(&"operation"));
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(waiter.0.load(SeqCst), 1);
    assert!(state.lock().unwrap().unwound());
    assert_eq!(
        Host::inspect(&state, |h| h.lifecycle().summary),
        Some(Termination::Panicked)
    );
    assert_eq!(
        Host::operate(&state, &KeyAddress::here(), |_| ()),
        Err(OperateError::Panicked)
    );
    assert!(Pin::new(&mut claim).poll(&mut cx).is_ready());
}

#[cfg(feature = "std")]
#[test]
fn a_lifecycle_panic_during_unwind_does_not_abort_or_repeat() {
    use super::std::panic::{AssertUnwindSafe, catch_unwind};
    struct Failing(usize);
    impl DriverLifecycle<QT> for Failing {
        fn terminated(&mut self, _: Termination, actions: &mut Deferred<'_, QT>) {
            self.0 += 1;
            actions.later().defer(|| panic!("later"));
            panic!("termination");
        }
    }
    let state = RefCell::new(DriverHost::new(
        Driver::<QT>::new(clock(), (), list![()], Level::Low),
        Failing(0),
    ));
    let claim = DriverHost::claim(&state).unwrap();
    let failure = catch_unwind(AssertUnwindSafe(|| {
        DriverHost::transact(&state, |_| panic!("original"));
    }))
    .unwrap_err();
    assert_eq!(failure.downcast_ref::<&str>(), Some(&"original"));
    drop(claim);
    assert_eq!(state.borrow().lifecycle().0, 1);
    assert!(state.borrow().unwound());
}

const _: fn() = || {
    fn unpin<T: Unpin>() {}
    unpin::<Host>();
    unpin::<Deferred<'static, QT>>();
    unpin::<DriverClaim<Exclusive<Host>, QT, Protocol>>();
    #[cfg(feature = "std")]
    {
        fn send<T: Send>() {}
        send::<Host>();
        send::<DriverClaim<Exclusive<Host>, QT, Protocol>>();
    }
    trait Check<Tag> {
        fn check() {}
    }
    impl<T> Check<()> for T {}
    impl<T: Send> Check<u8> for T {}
    impl<T: Sync> Check<u16> for T {}
    <Deferred<'static, QT> as Check<_>>::check();
};

#[test]
fn a_poll_panic_retires_the_tree_and_notifies_the_driver_once() {
    use super::{
        fixture::{Leaf, Step},
        std::panic::{AssertUnwindSafe, catch_unwind},
    };
    use alloc::vec;

    let mut tree = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    super::core(&mut tree)
        .add::<Leaf, _>(list![1], vec![Step::Panic], Level::Low)
        .unwrap();
    let state = RefCell::new(Host::new(tree, Protocol::default()));
    let mut claim = Host::claim(&state).unwrap();
    let (count, task) = outer();
    let mut cx = Context::from_waker(&task);
    let result = catch_unwind(AssertUnwindSafe(|| Pin::new(&mut claim).poll(&mut cx)));
    assert!(result.is_err());
    assert_eq!(state.borrow().termination(), Some(Termination::Panicked));
    assert_eq!(count.0.load(SeqCst), 1);
    drop(claim);
    assert_eq!(count.0.load(SeqCst), 1);
}

#[cfg(feature = "std")]
#[test]
fn deferred_keeps_the_first_cleanup_panic_and_finishes_notifications() {
    use super::std::panic::{AssertUnwindSafe, catch_unwind};
    let (notified, wake) = outer();
    let (branch, task) = outer();
    let mut batch = Deferred::<QT>::new();
    batch.later().defer(|| panic!("first"));
    batch.later().defer(|| panic!("second"));
    batch.outer().branch(task);
    batch.wakes().wake(wake);
    let panic = catch_unwind(AssertUnwindSafe(|| batch.release())).unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"first"));
    assert_eq!(branch.0.load(SeqCst), 1);
    assert_eq!(notified.0.load(SeqCst), 1);
}

#[test]
fn caller_owned_batch_spans_multiple_borrows() {
    let state = RefCell::new(host());
    let _claim = Host::claim(&state).unwrap();
    let mut deferred = Deferred::with_wakes_capacity(4);
    let (count, task) = outer();
    state.borrow_mut().transact_deferred(&mut deferred, |tx| {
        tx.update(|_, actions| actions.wakes().wake(task));
    });
    state
        .borrow_mut()
        .transact_deferred(&mut deferred, |tx| tx.end());
    assert_eq!(count.0.load(SeqCst), 0);
    deferred.release();
    assert_eq!(count.0.load(SeqCst), 1);
}
