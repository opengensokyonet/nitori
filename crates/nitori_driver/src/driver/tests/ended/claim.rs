//! A nested claim publishes state immediately and releases effects after unlock.

use super::std::sync::Mutex;
use alloc::{sync::Arc, task::Wake, vec};
use core::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicUsize, Ordering::SeqCst},
    task::Waker,
};
use nitori_sync::MutState;

use super::{
    Ask, LEAF_DROPS, Level, QD, Step, TREE_DROPS, TREE_ENDS, Top, TopAsk, TopDrop, ask, grown,
    notes, outer,
};
use crate::{
    call::CompositionResponder,
    capability::Capability,
    driver::{AuthorizeToken, AuthorizedCapability, AuthorizedProof, OperateError},
    host::{Deferred, DriverHost, DriverLifecycle, Termination},
    need::{Cap, Pos, Ref, View},
    structure::KeyAddress,
};

struct Counted<'a, S> {
    state: S,
    borrows: &'a Cell<usize>,
}

impl<S: MutState> MutState for Counted<'_, S> {
    type State = S::State;

    fn with_mut<R>(&mut self, op: impl FnOnce(&mut Self::State) -> R) -> R {
        self.borrows.set(self.borrows.get() + 1);
        self.state.with_mut(op)
    }
}

struct UnusedTask(Arc<AtomicUsize>);

impl Wake for UnusedTask {
    fn wake(self: Arc<Self>) {
        panic!("a stopped host must discard the task");
    }
}

impl Drop for UnusedTask {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

#[test]
fn one_claim_borrow_updates_polls_and_observes_completion() {
    let mut tree = grown();
    let ends = vec![Step::Ask(vec![Ask::Top(TopAsk::EndSelf)])];
    ask(&mut tree, [TopAsk::Add(2, ends, Level::Low)]);
    let protocol = Protocol {
        waiter: None,
        terminations: 0,
    };
    let state = RefCell::new(DriverHost::new(tree, protocol));
    let borrows = Cell::new(0);
    let slot = Mutex::new(
        DriverHost::claim(Counted {
            state: &state,
            borrows: &borrows,
        })
        .unwrap(),
    );
    let (updated, wake) = outer();
    let (_, task) = outer();
    let drops = Arc::new(AtomicUsize::new(0));
    let late = Waker::from(Arc::new(UnusedTask(drops.clone())));
    let mut deferred = Deferred::new();
    {
        let mut claim = slot.lock().unwrap();
        let before = borrows.get();
        let reason = claim.transact_claim_deferred(&mut deferred, |tx| {
            tx.update(|protocol, _| protocol.waiter = Some(wake));
            assert_eq!(tx.host().termination(), None);
            assert!(tx.poll_with(task, &mut CompositionResponder).is_ready());
            let reason = tx.host().termination();
            assert!(tx.poll_with(late, &mut CompositionResponder).is_ready());
            assert_eq!(drops.load(SeqCst), 0);
            reason
        });
        assert_eq!(borrows.get(), before + 1);
        assert_eq!(reason, Some(Termination::Completed));
        assert_eq!(drops.load(SeqCst), 0);
    }
    assert_eq!(updated.0.load(SeqCst), 0);
    assert_eq!(drops.load(SeqCst), 0);
    deferred.release();
    assert_eq!(updated.0.load(SeqCst), 1);
    assert_eq!(drops.load(SeqCst), 1);
}

struct ReadTop<const PANIC: bool>;

impl<const PANIC: bool> Capability for ReadTop<PANIC> {
    type Needs = Ref<TopDrop>;
    type Object<'t, P: Pos> = &'t TopDrop;

    fn assemble<'t, P: Pos>(view: View<'t, Self::Needs, P>) -> Self::Object<'t, P> {
        view
    }
}

static PROOFS: AtomicUsize = AtomicUsize::new(0);

impl<const PANIC: bool> AuthorizedCapability for ReadTop<PANIC> {
    fn proof(_: AuthorizeToken<Self>) {
        assert!(!PANIC, "capability proof failed");
        PROOFS.fetch_add(1, SeqCst);
    }
}

