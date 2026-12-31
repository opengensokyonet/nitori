//! Panics that stop the driver and a panic caught by a waiting branch.
extern crate std;

use alloc::{sync::Arc, task::Wake, vec};
use core::{
    pin::Pin,
    sync::atomic::Ordering,
    task::{Context, Waker},
};
use std::panic::{AssertUnwindSafe, catch_unwind};

use nitori_hetero::list;

use super::{
    core,
    fixture::{FixtureRootView, Hub, Leaf, Level, QT, Step, TopAsk, clock, notes},
    outer, poll,
};
use crate::{
    call::tests::host,
    driver::{Driver, OperateError},
    need::Ref,
    request::NodeRequest,
    structure::KeyAddress,
};

struct PanicOnDrop;
#[expect(clippy::manual_noop_waker, reason = "its drop panics")]
impl Wake for PanicOnDrop {
    fn wake(self: Arc<Self>) {}
}
impl Drop for PanicOnDrop {
    fn drop(&mut self) {
        panic!("dropping the old branch waker");
    }
}

#[test]
fn a_panic_dropping_the_old_waker_affects_only_that_wait() {
    let mut host = host(0);
    let mut wait = host.state().settle(1);
    let old = Waker::from(Arc::new(PanicOnDrop));
    assert!(
        Pin::new(&mut wait)
            .poll(&mut Context::from_waker(&old))
            .is_pending()
    );
    drop(old);

    let (branch, waker) = outer();
    let mut cx = Context::from_waker(&waker);
    assert!(Pin::new(&mut wait).poll(&mut cx).is_pending());
    let waits = host.take_settles(true).unwrap();
    let mut slot = crate::driver::OuterWake::new();
    assert_eq!(waits.finish(Some(&mut host), Some(&mut slot)), None);
    assert!(Pin::new(&mut wait).poll(&mut cx).is_ready());
    assert_eq!(branch.0.load(Ordering::SeqCst), 0);
    let panic = catch_unwind(AssertUnwindSafe(|| slot.notify())).unwrap_err();
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"dropping the old branch waker")
    );
    assert_eq!(branch.0.load(Ordering::SeqCst), 1);
    drop(wait);

    let mut next = host.state().settle(2);
    assert!(Pin::new(&mut next).poll(&mut cx).is_pending());
    assert_eq!(branch.0.load(Ordering::SeqCst), 1);
    let waits = host.take_settles(true).unwrap();
    assert_eq!(waits.finish(Some(&mut host), None), Some(2));
    assert_eq!(branch.0.load(Ordering::SeqCst), 2);
    assert!(Pin::new(&mut next).poll(&mut cx).is_ready());
    drop(waker);
    assert_eq!(Arc::strong_count(&branch), 1);
}

/// What a driver that panicked does: refuse, be ready, end nothing.
fn assert_dead(mut d: Driver<QT>) {
    let out = d.operate(&KeyAddress::here(), |_| {
        unreachable!("nothing is lent after a panic")
    });
    assert_eq!(out, Err(OperateError::Panicked));
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    notes();
    drop(d);
    assert!(notes().is_empty());
}

#[test]
fn a_handler_that_panics_in_operate_leaves_the_driver_refusing() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(nitori_hetero::list![1], vec![], Level::Low)
        .unwrap();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        d.operate(
            &KeyAddress::here(),
            |FixtureRootView { requests: tops, .. }| {
                tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Panic));
            },
        )
    }));
    assert!(unwound.is_err());
    assert_eq!(notes(), ["top Panic"]);
    assert_dead(d);
}

#[test]
fn a_component_operation_that_panics_in_a_poll_leaves_the_driver_refusing() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    // the call wakes its leaf's component, whose wake panics
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::Wake(vec![Level::Low]), Step::PanicOnWake],
            Level::Low,
        )
        .unwrap();
    let (_, w) = outer();
    let unwound = catch_unwind(AssertUnwindSafe(|| poll(&mut d, &w)));
    assert!(unwound.is_err());
    assert_eq!(notes(), ["call 1 #1", "ctl 1"]);
    assert_dead(d);
}

#[test]
fn operate_panic_wakes_the_pending_outer_waker() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _ = d.operate(&KeyAddress::here(), |_| panic!("operate panic"));
    }));
    assert!(unwound.is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_dead(d);
}

#[test]
fn lend_panic_wakes_the_pending_outer_waker() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _ = d.lend::<_, Ref<Hub>, _>(&KeyAddress::here(), |_| panic!("lend panic"));
    }));
    assert!(unwound.is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_dead(d);
}

#[test]
fn operate_named_panic_wakes_the_pending_outer_waker() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _ = d
            .operate_named()
            .leaf_requests(&KeyAddress::here(), |_| panic!("named panic"));
    }));
    assert!(unwound.is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_dead(d);
}

#[test]
fn with_named_operations_panic_wakes_the_pending_outer_waker() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);

    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _ = d.with_named_operations(|_| panic!("named entry panic"));
    }));
    assert!(unwound.is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_dead(d);
}

#[test]
fn a_panicking_branch_does_not_strand_later_settles() {
    struct Panics;
    impl Wake for Panics {
        fn wake(self: Arc<Self>) {
            panic!("branch wake");
        }
    }
    for (panicking, deferred) in [(0, false), (1, false), (0, true), (1, true)] {
        let mut host = host(0);
        let mut waits = [
            host.state().settle(1),
            host.state().settle(2),
            host.state().settle(3),
        ];
        let (branch, waker) = outer();
        let bad = Waker::from(Arc::new(Panics));
        for (i, wait) in waits.iter_mut().enumerate() {
            let w = if i == panicking { &bad } else { &waker };
            assert!(
                Pin::new(wait)
                    .poll(&mut Context::from_waker(w))
                    .is_pending()
            );
        }
        let batch = host.take_settles(true).unwrap();
        let mut slot = crate::driver::OuterWake::new();
        if deferred {
            assert_eq!(batch.finish(Some(&mut host), Some(&mut slot)), None);
            assert_eq!(branch.0.load(Ordering::SeqCst), 0);
            assert!(catch_unwind(AssertUnwindSafe(|| slot.notify())).is_err());
        } else {
            assert!(catch_unwind(AssertUnwindSafe(|| batch.finish(None, None))).is_err());
        }
        assert_eq!(branch.0.load(Ordering::SeqCst), 2);
        for wait in &mut waits {
            assert!(
                Pin::new(wait)
                    .poll(&mut Context::from_waker(&waker))
                    .is_ready()
            );
        }
    }
}
