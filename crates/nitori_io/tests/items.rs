//! Receiving and sending discrete items: what each poll consumes, how a
//! source ends, and what the owned send does with an item it cannot send.
#![feature(impl_trait_in_assoc_type)]
use core::{
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::{ReceiverAccess, call, family_receiver};
use nitori_io::{
    Value,
    calls::{self, SendError},
    prelude::*,
};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::Wake,
};

mod item_hosts;
use item_hosts::{Arrival, ClosedError, Endpoint, Priority, QueueSender};

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

#[derive(Default)]
struct Wakes(AtomicUsize);
impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

// Receiving.

#[test]
fn items_arrive_whole_with_their_metadata_and_the_end_repeats() {
    let mut endpoint = Endpoint::receiving(["ab", ""]);
    let first = endpoint.sync_receive_item_unpin().unwrap().unwrap();
    assert_eq!(&*first.value, "ab");
    assert_eq!(first.metadata, Arrival(vec![0]));
    let second = endpoint.sync_receive_item_unpin().unwrap().unwrap();
    assert_eq!((&*second.value, second.metadata), ("", Arrival(vec![1])));
    for _ in 0..2 {
        assert_eq!(endpoint.sync_receive_item_unpin(), Ok(None));
    }
}

#[test]
fn a_receive_that_waits_or_fails_consumes_no_item() {
    let mut endpoint = Endpoint::receiving(["ab"]);
    endpoint.pending = 1;
    {
        let mut dropped = pin!(endpoint.receive_item_unpin());
        assert!(poll_once(dropped.as_mut()).is_pending());
    }
    endpoint.closed = true;
    assert_eq!(endpoint.sync_receive_item_unpin(), Err(ClosedError));
    endpoint.closed = false;
    let item = endpoint.sync_receive_item_unpin().unwrap().unwrap();
    assert_eq!(&*item.value, "ab");
}

#[test]
fn a_receiver_keeps_the_waker_of_its_latest_wait_only() {
    let sender = QueueSender::default();
    let mut receiver = sender.receiver(0);
    let (first, second) = (Arc::new(Wakes::default()), Arc::new(Wakes::default()));
    for wakes in [&first, &second] {
        let waker = Waker::from(wakes.clone());
        let mut waiting = pin!(receiver.receive_item_unpin());
        let polled = waiting.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(polled.is_pending());
    }
    // Both waits were dropped; the waker of the second is still registered.
    assert_eq!(Arc::strong_count(&first), 1);
    assert_eq!(Arc::strong_count(&second), 2);
    // A poll that answers withdraws it, without an arrival to wake it.
    sender.push_quietly(7);
    assert!(receiver.sync_receive_item_unpin().unwrap().is_some());
    assert_eq!(Arc::strong_count(&second), 1);

    let waker = Waker::from(first.clone());
    {
        let mut waiting = pin!(receiver.receive_item_unpin());
        let polled = waiting.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(polled.is_pending());
    }
    drop(waker);
    assert_eq!(Arc::strong_count(&first), 2);
    drop(receiver);
    assert_eq!(Arc::strong_count(&first), 1);
}

#[test]
fn an_arrival_reaches_a_waiting_receiver_past_a_cancelled_one() {
    let sender = QueueSender::default();
    let (mut cancelled, mut waiting) = (sender.receiver(0), sender.receiver(1));
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    {
        let mut dropped = pin!(cancelled.receive_item_unpin());
        assert!(poll_once(dropped.as_mut()).is_pending());
    }
    let mut receive = pin!(waiting.receive_item_unpin());
    let mut cx = Context::from_waker(&waker);
    assert!(receive.as_mut().poll(&mut cx).is_pending());
    sender.push(7);
    assert_eq!(wakes.0.load(Ordering::Relaxed), 1);
    let received = Value {
        value: 7,
        metadata: (),
    };
    assert_eq!(
        receive.as_mut().poll(&mut cx),
        Poll::Ready(Ok(Some(received)))
    );
    sender.end();
    assert_eq!(cancelled.sync_receive_item_unpin(), Ok(None));
}

// Sending from a slot.