#[test]
fn a_panicking_proof_never_borrows_or_stops_the_host() {
    use super::{AssertUnwindSafe, catch_unwind};

    let state = RefCell::new(DriverHost::new(grown(), ()));
    let borrows = Cell::new(0);
    let mut claim = DriverHost::claim(Counted {
        state: &state,
        borrows: &borrows,
    })
    .unwrap();
    let before = borrows.get();
    let result = catch_unwind(AssertUnwindSafe(|| {
        let proof = AuthorizedProof::<Cap<ReadTop<true>>>::new(());
        claim.transact_claim(|tx| tx.lend_checked(&KeyAddress::here(), proof, |_| ()))
    }));
    assert!(result.is_err());
    assert_eq!(borrows.get(), before);
    claim.transact(|tx| assert_eq!(tx.host().termination(), None));
    assert_eq!(
        DriverHost::lend_public::<Top, Ref<TopDrop>, _>(&state, &KeyAddress::here(), |top| {
            top.ends_at_once
        }),
        Ok(Some(false))
    );
}

#[test]
fn checked_loans_authorize_once_before_each_live_or_stopped_entry() {
    type Read = Cap<ReadTop<false>>;
    let state = RefCell::new(DriverHost::new(grown(), ()));
    let mut claim = DriverHost::claim(&state).unwrap();
    let at = KeyAddress::<Top, Top>::here();
    let proof = AuthorizedProof::<Read>::new(());
    assert_eq!(PROOFS.load(SeqCst), 1);
    let live = claim.transact_claim(|tx| tx.lend_checked(&at, proof, |top| top.ends_at_once));
    assert_eq!(live, Ok(Some(false)));
    assert_eq!(PROOFS.load(SeqCst), 1);

    let public = AuthorizedProof::<Read>::public();
    assert_eq!(PROOFS.load(SeqCst), 2);
    let live = claim.transact(|tx| tx.lend_checked(&at, public, |top| top.ends_at_once));
    assert_eq!(live, Ok(Some(false)));
    assert_eq!(PROOFS.load(SeqCst), 2);

    DriverHost::end(&state);
    let proof = AuthorizedProof::<Read>::new(());
    assert_eq!(PROOFS.load(SeqCst), 3);
    let ended = DriverHost::transact(&state, |tx| tx.lend_checked(&at, proof, |_| ()));
    assert_eq!(ended, Err(OperateError::Ended));
    assert_eq!(PROOFS.load(SeqCst), 3);

    assert_eq!(
        DriverHost::lend_authorized::<Top, Read, _>(&state, &at, (), |_| ()),
        Err(OperateError::Ended)
    );
    assert_eq!(PROOFS.load(SeqCst), 4);
}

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
fn stop_inside_a_claim_transaction_defers_the_tree_and_notifications() {
    let (waiter, wake) = outer();
    let protocol = Protocol {
        waiter: Some(wake),
        terminations: 0,
    };
    let state = RefCell::new(DriverHost::new(grown(), protocol));
    let slot = Mutex::new(DriverHost::claim(&state).unwrap());
    let (count, task) = outer();
    let mut deferred = Deferred::new();
    {
        let mut claim = slot.lock().unwrap();
        claim.transact_claim_deferred(&mut deferred, |tx| {
            assert!(tx.poll(task).is_pending());
            tx.stop(Termination::Ended);
            assert_eq!(tx.host().termination(), Some(Termination::Ended));
            assert_eq!(tx.host().lifecycle().terminations, 1);
            assert_eq!(notes(), TREE_ENDS);
            assert_eq!(count.0.load(SeqCst), 0);
            assert_eq!(waiter.0.load(SeqCst), 0);
        });
    }
    assert!(notes().is_empty());
    assert_eq!(count.0.load(SeqCst), 0);
    assert_eq!(waiter.0.load(SeqCst), 0);
    deferred.release();
    assert_eq!(notes(), TREE_DROPS);
    assert_eq!(count.0.load(SeqCst), 1);
    assert_eq!(waiter.0.load(SeqCst), 1);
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
