//! The external operation: a lending at a node by its key address, and
//! what it is refused.
extern crate std;

use alloc::vec;
use core::sync::atomic::Ordering;

use nitori_hetero::list;

use super::{
    core,
    fixture::{Ctl, FixtureRootView, Leaf, Level, QT, Step, Top, TopAsk, clock, notes},
    outer, poll,
};
use crate::{
    call::tests::{ConnOneView, ConnTwoView, Q1, Q2},
    driver::{Driver, OperateError, ViewField},
    request::NodeRequest,
    structure::KeyAddress,
    test_fixtures::fixtures::{CloseConn, Conn2, LinkCore, LinkId, LinkPath, TestClock},
};

#[test]
fn it_lends_at_the_node_or_finds_none() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(nitori_hetero::list![1], vec![], Level::Low)
        .unwrap();
    let at = |k| KeyAddress::<Top, Top>::child::<Leaf, _>(k);
    let key = d.operate(&at(1), |view| ViewField::<Ctl>::field(&view).key);
    assert_eq!(key, Ok(Some(1)));
    let none = d.operate(&at(9), |view| ViewField::<Ctl>::field(&view).key);
    assert_eq!(none, Ok(None));
}

#[test]
fn it_wakes_the_driver_when_something_is_ready() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, w) = outer();
    let _ = poll(&mut d, &w);
    let before = count.0.load(Ordering::SeqCst);
    let out = d.operate(
        &KeyAddress::here(),
        |FixtureRootView { requests: tops, .. }| {
            tops.push(NodeRequest::new(
                KeyAddress::here(),
                TopAsk::Add(3, vec![], Level::Low),
            ))
        },
    );
    assert_eq!(out, Ok(Some(())));
    assert!(count.0.load(Ordering::SeqCst) > before);
    notes();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 3 #1"]);
}

#[test]
fn ending_the_root_in_operate_wakes_the_pending_driver() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let (count, waker) = outer();
    assert!(poll(&mut d, &waker).is_pending());
    let before = count.0.load(Ordering::SeqCst);

    let out = d.operate(
        &KeyAddress::here(),
        |FixtureRootView { requests, .. }| {
            requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::EndSelf))
        },
    );
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["top EndSelf", "end top Reason(())"]);
    let after_operate = count.0.load(Ordering::SeqCst);
    assert!(poll(&mut d, &waker).is_ready());
    assert_eq!(
        after_operate - before,
        1,
        "wake required before the next poll"
    );
}

#[test]
fn after_a_panic_it_is_refused() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(nitori_hetero::list![1], vec![Step::Panic], Level::Low)
        .unwrap();
    let (_, w) = outer();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| poll(&mut d, &w)));
    assert!(unwound.is_err());
    let out = d.operate(&KeyAddress::here(), |_| ());
    assert_eq!(out, Err(OperateError::Panicked));
    notes();
    drop(d);
    assert!(notes().is_empty());
}

#[test]
fn asked_to_close_either_connection_ends_the_driver() {
    let args = || {
        list![
            crate::test_fixtures::parts::CoreArgs,
            crate::test_fixtures::parts::LossArgs { window: 4 },
            crate::test_fixtures::parts::WatchArgs
        ]
    };
    let clock = || TestClock {
        last: core::time::Duration::from_secs(10),
    };
    let (_, w) = outer();
    let mut d = Driver::<Q1>::new(clock(), (), args(), 0);
    let out = d.operate(&KeyAddress::here(), |ConnOneView { requests, .. }| {
        requests.push(NodeRequest::new(KeyAddress::here(), CloseConn(1)))
    });
    assert_eq!(out, Ok(Some(())));
    assert!(poll(&mut d, &w).is_ready());
    let mut d = Driver::<Q2>::new(clock(), (), args(), 0);
    core(&mut d)
        .add::<LinkPath, _>(nitori_hetero::list![LinkId(1)], 5, 0)
        .unwrap();
    // a link path's core, lent from outside, then the connection closed
    let id = d.operate(
        &KeyAddress::<Conn2, Conn2>::child::<LinkPath, _>(LinkId(1)),
        |view| ViewField::<LinkCore>::field(&view).rx,
    );
    assert!(matches!(id, Ok(Some(_))));
    let out = d.operate(&KeyAddress::here(), |ConnTwoView { requests, .. }| {
        requests.push(NodeRequest::new(KeyAddress::here(), CloseConn(1)))
    });
    assert_eq!(out, Ok(Some(())));
    assert_eq!(
        d.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Ended)
    );
    assert!(poll(&mut d, &w).is_ready());
}

#[test]
fn short_phases_keep_one_request_batch() {
    notes();
    let mut driver = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut driver)
        .add::<Leaf, _>(nitori_hetero::list![2], vec![], Level::Low)
        .unwrap();
    let root = KeyAddress::here();
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(2);
    let result = driver.operate_named().leaf_batch(&root, |sequence| {
        let ((), sequence) = sequence.next(|_| ());
        let (present, sequence) = sequence.next(|leaves| leaves.get(&2).is_some());
        assert!(present);
        let ((), sequence) = sequence.next(|requests| {
            requests.push(NodeRequest::new(root.clone(), TopAsk::End(2, 0)));
        });
        let (present, _) = sequence.next(|leaves| leaves.get(&2).is_some());
        present
    });
    assert_eq!(result, Ok(Some(true)));
    assert_eq!(driver.operate(&leaf, |_| ()), Ok(None));
}
