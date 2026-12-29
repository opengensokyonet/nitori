//! Priorities: what is woken while another item is handled, woken more
//! than once, woken by a standard waker at the call's priority, settled,
//! woken by itself, and a call that never stops waking itself.
use alloc::{vec, vec::Vec};
use core::{pin::Pin, sync::atomic::Ordering::SeqCst, task::Context};

use nitori_hetero::list;

use super::{
    core,
    fixture::{Ask, Level, QT, Step, clock, notes, take_wakers},
    outer, poll,
};
use crate::driver::Driver;

/// A driver with the leaves `leaves`, each added at `Low` in order
/// with its script, and the notes of adding them dropped.
pub(super) fn with_leaves(leaves: Vec<(u32, Vec<Step>)>) -> Driver<QT> {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    for (k, script) in leaves {
        core(&mut d)
            .add::<super::fixture::Leaf, _>(nitori_hetero::list![k], script, Level::Low)
            .expect("the key is free");
        core(&mut d).after_lend();
    }
    d
}

#[test]
fn a_higher_component_woken_meanwhile_is_next() {
    let mut d = with_leaves(vec![
        (1, vec![Step::Wake(vec![Level::High])]),
        (2, vec![Step::Pend]),
    ]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1", "ctl 1", "call 2 #1"]);
}

#[test]
fn woken_twice_is_handled_once_at_the_highest() {
    let mut d = with_leaves(vec![
        (
            1,
            vec![Step::Wake(vec![Level::Low, Level::High, Level::Mid])],
        ),
        (2, vec![Step::Pend]),
    ]);
    // the first call runs first; the second waits at `Mid`, so the
    // component comes before it only at the highest of its wakes
    raise(&mut d, 1, Level::High);
    raise(&mut d, 2, Level::Mid);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1", "ctl 1", "call 2 #1"]);
}

/// Wake the call of the node `node` at `p` in the queue.
fn raise(d: &mut Driver<QT>, node: u32, p: Level) {
    core(d).ready.wake(
        crate::driver::ready::Item {
            node,
            target: crate::driver::ready::Target::Call(0),
        },
        p,
    );
}

#[test]
fn a_standard_waker_wakes_at_the_priority_set() {
    let mut d = with_leaves(vec![
        (1, vec![Step::Hand(Level::Low)]),
        (2, vec![Step::Hand(Level::High)]),
    ]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1", "call 2 #1"]);
    // woken outside, the first one first: the priority set is read when
    // the wake is handled
    take_wakers(1).remove(0).wake();
    take_wakers(2).remove(0).wake();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 2 #2", "call 1 #2"]);
}

#[test]
fn settling_goes_on_after_the_requests_by_priority() {
    // settling high, the call goes on before the low one still queued
    let mut d = with_leaves(vec![
        (1, vec![Step::Settle(Ask::Leaf(2, 7), Level::High)]),
        (2, vec![Step::Pend]),
    ]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    // the request is handled before the call goes on
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "leaf 2 asked 7",
            "call 1 settled",
            "call 1 #2",
            "call 2 #1"
        ]
    );
    assert_eq!(core(&mut d).trace, [(0, 1, true)]);
    // settling low, it waits behind the low one queued before
    let mut d = with_leaves(vec![
        (1, vec![Step::Settle(Ask::Leaf(9, 7), Level::Low)]),
        (2, vec![Step::Pend]),
    ]);
    let _ = poll(&mut d, &w);
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "leaf request 7 undelivered: NoNode",
            "call 2 #1",
            "call 1 settled",
            "call 1 #2"
        ]
    );
    assert_eq!(core(&mut d).trace, [(0, 1, false)]);
}

#[test]
fn settling_in_futures_unordered_sees_the_result_without_another_wake_source() {
    use super::fixture::TopAsk;

    let add = Ask::Top(TopAsk::AddTwig(1, 7, false));
    let mut d = with_leaves(vec![(1, vec![Step::SettleBranch(add, Level::Low)])]);
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "top AddTwig(1, 7, false)",
            "top: Ok(())",
            "call 1 sees twigs [7]"
        ]
    );
}

#[test]
fn repolling_a_settle_in_the_same_loan_still_waits() {
    let mut d = with_leaves(vec![(
        1,
        vec![Step::RepollSettle(Ask::Leaf(1, 7), Level::Low)],
    )]);
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(
        notes(),
        ["call 1 #1", "leaf 1 asked 7", "call 1 settled", "call 1 #2"]
    );
}