#[test]
fn an_accepted_item_leaves_the_slot_with_a_report() {
    let mut endpoint = Endpoint::new();
    let options = Priority(3);
    let mut slot = Some(Value {
        value: Box::from("ab"),
        metadata: &options,
    });
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Ok(Some(1)));
    assert!(slot.is_none());
    assert_eq!(endpoint.sent, [("ab".into(), 3)]);
}

#[test]
fn an_empty_request_reaches_the_host_and_reports_its_terminal_error() {
    let mut endpoint = Endpoint::new();
    let mut slot: Option<Value<Box<str>, &Priority>> = None;
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Ok(None));
    endpoint.closed = true;
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Err(ClosedError));
    assert_eq!((endpoint.polls, endpoint.empty_polls), (2, 2));
}

#[test]
fn a_send_that_waits_fails_or_accepts_nothing_leaves_the_item_in_the_slot() {
    let mut endpoint = Endpoint {
        pending: 1,
        ..Endpoint::new()
    };
    let options = Priority(3);
    let mut slot = Some(Value {
        value: Box::from("ab"),
        metadata: &options,
    });
    {
        let mut dropped = pin!(endpoint.send_item_unpin(&mut slot));
        assert!(poll_once(dropped.as_mut()).is_pending());
    }
    endpoint.closed = true;
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Err(ClosedError));
    endpoint.closed = false;
    endpoint.full = true;
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Ok(None));
    endpoint.full = false;
    assert_eq!(&*slot.as_ref().unwrap().value, "ab");
    assert_eq!(endpoint.sync_send_item_unpin(&mut slot), Ok(Some(1)));
}

// Sending an owned item.

#[test]
fn send_waits_and_returns_the_report() {
    let mut endpoint = Endpoint {
        pending: 1,
        ..Endpoint::new()
    };
    {
        let mut sending = pin!(endpoint.send_unpin(Box::from("ab"), Priority(5)));
        assert!(poll_once(sending.as_mut()).is_pending());
        assert!(matches!(poll_once(sending.as_mut()), Poll::Ready(Ok(1))));
    }
    assert_eq!(endpoint.sent, [("ab".into(), 5)]);
}

#[test]
fn each_item_type_of_a_sink_has_its_own_options_report_and_error() {
    let mut endpoint = Endpoint::new();
    assert_eq!(
        endpoint
            .sync_send_unpin(Box::from("ab"), Priority(1))
            .unwrap(),
        1
    );
    let () = endpoint.sync_send_unpin(7_u32, ()).unwrap();
    assert_eq!(endpoint.sent, [("ab".into(), 1), ("7".into(), 0)]);
}

#[test]
fn send_reports_a_sink_that_accepts_nothing_and_the_error_of_the_host() {
    let mut endpoint = Endpoint {
        full: true,
        ..Endpoint::new()
    };
    let refused = endpoint
        .sync_send_unpin(Box::from("ab"), Priority(0))
        .unwrap_err();
    assert!(matches!(refused, SendError::SendZero));
    assert_eq!(refused.host_error(), None);
    assert_eq!(refused.to_string(), "the sink accepted no item");
    endpoint.closed = true;
    let failed = endpoint
        .sync_send_unpin(Box::from("ab"), Priority(0))
        .unwrap_err();
    assert_eq!(failed.host_error(), Some(&ClosedError));
    let source = core::error::Error::source(&failed).unwrap();
    assert_eq!(source.to_string(), "the endpoint is closed");
}

/// Accepts reference-counted items, answering `Pending` first while `waits`.
struct Shares {
    waits: bool,
    taken: Vec<Rc<()>>,
}
family_receiver!(impl [] for Shares);
impl SendItem<Rc<()>, ()> for Shares {
    type Report = ();
    type Error = !;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        value: &mut Option<Value<Rc<()>, &()>>,
    ) -> Poll<Result<Option<()>, !>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if this.waits {
            return Poll::Pending;
        }
        Poll::Ready(Ok(value.take().map(|item| this.taken.push(item.value))))
    }
}

