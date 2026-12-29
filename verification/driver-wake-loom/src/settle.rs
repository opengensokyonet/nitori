//! A loan ends on the driver thread while its wait is on another thread.
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Waker},
};

use loom::{
    sync::atomic::{
        AtomicBool,
        Ordering::{AcqRel, Relaxed, SeqCst},
    },
    thread,
};

use crate::{
    host::{CallHost, HostedCall, Settle},
    task,
    wake::{CallWaker, NodeHead},
};

fn call_waker() -> CallWaker {
    CallWaker::new(Arc::default(), Arc::new(NodeHead::new(0)), 1)
}

fn call() -> HostedCall<u8> {
    HostedCall::new(0, Arc::new(call_waker()))
}

fn poll(wait: &mut Settle, waker: &Waker) -> Poll<()> {
    Pin::new(wait).poll(&mut Context::from_waker(waker))
}

fn finish(host: &mut CallHost<u8>) -> Option<u8> {
    host.take_settles(true).unwrap().finish(Some(host), None)
}

/// The poll either sees completion or leaves the last branch due a poll.
/// In both cases the slot must let go of the waker.
fn poll_during_finish(host: &mut CallHost<u8>, mut wait: Settle) {
    let branch = task();
    let waker = Waker::from(branch.clone());
    let handled = Arc::new(AtomicBool::new(false));
    let request = handled.clone();
    let poller = thread::spawn(move || {
        let result = poll(&mut wait, &waker);
        if result.is_ready() {
            assert!(
                request.load(Relaxed),
                "ready before the request was handled"
            );
        }
        (wait, result)
    });
    handled.store(true, Relaxed);
    let priority = finish(host);
    let (mut wait, result) = poller.join().unwrap();
    assert_eq!(Arc::strong_count(&branch), 1, "branch waker retained");
    if result.is_pending() {
        assert!(branch.woken.load(SeqCst), "branch wake lost");
        assert_eq!(priority, Some(2));
        assert!(poll(&mut wait, &Waker::from(branch)).is_ready());
    }
}

#[test]
fn a_wait_moves_to_another_thread_before_its_first_poll() {
    for inline_in_use in [false, true] {
        loom::model(move || {
            let mut host = call().host;
            let _held = inline_in_use.then(|| host.state().settle(1));
            let wait = host.state().settle(2);
            poll_during_finish(&mut host, wait);
        });
    }
}

#[test]
fn a_direct_wait_moves_to_a_branch_as_the_loan_ends() {
    loom::model(|| {
        let HostedCall { mut host, waker } = call();
        let mut wait = host.state().settle(2);
        assert!(poll(&mut wait, &waker).is_pending());
        poll_during_finish(&mut host, wait);
    });
}

#[test]
fn a_branch_changes_its_waker_as_the_loan_ends() {
    loom::model(|| {
        let mut host = call().host;
        let mut wait = host.state().settle(2);
        let first = task();
        assert!(poll(&mut wait, &Waker::from(first.clone())).is_pending());
        poll_during_finish(&mut host, wait);
        assert_eq!(Arc::strong_count(&first), 1, "first waker retained");
    });
}

#[test]
fn dropping_a_wait_races_completion_and_the_claim_for_the_next_loan() {
    for polled in [false, true] {
        loom::model(move || {
            let mut host = call().host;
            let mut previous = host.state().settle(3);
            let old = task();
            if polled {
                assert!(poll(&mut previous, &Waker::from(old.clone())).is_pending());
            }
            let cancelling = thread::spawn(move || drop(previous));
            let priority = finish(&mut host);
            if !polled {
                assert_eq!(priority, None);
            }

            let mut next = host.state().settle(1);
            let branch = task();
            assert!(poll(&mut next, &Waker::from(branch.clone())).is_pending());
            assert!(!branch.woken.load(SeqCst));
            assert_eq!(finish(&mut host), Some(1));
            cancelling.join().unwrap();
            assert!(branch.woken.load(SeqCst));
            assert_eq!(Arc::strong_count(&old), 1);
            assert_eq!(Arc::strong_count(&branch), 1);
            assert!(poll(&mut next, &Waker::from(branch)).is_ready());
        });
    }
}

#[test]
fn a_panic_cloning_the_branch_waker_affects_only_that_wait() {
    loom::model(|| {
        // An Arc-backed Waker always clones by incrementing its count.
        // Supply the panicking clone at the model's actual clone site.
        let mut call = call_waker();
        call.settle.branch.clone_waker = |_| panic!("cloning the branch waker");
        let mut host = HostedCall::new(0, Arc::new(call)).host;
        let mut wait = host.state().settle(1);
        let result = catch_unwind(AssertUnwindSafe(|| poll(&mut wait, Waker::noop())));
        assert!(result.is_err());

        let branch = task();
        let waker = Waker::from(branch.clone());
        assert!(poll(&mut wait, &waker).is_pending());
        assert!(branch.woken.swap(false, AcqRel));
        assert_eq!(finish(&mut host), Some(1));
        assert!(poll(&mut wait, &waker).is_ready());
        assert!(!branch.woken.load(SeqCst));
        drop(wait);

        let mut next = host.state().settle(2);
        assert!(poll(&mut next, &waker).is_pending());
        assert!(!branch.woken.load(SeqCst));
        assert_eq!(finish(&mut host), Some(2));
        assert!(branch.woken.load(SeqCst));
        assert!(poll(&mut next, &waker).is_ready());
    });
}
