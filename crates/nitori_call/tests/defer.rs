//! Integration tests for `nitori_call` (defer).

#![feature(impl_trait_in_assoc_type)]
mod support;

use nitori_call::{Call, CallPoll, Direct, DirectView, Lend, ReceiverAccess, call};
use std::{
    future::poll_fn,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::{Pin, pin},
    ptr,
    task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};
use support::WakeCount;

#[allow(unsafe_code)]
fn panic_on_clone() -> Waker {
    static TABLE: RawWakerVTable =
        RawWakerVTable::new(|_| panic!("branch clone"), |_| {}, |_| {}, |_| {});
    // SAFETY: all callbacks ignore the data, are thread safe and hold
    // no resources. Cloning unwinds without producing another waker.
    unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &TABLE)) }
}

#[call]
async fn ask_twice(io: &mut impl ReceiverAccess, branch: Waker) {
    poll_fn(|_| {
        let ask = |io: &mut _, waker: &Waker| {
            ReceiverAccess::poll_access(io, &mut Context::from_waker(waker), |_, _| Poll::Ready(()))
        };
        if ask(io, &branch).is_ready() {
            return Poll::Ready(());
        }
        assert!(ask(io, &branch).is_pending());
        let result = catch_unwind(AssertUnwindSafe(|| ask(io, &panic_on_clone())));
        assert!(result.is_err());
        Poll::Pending
    })
    .await
}

#[test]
fn catching_a_clone_panic_preserves_previously_deferred_branches() {
    let (wakes, branch) = WakeCount::new();
    let mut call = pin!(Call::<Direct<()>, _>::new(AskTwice::new(branch)));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        call.as_mut().poll_return_with(None, &mut cx),
        CallPoll::NeedsView
    );
    assert_eq!(wakes.get(), 0);
    let mut value = ();
    let view = pin!(DirectView(Pin::new(&mut value)));
    assert_eq!(
        call.as_mut()
            .poll_return_with(Some(Lend::Fixed(view)), &mut cx),
        CallPoll::Ready(())
    );
    assert_eq!(wakes.get(), 1);
}

#[call]
async fn ask_in_branch(io: &mut impl ReceiverAccess, branch: Waker) {
    poll_fn(|_| io.poll_access(&mut Context::from_waker(&branch), |_, _| Poll::Ready(()))).await
}

#[test]
fn a_panic_registering_the_outer_waker_poisons_the_call() {
    let (_, branch) = WakeCount::new();
    let mut call = pin!(Call::<Direct<()>, _>::new(AskInBranch::new(branch)));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        call.as_mut().poll_return_with(None, &mut cx),
        CallPoll::NeedsView
    );

    let failed = catch_unwind(AssertUnwindSafe(|| {
        call.as_mut()
            .poll_with(None, &mut Context::from_waker(&panic_on_clone()))
    }));
    assert_eq!(
        failed.unwrap_err().downcast_ref::<&str>(),
        Some(&"branch clone")
    );
    let again = catch_unwind(AssertUnwindSafe(|| {
        call.as_mut().poll_return_with(None, &mut cx)
    }));
    assert_eq!(
        again.unwrap_err().downcast_ref::<&str>(),
        Some(&"call polled after a panic")
    );
}
