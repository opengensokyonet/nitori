//! The slot outlives every borrow, even one crossed by an unwind.
use super::{
    core,
    fixture::*,
    outer, poll,
    std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::Mutex,
    },
};
use crate::{
    driver::{Driver, OperateError, OuterWake},
    need::Ref,
    request::NodeRequest,
    structure::KeyAddress,
};
use alloc::{sync::Arc, task::Wake, vec};
use core::{
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
    task::Waker,
};
use nitori_hetero::list;

fn driver() -> Driver<QT> {
    notes();
    Driver::new(clock(), (), list![()], Level::Low)
}

fn add(d: &mut Driver<QT>, slot: &mut OuterWake, key: u32) {
    d.with_deferred_wake(slot)
        .operate(
            &KeyAddress::here(),
            |FixtureRootView { requests, .. }| {
                requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    TopAsk::Add(key, vec![], Level::Low),
                ));
            },
        )
        .unwrap();
}

#[test]
fn multiple_entries_coalesce_and_replacement_preserves_both_notifications() {
    let mut d = driver();
    let (one, w) = outer();
    let (two, next) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let mut slot = OuterWake::new();
    add(&mut d, &mut slot, 1);
    add(&mut d, &mut slot, 2);
    assert!(d.with_deferred_wake(&mut slot).poll(next).is_pending());
    d.with_deferred_wake(&mut slot).end();
    assert_eq!(one.0.load(SeqCst), 0);
    assert_eq!(two.0.load(SeqCst), 0);
    slot.notify();
    assert_eq!(one.0.load(SeqCst), 1);
    assert_eq!(two.0.load(SeqCst), 1);
}

struct Probe {
    lock: Arc<Mutex<()>>,
    wakes: Arc<AtomicUsize>,
    drops: Arc<AtomicUsize>,
}
impl Wake for Probe {
    fn wake(self: Arc<Self>) {
        assert!(self.lock.try_lock().is_ok());
        self.wakes.fetch_add(1, SeqCst);
    }
}
impl Drop for Probe {
    fn drop(&mut self) {
        assert!(self.lock.try_lock().is_ok());
        self.drops.fetch_add(1, SeqCst);
    }
}

#[test]
fn replacement_and_end_release_the_users_wakers_outside_the_lock() {
    for direct in [false, true] {
        let mut d = driver();
        let lock = Arc::new(Mutex::new(()));
        let wakes = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let probe = || {
            Waker::from(Arc::new(Probe {
                lock: lock.clone(),
                wakes: wakes.clone(),
                drops: drops.clone(),
            }))
        };
        let first = probe();
        if direct {
            assert!(poll(&mut d, &first).is_pending());
        } else {
            assert!(
                d.with_deferred_wake(&mut OuterWake::new())
                    .poll(first.clone())
                    .is_pending()
            );
        }
        drop(first);
        let mut slot = OuterWake::new();
        let second = probe();
        {
            let _guard = lock.lock().unwrap();
            let mut entry = d.with_deferred_wake(&mut slot);
            assert!(entry.poll(second).is_pending());
            entry.end();
            assert_eq!(drops.load(SeqCst), 0);
            assert_eq!(wakes.load(SeqCst), 0);
        }
        drop(slot);
        assert_eq!(drops.load(SeqCst), 1);
        assert_eq!(wakes.load(SeqCst), 1);
        drop(d.take_ended());
        assert_eq!(drops.load(SeqCst), 2);
    }
}

