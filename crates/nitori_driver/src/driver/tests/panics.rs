//! A panic in a request handler (through `operate`) and in a component's
//! operation (through a poll): the driver then refuses `operate`, is
//! ready, and ends no component when dropped.
extern crate std;

use alloc::vec;
use core::sync::atomic::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind};

use nitori_hetero::list;

use super::{
    core,
    fixture::{FixtureRootView, Hub, Leaf, Level, QT, Step, TopAsk, clock, notes},
    outer, poll,
};
use crate::{
    driver::{Driver, OperateError},
    need::Ref,
    request::NodeRequest,
    structure::KeyAddress,
};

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
        d.with_named_operations(|_| panic!("named entry panic"));
    }));
    assert!(unwound.is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_dead(d);
}