#[test]
fn cancelling_one_settle_preserves_the_other_waker_and_priority() {
    let mut d = with_leaves(vec![
        (1, vec![Step::CancelSettle(Ask::Leaf(1, 7), Level::Low)]),
        (2, vec![Step::Pend]),
    ]);
    raise(&mut d, 1, Level::High);
    raise(&mut d, 2, Level::Mid);
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "leaf 1 asked 7",
            "call 2 #1",
            "call 1 settled",
            "call 1 #2"
        ]
    );
}

#[test]
fn a_direct_settle_neither_wakes_the_task_nor_overtakes_a_mid_priority_call() {
    let mut d = with_leaves(vec![
        (
            1,
            vec![
                Step::Hand(Level::High),
                Step::Settle(Ask::Leaf(1, 7), Level::Low),
            ],
        ),
        (2, vec![Step::Hand(Level::Mid)]),
    ]);
    let (_, first) = outer();
    assert!(poll(&mut d, &first).is_pending());
    assert_eq!(notes(), ["call 1 #1", "call 2 #1"]);
    take_wakers(1).remove(0).wake();
    take_wakers(2).remove(0).wake();

    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(
        notes(),
        [
            "call 1 #2",
            "leaf 1 asked 7",
            "call 2 #2",
            "call 1 settled",
            "call 1 #3"
        ]
    );
    assert_eq!(count.0.load(SeqCst), 0);
    assert_eq!(core(&mut d).poll_work.items, 3);
}

#[test]
fn waits_outside_the_call_complete_when_the_batch_ends_its_node() {
    let mut d = with_leaves(vec![(1, vec![Step::HandSettles(Ask::Leaf(1, 200))])]);
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "leaf 1 asked 200",
            "end 1 Reason(200)",
            "branch woken"
        ]
    );
    assert_eq!(core(&mut d).poll_work.items, 1);
    let mut waits = super::fixture::HANDED_SETTLES.take().unwrap();
    let mut cx = Context::from_waker(&w);
    assert!(Pin::new(&mut waits.polled).poll(&mut cx).is_ready());
    assert!(Pin::new(&mut waits.unpolled).poll(&mut cx).is_ready());
}

#[test]
fn a_wait_outside_a_returned_call_wakes_without_requeuing_the_call() {
    let mut host = crate::call::tests::host(0);
    let mut wait = host.state().settle(1);
    let (count, waker) = outer();
    let mut cx = Context::from_waker(&waker);
    assert!(Pin::new(&mut wait).poll(&mut cx).is_pending());
    let waits = host.take_settles(false).unwrap();
    assert_eq!(waits.finish(Some(&mut host), None), None);
    assert_eq!(count.0.load(SeqCst), 1);
    assert!(Pin::new(&mut wait).poll(&mut cx).is_ready());
}

#[test]
fn both_live_branches_wake_and_the_highest_priority_wins() {
    for (p, q) in [(2, 1), (1, 2)] {
        let mut host = crate::call::tests::host(0);
        let mut first = host.state().settle(p);
        let mut second = host.state().settle(q);
        let (a, wa) = outer();
        let (b, wb) = outer();
        let mut ca = Context::from_waker(&wa);
        let mut cb = Context::from_waker(&wb);
        assert!(Pin::new(&mut first).poll(&mut ca).is_pending());
        assert!(Pin::new(&mut second).poll(&mut cb).is_pending());
        let waits = host.take_settles(true).unwrap();
        assert_eq!(waits.finish(Some(&mut host), None), Some(2));
        assert_eq!(a.0.load(SeqCst), 1);
        assert_eq!(b.0.load(SeqCst), 1);
        assert!(Pin::new(&mut second).poll(&mut cb).is_ready());
        assert!(Pin::new(&mut first).poll(&mut ca).is_ready());
    }
}

#[test]
fn a_late_poll_observes_its_own_loan_and_only_the_latest_waker_fires() {
    let mut host = crate::call::tests::host(0);
    let mut previous = host.state().settle(3);
    // Neither creating nor completing an unpolled wait schedules a call.
    let waits = host.take_settles(true).unwrap();
    assert_eq!(waits.finish(Some(&mut host), None), None);

    let mut current = host.state().settle(1);
    let (old, old_waker) = outer();
    let (new, new_waker) = outer();
    let mut cx = Context::from_waker(&old_waker);
    assert!(Pin::new(&mut current).poll(&mut cx).is_pending());
    assert!(Pin::new(&mut previous).poll(&mut cx).is_ready());
    drop(previous);

    let mut cx = Context::from_waker(&new_waker);
    assert!(Pin::new(&mut current).poll(&mut cx).is_pending());
    let waits = host.take_settles(true).unwrap();
    assert!(Pin::new(&mut current).poll(&mut cx).is_pending());
    assert_eq!(new.0.load(SeqCst), 0);
    assert_eq!(waits.finish(Some(&mut host), None), Some(1));
    assert_eq!(old.0.load(SeqCst), 0);
    assert_eq!(new.0.load(SeqCst), 1);
    assert!(Pin::new(&mut current).poll(&mut cx).is_ready());
}

