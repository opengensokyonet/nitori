//! A nested claim publishes state immediately and releases effects after unlock.

use super::std::sync::Mutex;
use alloc::{sync::Arc, vec};
use core::{cell::RefCell, sync::atomic::Ordering::SeqCst, task::Waker};

use super::{
    Ask, LEAF_DROPS, Level, QD, Step, TREE_DROPS, TREE_ENDS, TopAsk, ask, grown, notes, outer,
};
use crate::{
    call::CompositionResponder,
    host::{Deferred, DriverHost, DriverLifecycle, Termination},
};

#[test]
fn both_claim_polls_defer_ended_nodes_and_the_follow_up_wake() {
    for custom in [false, true] {
        let mut tree = grown();
        let ends = vec![Step::Ask(vec![Ask::Top(TopAsk::End(1, 7))])];
        ask(&mut tree, [TopAsk::Add(2, ends, Level::Low)]);
        notes();
        let state = RefCell::new(DriverHost::new(tree, ()));
        let slot = Mutex::new(DriverHost::claim(&state).unwrap());
        let (count, task) = outer();
        let mut deferred = Deferred::new();
        {
            let mut claim = slot.lock().unwrap();
            let poll = if custom {
                claim.poll_with_deferred(task, &mut CompositionResponder, &mut deferred)
            } else {
                claim.poll_deferred(task, &mut deferred)
            };
            assert!(poll.is_pending());
            assert_eq!(
                notes(),
                [
                    "call 2 #1",
                    "top End(1, 7)",
                    "end twig 10 Above",
                    "end twig 11 Above",
                    "end 1 Reason(7)",
                ]
            );
            assert_eq!(count.0.load(SeqCst), 0);
        }
        assert!(notes().is_empty());
        assert_eq!(count.0.load(SeqCst), 0);
        deferred.release();
        assert_eq!(notes(), LEAF_DROPS);
        assert_eq!(count.0.load(SeqCst), 1);
    }
}

struct Protocol {
    waiter: Option<Waker>,
    terminations: usize,
}

impl DriverLifecycle<QD> for Protocol {
    fn terminated(&mut self, _: Termination, deferred: &mut Deferred<'_, QD>) {
        self.terminations += 1;
        deferred.wakes().wake(self.waiter.take().unwrap());
    }
}

#[test]
fn stop_detaches_the_tree_and_releases_each_notification_once() {
    let (waiter, wake) = outer();
    let protocol = Protocol {
        waiter: Some(wake),
        terminations: 0,
    };
    let state = RefCell::new(DriverHost::new(grown(), protocol));
    let slot = Mutex::new(DriverHost::claim(&state).unwrap());
    let (count, task) = outer();
    let (unused, late) = outer();
    let mut deferred = Deferred::new();
    {
        let mut claim = slot.lock().unwrap();
        assert!(claim.poll_deferred(task, &mut deferred).is_pending());
        claim.stop_deferred(Termination::Ended, &mut deferred);
        let reason = claim.transact_deferred(&mut deferred, |tx| tx.host().termination());
        assert_eq!(reason, Some(Termination::Ended));
        assert!(claim.poll_deferred(late, &mut deferred).is_ready());
        assert_eq!(notes(), TREE_ENDS);
        assert_eq!(count.0.load(SeqCst), 0);
        assert_eq!(waiter.0.load(SeqCst), 0);
        assert_eq!(Arc::strong_count(&unused), 2);
    }
    assert!(notes().is_empty());
    assert_eq!(count.0.load(SeqCst), 0);
    assert_eq!(waiter.0.load(SeqCst), 0);
    deferred.release();
    assert_eq!(notes(), TREE_DROPS);
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(waiter.0.load(SeqCst), 1);
    assert_eq!(unused.0.load(SeqCst), 0);
    assert_eq!(Arc::strong_count(&unused), 1);
    assert_eq!(Arc::strong_count(&count), 1);

    drop(slot.into_inner().unwrap());
    assert!(notes().is_empty());
    assert_eq!(state.borrow().lifecycle().terminations, 1);
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(waiter.0.load(SeqCst), 1);
}

#[cfg(feature = "std")]
#[test]
fn a_poll_unwinds_through_the_host_but_leaves_the_tree_in_the_batch() {
    use super::{AssertUnwindSafe, catch_unwind, driver};

    let mut tree = driver(false);
    ask(&mut tree, [TopAsk::Add(2, vec![Step::Panic], Level::Low)]);
    notes();
    let state = Mutex::new(DriverHost::new(tree, ()));
    let slot = Mutex::new(DriverHost::claim(&state).unwrap());
    let (count, task) = outer();
    let mut deferred = Deferred::new();
    {
        let mut claim = slot.lock().unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            claim.poll_with_deferred(task, &mut CompositionResponder, &mut deferred)
        }));
        assert!(result.is_err());
        assert!(state.is_poisoned());
        assert_eq!(
            DriverHost::inspect(&state, |host| host.termination()),
            Some(Termination::Panicked)
        );
        assert_eq!(notes(), ["call 2 #1"]);
        assert_eq!(count.0.load(SeqCst), 0);
    }
    deferred.release();
    let mut drops = notes();
    drops.sort_unstable();
    assert_eq!(drops, ["drop args", "drop leaf 2", "drop top"]);
    assert_eq!(count.0.load(SeqCst), 1);
    drop(slot.into_inner().unwrap());
    assert!(notes().is_empty());
    assert_eq!(count.0.load(SeqCst), 1);
}