#[test]
fn an_unwind_only_records_the_wake_even_across_two_guards() {
    for entry in 0..4 {
        let mut d = driver();
        let (count, w) = outer();
        assert!(poll(&mut d, &w).is_pending());
        let mut slot = OuterWake::new();
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let mut held = d.with_deferred_wake(&mut slot);
            let here = KeyAddress::here();
            match entry {
                0 => {
                    let _ = held.operate(&here, |_| panic!("operate"));
                }
                1 => {
                    let _ = held.lend::<_, Ref<Hub>, _>(&here, |_| panic!("lend"));
                }
                2 => held
                    .with_named_operations(|mut ops| {
                        let _ = ops.leaf_requests(&here, |_| panic!("named"));
                    })
                    .unwrap(),
                _ => held
                    .with_named_operations::<()>(|_| panic!("callback"))
                    .unwrap(),
            }
        }));
        assert!(unwound.is_err());
        assert_eq!(count.0.load(SeqCst), 0);
        slot.notify();
        assert_eq!(count.0.load(SeqCst), 1);
        assert_eq!(
            d.operate(&KeyAddress::here(), |_| ()),
            Err(OperateError::Panicked)
        );
        assert!(poll(&mut d, &w).is_ready());
        assert_eq!(count.0.load(SeqCst), 1);
    }
}

#[test]
fn a_call_waker_joins_the_outermost_notice_and_is_rearmed_on_poll() {
    let mut d = driver();
    core(&mut d)
        .add::<Leaf, _>(
            list![1],
            vec![Step::Hand(Level::Low), Step::Hand(Level::Low)],
            Level::Low,
        )
        .unwrap();
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let call = take_wakers(1).remove(0);
    let mut first = OuterWake::new();
    let mut second = OuterWake::new();
    d.with_deferred_wake(&mut first)
        .operate(&KeyAddress::here(), |_| call.wake_by_ref())
        .unwrap();
    d.with_deferred_wake(&mut second)
        .lend::<_, Ref<Hub>, _>(&KeyAddress::here(), |_| call.wake_by_ref())
        .unwrap();
    drop(second);
    assert_eq!(count.0.load(SeqCst), 0);
    drop(first);
    assert_eq!(count.0.load(SeqCst), 1);
    assert!(
        d.with_deferred_wake(&mut OuterWake::new())
            .poll(w)
            .is_pending()
    );
    call.wake();
    assert_eq!(count.0.load(SeqCst), 2);
}

#[test]
fn a_poll_unwind_hands_off_its_registration_once() {
    let mut d = driver();
    core(&mut d)
        .add::<Leaf, _>(list![1], vec![Step::Panic], Level::Low)
        .unwrap();
    let (count, w) = outer();
    let mut slot = OuterWake::new();
    assert!(
        catch_unwind(AssertUnwindSafe(|| d
            .with_deferred_wake(&mut slot)
            .poll(w.clone())))
        .is_err()
    );
    assert_eq!(count.0.load(SeqCst), 0);
    drop(slot);
    assert_eq!(count.0.load(SeqCst), 1);
    assert!(poll(&mut d, &w).is_ready());
}

#[test]
fn polling_an_ended_driver_retires_the_untaken_trees_waker() {
    let mut d = driver();
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    drop(w);
    d.end();
    let mut slot = OuterWake::new();
    assert!(
        d.with_deferred_wake(&mut slot)
            .poll(Waker::noop().clone())
            .is_ready()
    );
    assert!(Arc::strong_count(&count) > 1);
    drop(slot);
    assert_eq!(Arc::strong_count(&count), 1);
    assert_eq!(count.0.load(SeqCst), 1);
}

#[test]
fn polling_with_the_same_waker_keeps_the_spare_until_unlock() {
    let mut d = driver();
    let (count, first) = outer();
    let second = first.clone();
    let lock = Mutex::new(());
    let mut slot = OuterWake::new();
    {
        let _guard = lock.lock().unwrap();
        assert!(d.with_deferred_wake(&mut slot).poll(first).is_pending());
        add(&mut d, &mut slot, 1);
        let mut entry = d.with_deferred_wake(&mut slot);
        assert!(entry.poll(second).is_pending());
        // The spare and the original registration both still own a reference.
        assert_eq!(Arc::strong_count(&count), 3);
        entry.end();
        assert_eq!(count.0.load(SeqCst), 0);
    }
    slot.notify();
    // Reusing one registration coalesces the wakes from add and end.
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(Arc::strong_count(&count), 2);
    drop(d.take_ended());
    assert_eq!(Arc::strong_count(&count), 1);
}

