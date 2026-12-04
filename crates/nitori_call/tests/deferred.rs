//! What a slot puts off until it is lent a view: run on the next view, and
//! by the executors that drop an unfinished call.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{
    CallPoll, Direct, DirectView, Lend, LentCall, LentSlot, Receiver, ReceiverAccess,
    ReceiverFamily, ReceiverSlot, ViewLoan, ViewOperation, call, direct_receiver,
};
use std::{
    future::{Future, pending},
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// A receiver that counts the marks it is given through a view.
#[derive(Debug, Default)]
struct Marked {
    marks: usize,
}
direct_receiver!(impl [] for Marked);

/// Gives the viewed receiver a mark.
#[derive(Default)]
struct Mark;
impl ViewOperation<Direct<Marked>> for Mark {
    type Output = ();
    fn run<'v>(self, view: Pin<&mut DirectView<'v, Marked>>)
    where
        Direct<Marked>: 'v,
    {
        view.get_mut().0.as_mut().get_mut().marks += 1;
    }
}

/// An access that marks its receiver now, or once it is lent a view. Not a
/// subtrait of `ReceiverAccess`, which as a bound beside it would hide the
/// family of a call's slot.
trait MarkAccess {
    fn mark(&mut self);
}
impl MarkAccess for ReceiverSlot<'_, Direct<Marked>> {
    fn mark(&mut self) {
        self.run_or_defer::<Mark>();
    }
}
impl MarkAccess for LentSlot<'_, Direct<Marked>> {
    fn mark(&mut self) {
        self.run_or_defer::<Mark>();
    }
}
impl<A: MarkAccess + ?Sized> MarkAccess for &mut A {
    fn mark(&mut self) {
        (**self).mark();
    }
}

/// Marks its access when dropped.
struct MarkOnDrop<'a, A: MarkAccess>(&'a mut A);
impl<A: MarkAccess> Drop for MarkOnDrop<'_, A> {
    fn drop(&mut self) {
        self.0.mark();
    }
}

/// Marks the access if `first`, then waits forever, marking it once more
/// when dropped.
#[call]
async fn wait<F: ReceiverFamily>(
    io: &mut (impl ReceiverAccess<Family = F> + MarkAccess),
    first: bool,
) {
    if first {
        io.mark();
    }
    let _mark = MarkOnDrop(io);
    pending::<()>().await;
}

#[test]
fn a_bound_call_dropped_between_polls_delivers_what_its_operation_put_off() {
    let mut marked = Marked::default();
    {
        let mut call = pin!(marked.wait_unpin(false));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(marked.marks, 1);
}

#[test]
fn a_slot_lent_a_view_runs_at_once() {
    let mut marked = Marked::default();
    {
        let mut call = pin!(marked.wait_unpin(true));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(marked.marks, 2);
}

#[test]
fn a_call_dropped_before_it_starts_has_nothing_to_deliver() {
    let mut marked = Marked::default();
    drop(marked.wait_unpin(false));
    assert_eq!(marked.marks, 0);
}

#[test]
fn a_lock_executor_dropped_between_polls_delivers_on_a_view_it_acquires() {
    let lock = std::sync::Mutex::new(Marked::default());
    {
        let mut call = pin!((&lock).wait_unpin(false));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(lock.lock().unwrap().marks, 1);
}

#[test]
fn a_lent_call_abandoned_with_views_delivers_on_them() {
    let mut marked = Marked::default();
    let mut call = pin!(LentCall::<Direct<Marked>, _>::new(Wait::new(false)));
    {
        let mut view = pin!(Pin::new(&mut marked).view());
        let poll = call
            .as_mut()
            .poll_with_views(view.as_mut(), &mut Context::from_waker(Waker::noop()));
        assert!(poll.is_pending());
    }
    {
        let mut view = pin!(Pin::new(&mut marked).view());
        call.as_mut().abandon_with_views(view.as_mut());
    }
    assert!(call.is_terminated());
    assert_eq!(marked.marks, 1);
}

#[test]
fn a_call_delivers_what_was_put_off_on_its_next_view() {
    let mut marked = Marked::default();
    let mut call = pin!(nitori_call::Call::<Direct<Marked>, _>::new(Wait::new(
        false
    )));
    let mut cx = Context::from_waker(Waker::noop());
    {
        let mut view = pin!(Pin::new(&mut marked).view());
        let poll = call
            .as_mut()
            .poll_with(Some(Lend::Fixed(view.as_mut())), &mut cx);
        assert!(matches!(poll, CallPoll::Pending));
    }
    call.as_mut().abandon();
    assert!(call.views_deferred());
    {
        let mut view = pin!(Pin::new(&mut marked).view());
        call.as_mut()
            .deliver_deferred(Some(Lend::Fixed(ViewLoan::new(view.as_mut()))));
    }
    assert!(!call.views_deferred());
    assert_eq!(marked.marks, 1);
}

/// Marks the access.
#[call(sync)]
async fn mark_now<A: ReceiverAccess<Family = F> + MarkAccess, F: ReceiverFamily>(io: &mut A) {
    io.mark();
}

/// Marks the access twice, through the method of another operation.
#[call(sync)]
async fn mark_twice<F: ReceiverFamily>(io: &mut (impl ReceiverAccess<Family = F> + MarkAccess)) {
    io.mark_now().await;
    io.mark_now().await;
}

#[test]
fn operations_bound_by_another_trait_run_on_accesses_and_executors() {
    let mut marked = Marked::default();
    marked.sync_mark_twice_unpin();
    assert_eq!(marked.marks, 2);
}

/// Gives up the view, then marks the access and returns: the mark is put
/// off in a poll without a view.
#[call(sync)]
async fn mark_after_release<F: ReceiverFamily>(
    io: &mut (impl ReceiverAccess<Family = F> + MarkAccess),
) {
    io.release_view().await;
    io.mark();
}

#[test]
fn an_operation_that_returns_after_putting_off_waits_for_a_view() {
    let lock = std::sync::Mutex::new(Marked::default());
    (&lock).sync_mark_after_release_unpin();
    assert_eq!(lock.lock().unwrap().marks, 1);
}

#[test]
fn a_call_runs_what_was_put_off_at_the_end_of_its_next_lent_poll() {
    let mut marked = Marked::default();
    let mut call = pin!(nitori_call::Call::<Direct<Marked>, _>::new(
        MarkAfterRelease::new()
    ));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(
        call.as_mut().poll_with(None, &mut cx),
        CallPoll::NeedsView
    ));
    assert!(!call.is_terminated());
    let mut view = pin!(Pin::new(&mut marked).view());
    let poll = call
        .as_mut()
        .poll_with(Some(Lend::Fixed(view.as_mut())), &mut cx);
    assert!(matches!(
        poll,
        CallPoll::Ready(core::ops::ControlFlow::Break(()))
    ));
    assert_eq!(marked.marks, 1);
}