#[test]
fn woken_by_itself_it_is_queued_again() {
    let mut d = with_leaves(vec![
        (1, vec![Step::WakeSelf, Step::Pend]),
        (2, vec![Step::Pend]),
    ]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    // the call's own wake queues it behind the other call; the component
    // wakes itself once more when woken (one `WakeSelf` in its script)
    assert_eq!(notes(), ["call 1 #1", "call 2 #1", "call 1 #2"]);
    let mut d = with_leaves(vec![(
        1,
        vec![Step::WakeSelf, Step::Wake(vec![Level::Low])],
    )]);
    let _ = poll(&mut d, &w);
    // the component, woken, wakes itself once more
    assert_eq!(notes(), ["call 1 #1", "call 1 #2", "ctl 1", "ctl 1"]);
}

#[test]
fn a_spinning_call_gives_way_at_the_budget() {
    let mut d = with_leaves(vec![(1, vec![Step::Spin]), (2, vec![Step::Pend])]);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let first = notes();
    assert_eq!(first.len(), 128);
    assert_eq!(first[..2], ["call 1 #1", "call 2 #1"]);
    assert!(count.0.load(core::sync::atomic::Ordering::SeqCst) >= 1);
    assert!(poll(&mut d, &w).is_pending());
    let second = notes();
    assert_eq!(second.len(), 128);
    assert!(second.iter().all(|n| n.starts_with("call 1 #")));
}

#[test]
fn edits_inherit_the_priority_of_the_ready_item() {
    use super::fixture::TopAsk;

    let mut d = with_leaves(vec![
        (
            1,
            vec![Step::Ask(vec![
                Ask::Top(TopAsk::AddInherited(3, vec![Step::Pend])),
                Ask::Top(TopAsk::ReplaceInherited(4, vec![Step::Pend], 0)),
            ])],
        ),
        (2, vec![Step::Pend]),
        (4, vec![Step::Pend]),
    ]);
    raise(&mut d, 1, Level::High);
    raise(&mut d, 2, Level::Mid);

    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    let calls: Vec<_> = notes()
        .into_iter()
        .filter(|note| note.starts_with("call "))
        .collect();
    assert_eq!(calls, ["call 1 #1", "call 3 #1", "call 4 #1", "call 2 #1"]);
    assert_eq!(
        core(&mut d).poll_work,
        crate::driver::PollWork {
            items: 4,
            requests: 2,
            nodes_added: 2,
            nodes_ended: 1,
        },
    );
}

#[test]
fn edits_can_choose_a_different_priority() {
    use super::fixture::TopAsk;

    let mut d = with_leaves(vec![
        (
            1,
            vec![Step::Ask(vec![
                Ask::Top(TopAsk::Add(3, vec![Step::Pend], Level::Low)),
                Ask::Top(TopAsk::Replace(4, vec![Step::Pend], 0, Level::Low)),
            ])],
        ),
        (2, vec![Step::Pend]),
        (4, vec![Step::Pend]),
    ]);
    raise(&mut d, 1, Level::High);
    raise(&mut d, 2, Level::Mid);

    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    let calls: Vec<_> = notes()
        .into_iter()
        .filter(|note| note.starts_with("call "))
        .collect();
    assert_eq!(calls, ["call 1 #1", "call 2 #1", "call 3 #1", "call 4 #1"]);
}

#[test]
fn an_external_edit_inherits_the_drivers_initial_priority() {
    use super::fixture::{Leaf, TopAsk};
    use crate::{request::NodeRequest, structure::KeyAddress};

    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Mid);
    core(&mut d)
        .add::<Leaf, _>(list![1], vec![Step::Pend], Level::High)
        .unwrap();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    notes();

    for (key, priority) in [(2, Level::Low), (3, Level::High)] {
        core(&mut d)
            .add::<Leaf, _>(list![key], vec![Step::Pend], priority)
            .unwrap();
    }
    let root = KeyAddress::here();
    d.operate(&root, |view| {
        view.requests.push(NodeRequest::new(
            root.clone(),
            TopAsk::AddInherited(4, vec![Step::Pend]),
        ));
    })
    .unwrap();
    let _ = poll(&mut d, &w);
    let calls: Vec<_> = notes()
        .into_iter()
        .filter(|note| note.starts_with("call "))
        .collect();
    assert_eq!(calls, ["call 3 #1", "call 4 #1", "call 2 #1"]);
}
