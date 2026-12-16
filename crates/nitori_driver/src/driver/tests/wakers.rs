//! Wakers: a component's waker of a node that ended does not wake the
//! node added again under its key; an old outer waker woken first does
//! not take the new outer waker's notification.
use alloc::vec;

use nitori_hetero::list;

use super::{
    core,
    fixture::{Ctl, Leaf, Level, QT, Step, Top, clock, notes, take_wakers},
    outer, poll,
};
use crate::{
    driver::{Driver, OperationView, ViewField, root_context},
    structure::KeyAddress,
};

#[test]
fn a_shared_row_path_rejects_missing_and_incomplete_routes_and_follows_replacement() {
    use crate::driver::route_walk::{Down, Stop, path_rows};

    type Path = Down<Top, Leaf, Stop<Leaf>>;
    let mut driver = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let c = core(&mut driver);
    let here = KeyAddress::<Top, Top>::here();
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(5);
    let waker = |c: &mut super::Core<QT>| {
        let (_, ((_, source), ())) =
            path_rows::<Path, _>(c.root.view_root_mut().into_parts(), leaf.route())?;
        Some(source.component_at(0))
    };

    assert_eq!(waker(c), None);
    let n = c.add::<Leaf, _>(list![5], vec![], Level::Low).unwrap();
    assert!(path_rows::<Path, _>(c.root.view_root_mut().into_parts(), here.route()).is_none());
    assert!(path_rows::<Stop<Top>, _>(c.root.view_root_mut().into_parts(), leaf.route()).is_none());
    let before = waker(c).unwrap();
    c.end_for::<Leaf, _>(n, &3);
    c.after_lend();
    assert_eq!(waker(c), None);
    c.add::<Leaf, _>(list![5], vec![], Level::Low).unwrap();
    let after = waker(c).unwrap();
    assert_ne!(before, after);
    let view = <QT as OperationView<Leaf>>::view(c.root.view_root_mut(), &leaf, &mut c.cx).unwrap();
    assert_eq!(after, ViewField::<Ctl>::waker(&view));
}

#[test]
fn an_old_component_waker_does_not_wake_a_new_node() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let c = core(&mut d);
    let n = c
        .add::<Leaf, _>(nitori_hetero::list![5], vec![], Level::Low)
        .unwrap();
    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(5);
    let old = ViewField::<Ctl>::waker(
        &<QT as OperationView<Leaf>>::view(c.root.view_root_mut(), &at, &mut c.cx)
            .expect("the leaf is there"),
    );
    c.end_for::<Leaf, _>(n, &3);
    c.after_lend();
    c.add::<Leaf, _>(nitori_hetero::list![5], vec![], Level::Low)
        .unwrap();
    let new = ViewField::<Ctl>::waker(
        &<QT as OperationView<Leaf>>::view(c.root.view_root_mut(), &at, &mut c.cx)
            .expect("the leaf is there"),
    );
    assert_ne!(old, new);
    // the calls of both leaves ran their one step and wait
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    notes();
    let c = core(&mut d);
    let wake = |c: &mut super::Core<QT>, waker| {
        root_context::<QT>(&mut c.cx)
            .wakes
            .wake(&waker, Level::High);
        c.after_lend();
    };
    wake(c, old);
    let _ = poll(&mut d, &w);
    assert!(notes().is_empty());
    wake(core(&mut d), new);
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["ctl 5"]);
}

#[test]
fn a_new_outer_waker_polls_every_call_again() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::Hand(Level::Low), Step::Hand(Level::Low)],
            Level::Low,
        )
        .unwrap();
    let (_, w1) = outer();
    let _ = poll(&mut d, &w1);
    let (count2, w2) = outer();
    let _ = poll(&mut d, &w2);
    assert_eq!(notes(), ["call 1 #1", "call 1 #2"]);
    // the call's new waker wakes the new outer waker
    take_wakers(1).remove(0).wake();
    assert_eq!(count2.0.load(core::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn an_old_waker_woken_first_leaves_the_new_outer_waker_to_be_woken() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::Hand(Level::Low), Step::Hand(Level::Low)],
            Level::Low,
        )
        .unwrap();
    let (count1, w1) = outer();
    let _ = poll(&mut d, &w1);
    let (count2, w2) = outer();
    let _ = poll(&mut d, &w2);
    notes();
    // a resource keeps the waker made with the old outer waker, and the
    // new one
    let mut handed = take_wakers(1);
    let new = handed.remove(0);
    let old = handed.remove(0);
    let before = count1.0.load(core::sync::atomic::Ordering::SeqCst);
    old.wake_by_ref();
    assert_eq!(
        count1.0.load(core::sync::atomic::Ordering::SeqCst),
        before + 1
    );
    new.wake_by_ref();
    assert_eq!(count2.0.load(core::sync::atomic::Ordering::SeqCst), 1);
    let _ = poll(&mut d, &w2);
    assert_eq!(notes(), ["call 1 #3"]);
}

#[test]
fn outer_wakers_keep_independent_notification_flags() {
    use core::sync::atomic::Ordering::SeqCst;

    notes();
    let mut driver = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut driver)
        .add::<Leaf, _>(
            list![1],
            vec![
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
            ],
            Level::Low,
        )
        .unwrap();

    let (ancient_count, ancient_outer) = outer();
    let _ = poll(&mut driver, &ancient_outer);
    let ancient = take_wakers(1).remove(0);
    let (_, preceding_outer) = outer();
    let _ = poll(&mut driver, &preceding_outer);
    take_wakers(1);

    let (last_count, last_outer) = outer();
    let _ = poll(&mut driver, &last_outer);
    let last = take_wakers(1).remove(0);
    last.wake_by_ref();
    assert_eq!(last_count.0.load(SeqCst), 1);

    let (current_count, current_outer) = outer();
    let _ = poll(&mut driver, &current_outer);
    let current = take_wakers(1).remove(0);
    assert!(!current.will_wake(&ancient));
    assert!(!current.will_wake(&last));

    ancient.wake_by_ref();
    current.wake_by_ref();
    last.wake_by_ref();
    current.wake_by_ref();
    assert_eq!(ancient_count.0.load(SeqCst), 1);
    assert_eq!(last_count.0.load(SeqCst), 1);
    assert_eq!(current_count.0.load(SeqCst), 1);
    let _ = poll(&mut driver, &current_outer);
    let repolled = take_wakers(1).remove(0);
    assert!(current.will_wake(&repolled));
    repolled.wake_by_ref();
    assert_eq!(current_count.0.load(SeqCst), 2);
}
