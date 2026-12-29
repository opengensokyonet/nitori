#![feature(impl_trait_in_assoc_type)]
mod support;

use nitori_call::{Call, CallPoll, Direct, DirectView, Lend, ReceiverAccess, call};
use std::{
    future::poll_fn,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::{Pin, pin},
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};
use support::WakeCount;

#[call]
async fn ask_in_branches(io: &mut impl ReceiverAccess, branches: Vec<Waker>) {
    poll_fn(|_| {
        for branch in &branches {
            if io
                .poll_access(&mut Context::from_waker(branch), |_, _| Poll::Ready(()))
                .is_ready()
            {
                return Poll::Ready(());
            }
        }
        Poll::Pending
    })
    .await
}

#[test]
fn a_panicking_branch_does_not_skip_the_next_wake() {
    struct Panics;
    impl Wake for Panics {
        fn wake(self: Arc<Self>) {
            panic!("branch wake");
        }
    }
    let (count, next) = WakeCount::new();
    let mut call = pin!(Call::<Direct<()>, _>::new(AskInBranches::new(vec![
        Waker::from(Arc::new(Panics)),
        next
    ])));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        call.as_mut().poll_return_with(None, &mut cx),
        CallPoll::NeedsView
    );
    assert_eq!(count.get(), 0);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut value = ();
        let view = pin!(DirectView(Pin::new(&mut value)));
        call.as_mut()
            .poll_return_with(Some(Lend::Fixed(view)), &mut cx)
    }));
    assert!(result.is_err());
    assert_eq!(count.get(), 1);
}

#[test]
fn the_lock_is_free_while_replaying_even_on_unwind() {
    use std::sync::Mutex;
    struct Probe(Arc<Mutex<Vec<u8>>>, bool);
    impl Wake for Probe {
        fn wake(self: Arc<Self>) {
            self.0.try_lock().expect("branch woke under lock").push(1);
            assert!(!self.1, "branch panic");
        }
    }
    for panics in [false, true] {
        let lock = Arc::new(Mutex::new(Vec::new()));
        let branches = vec![
            Waker::from(Arc::new(Probe(lock.clone(), panics))),
            Waker::from(Arc::new(Probe(lock.clone(), false))),
        ];
        let mut host = &*lock;
        let mut operation = pin!(host.ask_in_branches_unpin(branches));
        let result = catch_unwind(AssertUnwindSafe(|| support::poll_once(operation.as_mut())));
        if panics {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), Poll::Ready(()));
        }
        assert_eq!(*lock.try_lock().unwrap(), [1, 1]);
    }
}
