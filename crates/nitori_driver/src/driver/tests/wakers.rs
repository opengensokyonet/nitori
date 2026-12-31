//! Wakers: a component's waker of a node that ended does not wake the
//! node added again under its key; a call's waker wakes the outer waker of
//! the last poll, whichever it was handed out under.
use alloc::vec;
use core::sync::atomic::Ordering::SeqCst;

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

/// Nothing tells the driver that two outer wakers are of one task: a runtime
/// may hand out one that `will_wake` never recognizes.
#[test]
fn an_unfamiliar_outer_waker_polls_no_call_that_was_not_woken() {
    const LEAVES: u32 = 8;

    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    for leaf in 0..LEAVES {
        core(&mut d)
            .add::<Leaf, _>(
                list![leaf],
                vec![Step::Hand(Level::Low), Step::Hand(Level::Low)],
                Level::Low,
            )
            .unwrap();
    }
    let (_, first) = outer();
    let _ = poll(&mut d, &first);
    assert_eq!(notes().len(), LEAVES as usize);
    for _ in 0..3 {
        let (_, next) = outer();
        let _ = poll(&mut d, &next);
        assert_eq!(notes(), [""; 0]);
    }
    take_wakers(3).remove(0).wake();
    let (_, next) = outer();
    let _ = poll(&mut d, &next);
    assert_eq!(notes(), ["call 3 #2"]);
}

#[test]
fn a_call_waker_wakes_the_outer_waker_of_the_last_poll_once() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(
            list![1],
            vec![
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
                Step::Hand(Level::Low),
            ],
            Level::Low,
        )
        .unwrap();
    let (count1, w1) = outer();
    let _ = poll(&mut d, &w1);
    let first = take_wakers(1).remove(0);
    let (count2, w2) = outer();
    let _ = poll(&mut d, &w2);
    notes();

    // a resource keeps the waker handed out under the first outer waker
    first.wake_by_ref();
    first.wake_by_ref();
    assert_eq!(count1.0.load(SeqCst), 0);
    assert_eq!(count2.0.load(SeqCst), 1);

    // woken, and then polled with another outer waker before the first
    // task ran
    let (count3, w3) = outer();
    let _ = poll(&mut d, &w3);
    assert_eq!(notes(), ["call 1 #2"]);
    let second = take_wakers(1).remove(0);
    assert!(second.will_wake(&first));
    second.wake();
    first.wake();
    assert_eq!(count1.0.load(SeqCst), 0);
    assert_eq!(count2.0.load(SeqCst), 1);
    assert_eq!(count3.0.load(SeqCst), 1);
    let _ = poll(&mut d, &w3);
    assert_eq!(notes(), ["call 1 #3"]);
}

/// What an operation leaves to do wakes the outer waker even when a call
/// woke it before.
#[test]
fn an_operation_wakes_the_outer_waker_a_call_has_woken() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(list![1], vec![Step::Hand(Level::Low)], Level::Low)
        .unwrap();
    let (count, w) = outer();
    let _ = poll(&mut d, &w);
    take_wakers(1).remove(0).wake();
    assert_eq!(count.0.load(SeqCst), 1);
    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(1);
    let asked = d.operate(&at, |view| {
        view.wakes
            .wake(&ViewField::<Ctl>::waker(&view), Level::High);
    });
    assert_eq!(asked, Ok(Some(())));
    assert_eq!(count.0.load(SeqCst), 2);
}

#[test]
fn external_wakers_copy_the_owner_and_survive_exclusive_loans() {
    use super::fixture::Hub;
    use crate::need::{Mut, Ref, Under, WakerOf, Wakes};
    use nitori_hetero::{List, list_pat};

    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(list![5], vec![], Level::Low)
        .unwrap();
    let (_, task) = outer();
    assert!(poll(&mut d, &task).is_pending());
    notes();
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(5);
    let here = KeyAddress::here();
    let hub = d
        .lend_public::<Top, WakerOf<Hub>, _>(&here, |w| w)
        .unwrap()
        .unwrap();
    let expected = d
        .operate(&leaf, |v| ViewField::<Ctl>::waker(&v))
        .unwrap()
        .unwrap();
    d.lend::<Leaf, List![Mut<Ctl>, WakerOf<Ctl>, WakerOf<Hub>, Wakes<Level>], _>(
        &leaf,
        |list_pat![ctl, own, parent, wakes]| {
            assert_eq!(ctl.key, 5);
            assert_eq!(own, expected);
            assert_eq!(parent, hub);
            wakes.wake(&own, Level::High);
        },
    )
    .unwrap()
    .unwrap();
    assert!(poll(&mut d, &task).is_pending());
    assert_eq!(notes(), ["ctl 5"]);
    d.lend_public::<Leaf, List![WakerOf<Ctl>, Ref<Ctl>], _>(&leaf, |list_pat![w, ctl]| {
        assert_eq!(ctl.key, 5);
        assert_eq!(w, expected);
    })
    .unwrap()
    .unwrap();
    d.lend::<Top, Under<Hub, List![WakerOf<Ctl>, Mut<Ctl>]>, _>(&here, |members| {
        let list_pat![w, ctl] = members.get(&5).unwrap();
        assert_eq!(*w, expected);
        assert_eq!(ctl.key, 5);
    })
    .unwrap()
    .unwrap();
}