#[test]
fn dropping_a_waiting_send_drops_its_item() {
    let item = Rc::new(());
    let mut shares = Shares {
        waits: true,
        taken: Vec::new(),
    };
    {
        let mut sending = pin!(shares.send_unpin(item.clone(), ()));
        assert!(poll_once(sending.as_mut()).is_pending());
        assert_eq!(Rc::strong_count(&item), 2);
    }
    assert_eq!(Rc::strong_count(&item), 1);
    shares.waits = false;
    shares.sync_send_unpin(item.clone(), ()).unwrap();
    assert_eq!(Rc::strong_count(&item), 2);
}

/// Breaks the contract: it takes the item and then waits, or reports an item
/// it left behind.
enum Broken {
    TakesThenWaits,
    ReportsWithoutTaking,
}
family_receiver!(impl [] for Broken);
impl SendItem<u32, ()> for Broken {
    type Report = ();
    type Error = !;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        value: &mut Option<Value<u32, &()>>,
    ) -> Poll<Result<Option<()>, !>>
    where
        Self: 'v,
    {
        match host.get_pin_mut().get_mut() {
            Self::TakesThenWaits if value.take().is_some() => Poll::Pending,
            Self::TakesThenWaits => Poll::Ready(Ok(None)),
            Self::ReportsWithoutTaking => Poll::Ready(Ok(Some(()))),
        }
    }
}

#[test]
#[should_panic(expected = "the sink took an item it did not report")]
fn send_does_not_take_an_item_lost_by_the_sink_for_a_refused_one() {
    let mut broken = Broken::TakesThenWaits;
    let mut sending = pin!(broken.send_unpin(1, ()));
    assert!(poll_once(sending.as_mut()).is_pending());
    let _ = poll_once(sending.as_mut());
}

#[test]
#[should_panic(expected = "the sink reported an item it did not take")]
fn send_does_not_take_an_item_left_in_the_slot_for_an_accepted_one() {
    let _ = Broken::ReportsWithoutTaking.sync_send_unpin(1, ());
}

// Inside operations.

/// Send every item received back with `priority`, and return how many.
#[call(sync)]
async fn echo<F>(
    io: &mut impl ReceiverAccess<Family = F>,
    priority: u8,
) -> Result<usize, SendError<ClosedError>>
where
    F: ReceiveItem<Item = Box<str>, Error = ClosedError>
        + SendItem<Box<str>, Priority, Report = usize, Error = ClosedError>,
{
    let mut last = 0;
    while let Ok(Some(item)) = io.receive_item().await {
        io.send(item.value, Priority(priority)).await?;
        last = calls::send(io, Box::from("."), Priority(0)).await?;
    }
    Ok(last)
}

#[test]
fn an_operation_receives_and_sends_on_one_access() {
    let mut endpoint = Endpoint::receiving(["a", "b"]);
    assert_eq!(endpoint.sync_echo_unpin(4).unwrap(), 4);
    let sent = [("a", 4), (".", 0), ("b", 4), (".", 0)].map(|(item, p)| (item.into(), p));
    assert_eq!(endpoint.sent, sent);
}

#[test]
fn the_operations_are_send_on_a_borrowed_host_that_is_not_static() {
    fn send<T: Send>(value: T) -> T {
        value
    }
    let name = String::from("local");
    let mut endpoint = Endpoint::<&str> {
        ended: true,
        name: &name,
        ..Default::default()
    };
    let options = Priority(1);
    let mut slot = Some(Value {
        value: Box::from("a"),
        metadata: &options,
    });
    assert!(poll_once(pin!(send(endpoint.receive_item_unpin()))).is_ready());
    assert!(poll_once(pin!(send(endpoint.send_item_unpin(&mut slot)))).is_ready());
    assert!(poll_once(pin!(send(endpoint.send_unpin(Box::from("b"), Priority(2))))).is_ready());
    assert_eq!(endpoint.sent, [("a".into(), 1), ("b".into(), 2)]);
}

/// The generated struct `calls::send::Send` stays out of a glob import.
mod glob {
    use nitori_io::calls::*;

    pub fn requires_send<T: Send>(value: T) -> T {
        value
    }
    pub fn operation() -> send::Send<u32, ()> {
        send::Send::new(1, ())
    }
}

#[test]
fn a_glob_import_of_the_calls_leaves_the_marker_trait_send_alone() {
    let _ = glob::requires_send(glob::operation());
}
