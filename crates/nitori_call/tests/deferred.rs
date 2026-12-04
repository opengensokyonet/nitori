//! What a slot puts off until it is lent a view: run on the next view, and
//! by the executors that drop an unfinished call.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{
    CallExecutor, CallPoll, Constructed, Direct, DirectView, Emitter, Guarded, Lend, LentCall,
    LentSlot, LockAcquisition, Operation, Receiver, ReceiverAccess, ReceiverFamily, ReceiverSlot,
    Receivers, Start, ViewLoan, ViewOperation, call, direct_receiver, drive, drive_composed,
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

/// Waits forever, marking both accesses when dropped: two slots put
/// something off. Written by hand, as an operation on several accesses
/// bounds each only by its family.
struct WaitOnBoth;
impl<R: Receivers> Operation<R> for WaitOnBoth {
    type Output = ();
    type Yield = !;
}
impl<'s, A, B> Start<'s, (A, B)> for WaitOnBoth
where
    A: ReceiverAccess<Family = Direct<Marked>> + MarkAccess + 's,
    B: ReceiverAccess<Family = Direct<Marked>> + MarkAccess + 's,
{
    type Fut = impl Future<Output = ()>;
    fn start(self, (mut first, mut second): (A, B), _: Emitter<'s, !>) -> Self::Fut {
        async move {
            let _first = MarkOnDrop(&mut first);
            let _second = MarkOnDrop(&mut second);
            pending::<()>().await;
        }
    }
}

type Both = (Direct<Marked>, Direct<Marked>);

#[test]
fn a_call_over_two_receivers_delivers_to_the_slots_it_is_lent_views_of() {
    let (mut first, mut second) = (Marked::default(), Marked::default());
    let mut call = pin!(nitori_call::Call::<Both, _>::new(WaitOnBoth));
    let mut cx = Context::from_waker(Waker::noop());
    {
        let (mut first, mut second) = (
            pin!(Pin::new(&mut first).view()),
            pin!(Pin::new(&mut second).view()),
        );
        let poll = call.as_mut().poll_with_views(
            (
                Some(Lend::Fixed(ViewLoan::new(first.as_mut()))),
                Some(Lend::Fixed(ViewLoan::new(second.as_mut()))),
            ),
            &mut cx,
        );
        assert!(matches!(poll, CallPoll::Pending));
    }
    call.as_mut().abandon();
    assert_eq!(call.views_deferred(), (true, true));
    // A view of the first receiver only: its slot delivers, the other waits.
    {
        let mut view = pin!(Pin::new(&mut first).view());
        call.as_mut()
            .deliver_deferred((Some(Lend::Fixed(ViewLoan::new(view.as_mut()))), None));
    }
    assert_eq!(call.views_deferred(), (false, true));
    assert_eq!((first.marks, second.marks), (1, 0));
    // Delivering again to the first slot has nothing left to run.
    {
        let mut view = pin!(Pin::new(&mut first).view());
        call.as_mut()
            .deliver_deferred((Some(Lend::Fixed(ViewLoan::new(view.as_mut()))), None));
    }
    assert_eq!((first.marks, second.marks), (1, 0));
    // The view of the second receiver: the rest.
    {
        let mut view = pin!(Pin::new(&mut second).view());
        call.as_mut()
            .deliver_deferred((None, Some(Lend::Fixed(ViewLoan::new(view.as_mut())))));
    }
    assert_eq!(call.views_deferred(), (false, false));
    assert_eq!((first.marks, second.marks), (1, 1));
}

#[test]
fn a_call_over_two_receivers_delivers_nothing_without_views() {
    let (first, second) = (Marked::default(), Marked::default());
    let mut call = pin!(nitori_call::Call::<Both, _>::new(WaitOnBoth));
    call.as_mut().abandon();
    // Never started: the operation held no access.
    assert_eq!(call.views_deferred(), (false, false));
    call.as_mut().deliver_deferred((None, None));
    assert_eq!((first.marks, second.marks), (0, 0));
}

#[test]
fn a_tuple_executor_dropped_between_polls_delivers_to_every_receiver() {
    let mut hosts = pin!((Marked::default(), Marked::default()));
    {
        let mut call = pin!(hosts.as_mut().execute(WaitOnBoth));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!((hosts.0.marks, hosts.1.marks), (1, 1));
}

#[test]
fn a_drive_over_one_constructed_receiver_dropped_between_polls_delivers() {
    let mut marked = Marked::default();
    {
        let mut call = pin!(drive(
            Constructed::new(Pin::new(&mut marked)),
            Wait::new(false)
        ));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(marked.marks, 1);
}

/// Constructed views are held without being acquired: a drive over them
/// alone still delivers.
#[test]
fn a_drive_over_constructed_receivers_dropped_between_polls_delivers_to_each() {
    let (mut first, mut second) = (Marked::default(), Marked::default());
    {
        let mut call = pin!(drive(
            (
                Constructed::new(Pin::new(&mut first)),
                Constructed::new(Pin::new(&mut second))
            ),
            WaitOnBoth
        ));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!((first.marks, second.marks), (1, 1));
}

#[test]
fn two_locks_dropped_between_polls_deliver_on_each() {
    let locks = (
        std::sync::Mutex::new(Marked::default()),
        std::sync::Mutex::new(Marked::default()),
    );
    {
        let mut call = pin!(drive_composed(
            (
                LockAcquisition::new(&locks.0),
                LockAcquisition::new(&locks.1)
            ),
            (Guarded, Guarded),
            WaitOnBoth,
        ));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(
        (locks.0.lock().unwrap().marks, locks.1.lock().unwrap().marks),
        (1, 1)
    );
}