#[test]
fn a_poll_ending_a_leaf_defers_the_follow_up_poll() {
    let mut d = driver();
    core(&mut d)
        .add::<Leaf, _>(
            list![1],
            vec![Step::Ask(vec![Ask::Top(TopAsk::End(1, 7))])],
            Level::Low,
        )
        .unwrap();
    let (count, w) = outer();
    let mut slot = OuterWake::new();
    assert!(d.with_deferred_wake(&mut slot).poll(w.clone()).is_pending());
    assert!(core(&mut d).tables.has_ended());
    assert!(core(&mut d).ready.is_empty());
    assert_eq!(count.0.load(SeqCst), 0);
    drop(slot);
    assert_eq!(count.0.load(SeqCst), 1);
    assert!(poll(&mut d, &w).is_pending());
    assert!(!core(&mut d).tables.has_ended());
    assert_eq!(count.0.load(SeqCst), 1);
}

#[test]
fn an_unwound_core_retires_both_wakers_without_registering_again() {
    let mut d = driver();
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    drop(w);
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            let _ = d.operate(&KeyAddress::here(), |_| panic!("unwind"));
        }))
        .is_err()
    );
    assert!(core(&mut d).running);
    let mut slot = OuterWake::new();
    let _ = d.with_deferred_wake(&mut slot);
    assert!(core(&mut d).outer.is_none());
    assert!(core(&mut d).shared.take_outer().is_none());
    assert_eq!(Arc::strong_count(&count), 3);
    drop(slot);
    assert_eq!(Arc::strong_count(&count), 1);
    assert_eq!(count.0.load(SeqCst), 1);
}

#[test]
fn settle_branches_run_after_unlock_even_when_the_node_ended() {
    use core::{future::Future, pin::Pin, task::Context};
    for request in [7, 200] {
        let mut d =
            super::priority::with_leaves(vec![(1, vec![Step::HandSettles(Ask::Leaf(1, request))])]);
        let lock = Arc::new(Mutex::new(()));
        let wakes = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        BRANCH.set(Some(Waker::from(Arc::new(Probe {
            lock: lock.clone(),
            wakes: wakes.clone(),
            drops: drops.clone(),
        }))));
        let mut slot = OuterWake::new();
        let guard = lock.lock().unwrap();
        assert!(
            d.with_deferred_wake(&mut slot)
                .poll(Waker::noop().clone())
                .is_pending()
        );
        let mut waits = HANDED_SETTLES.take().unwrap();
        let mut cx = Context::from_waker(Waker::noop());
        assert!(Pin::new(&mut waits.polled).poll(&mut cx).is_ready());
        assert!(Pin::new(&mut waits.unpolled).poll(&mut cx).is_ready());
        assert_eq!(wakes.load(SeqCst), 0);
        drop(guard);
        slot.notify();
        assert_eq!(wakes.load(SeqCst), 1);
        assert_eq!(drops.load(SeqCst), 1);
    }
}

#[test]
fn deferred_unordered_branch_forwards_to_the_outer_task() {
    let ask = Ask::Top(TopAsk::AddTwig(1, 7, false));
    let mut d = super::priority::with_leaves(vec![(1, vec![Step::SettleBranch(ask, Level::Low)])]);
    let (count, w) = outer();
    let mut slot = OuterWake::new();
    assert!(d.with_deferred_wake(&mut slot).poll(w.clone()).is_pending());
    assert_eq!(count.0.load(SeqCst), 0);
    slot.notify();
    assert_eq!(count.0.load(SeqCst), 1);
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(notes().last().unwrap(), "call 1 sees twigs [7]");
}

#[test]
fn cancelled_and_replaced_branch_wakers_drop_after_unlock() {
    for replace in [false, true] {
        let mut d = super::priority::with_leaves(vec![(1, vec![Step::RetireBranch { replace }])]);
        let lock = Arc::new(Mutex::new(()));
        let wakes = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        BRANCH.set(Some(Waker::from(Arc::new(Probe {
            lock: lock.clone(),
            wakes: wakes.clone(),
            drops: drops.clone(),
        }))));
        let mut slot = OuterWake::new();
        {
            let _guard = lock.lock().unwrap();
            assert!(
                d.with_deferred_wake(&mut slot)
                    .poll(Waker::noop().clone())
                    .is_pending()
            );
            assert_eq!(drops.load(SeqCst), 0);
        }
        assert_eq!(notes(), ["call 1 #1"]);
        slot.notify();
        assert_eq!(wakes.load(SeqCst), 0);
        assert_eq!(drops.load(SeqCst), 1);
        assert_eq!(notes().len(), usize::from(replace));
        drop(HANDED_SETTLES.take());
    }
}

#[test]
fn deferred_branch_keeps_the_higher_priority_until_dispatch() {
    for (wake, settle) in [(Level::Low, Level::High), (Level::High, Level::Low)] {
        let ask = Ask::Leaf(1, 7);
        let mut d = super::priority::with_leaves(vec![
            (1, vec![Step::Hand(wake), Step::SettleBranch(ask, settle)]),
            (2, vec![Step::Hand(Level::Mid)]),
        ]);
        let (_, w) = outer();
        assert!(poll(&mut d, &w).is_pending());
        notes();
        let first = take_wakers(1).remove(0);
        first.wake_by_ref();
        let mut slot = OuterWake::new();
        assert!(d.with_deferred_wake(&mut slot).poll(w.clone()).is_pending());
        assert_eq!(notes(), ["call 1 #2", "leaf 1 asked 7"]);
        // A separate wake can cause an empty poll before dispatch.
        first.wake();
        assert!(d.with_deferred_wake(&mut slot).poll(w.clone()).is_pending());
        assert_eq!(core(&mut d).poll_work.items, 1);
        notes();
        take_wakers(2).remove(0).wake();
        slot.notify();
        assert!(poll(&mut d, &w).is_pending());
        assert_eq!(notes(), ["call 1 sees twigs []", "call 2 #2"]);
    }
}

#[test]
fn stopped_named_batches_do_not_enter_the_callback() {
    let mut tree = driver();
    let mut slot = OuterWake::new();
    let mut entry = tree.with_deferred_wake(&mut slot);
    assert_eq!(entry.with_named_operations(|_| 17), Ok(17));
    entry.end();
    assert_eq!(
        entry.with_named_operations::<()>(|_| panic!("ended")),
        Err(OperateError::Ended)
    );
}

#[cfg(feature = "std")]
#[test]
fn outer_dispatch_isolates_wakes_and_retirements_even_during_unwind() {
    struct Fail;
    impl Wake for Fail {
        fn wake(self: Arc<Self>) {
            panic!("first wake");
        }
    }
    struct Retired(Arc<AtomicUsize>);
    impl Wake for Retired {
        fn wake(self: Arc<Self>) {
            panic!("obsolete wake");
        }
    }
    impl Drop for Retired {
        fn drop(&mut self) {
            self.0.fetch_add(1, SeqCst);
            panic!("retired");
        }
    }

    for unwinding in [false, true] {
        let (count, waker) = outer();
        let retired = Arc::new(AtomicUsize::new(0));
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut slot = OuterWake::new();
            slot.branch(Waker::from(Arc::new(Fail)));
            slot.branch(waker.clone());
            for task in [Waker::from(Arc::new(Fail)), waker] {
                let mut tree = driver();
                let mut entry = tree.with_deferred_wake(&mut slot);
                assert!(entry.poll(task).is_pending());
                entry.end();
            }
            for _ in 0..2 {
                slot.retire_branch(Waker::from(Arc::new(Retired(retired.clone()))));
            }
            if unwinding {
                panic!("original");
            }
            slot.notify();
        }));
        let expected = if unwinding { "original" } else { "first wake" };
        assert_eq!(result.unwrap_err().downcast_ref::<&str>(), Some(&expected));
        assert_eq!(count.0.load(SeqCst), 2);
        assert_eq!(retired.load(SeqCst), 2);
    }
}
