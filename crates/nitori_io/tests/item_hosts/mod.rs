//! Hosts that receive and send items, for the tests of the item capabilities.
#![allow(dead_code)]
use core::{
    pin::Pin,
    task::{Context, Poll, Waker},
};
use nitori_call::family_receiver;
use nitori_io::{Combine, ReceiveItem, SendItem, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

/// The order items arrived in: a metadata whose merge is not commutative.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrival(pub Vec<u8>);
impl Combine for Arrival {
    fn combine(mut self, next: Self) -> Self {
        self.0.extend(next.0);
        self
    }
}

/// How urgently an item is to be sent. Not `Clone`.
#[derive(Debug, PartialEq, Eq)]
pub struct Priority(pub u8);

/// Why an [`Endpoint`] neither receives nor sends any more.
#[derive(Debug, PartialEq, Eq)]
pub struct ClosedError;
impl core::fmt::Display for ClosedError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the endpoint is closed")
    }
}
impl core::error::Error for ClosedError {}

/// A host that receives the items it was given and records those it sends.
/// `N` is any type of its own, so that it need not be `'static`.
#[derive(Debug, Default)]
pub struct Endpoint<N = ()> {
    pub incoming: VecDeque<Value<Box<str>, Arrival>>,
    /// The source ends once `incoming` is empty; otherwise it waits.
    pub ended: bool,
    pub sent: Vec<(Box<str>, u8)>,
    /// How many polls still answer `Pending` before one answers.
    pub pending: usize,
    /// Whether it accepts no item.
    pub full: bool,
    pub closed: bool,
    /// How many polls for sending reached it, and how many of them offered no
    /// item.
    pub polls: usize,
    pub empty_polls: usize,
    pub name: N,
}
family_receiver!(impl [N] for Endpoint<N>);

impl<N: Unpin> Endpoint<N> {
    fn waits(&mut self, cx: &Context<'_>) -> bool {
        let waits = self.pending > 0;
        if waits {
            self.pending -= 1;
            cx.waker().wake_by_ref();
        }
        waits
    }
}

impl Endpoint {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn receiving<const COUNT: usize>(items: [&str; COUNT]) -> Self {
        Self {
            incoming: (0..)
                .zip(items)
                .map(|(index, item)| Value {
                    value: item.into(),
                    metadata: Arrival(vec![index]),
                })
                .collect(),
            ended: true,
            ..Self::new()
        }
    }
}

impl<N: Unpin> ReceiveItem for Endpoint<N> {
    type Item = Box<str>;
    type Metadata = Arrival;
    type Error = ClosedError;
    fn poll_receive_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<Value<Box<str>, Arrival>>, ClosedError>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if this.closed {
            return Poll::Ready(Err(ClosedError));
        }
        if this.waits(cx) {
            return Poll::Pending;
        }
        match this.incoming.pop_front() {
            None if !this.ended => Poll::Pending,
            next => Poll::Ready(Ok(next)),
        }
    }
}

/// Reports how many items it has sent, this one included.
impl<N: Unpin> SendItem<Box<str>, Priority> for Endpoint<N> {
    type Report = usize;
    type Error = ClosedError;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        value: &mut Option<Value<Box<str>, &Priority>>,
    ) -> Poll<Result<Option<usize>, ClosedError>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        this.polls += 1;
        this.empty_polls += usize::from(value.is_none());
        if this.closed {
            return Poll::Ready(Err(ClosedError));
        }
        if this.waits(cx) {
            return Poll::Pending;
        }
        if this.full {
            return Poll::Ready(Ok(None));
        }
        Poll::Ready(Ok(value.take().map(|Value { value, metadata }| {
            this.sent.push((value, metadata.0));
            this.sent.len()
        })))
    }
}

/// Another item type, which takes no options and reports nothing.
impl<N: Unpin> SendItem<u32, ()> for Endpoint<N> {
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
        let this = host.get_pin_mut().get_mut();
        Poll::Ready(Ok(value.take().map(|number| {
            this.sent.push((number.value.to_string().into(), 0));
        })))
    }
}

/// A queue several [`QueueReceiver`]s take from.
#[derive(Default)]
struct Queue {
    items: VecDeque<u32>,
    ended: bool,
    /// The waker of the latest wait of each receiver, by its number.
    waiting: BTreeMap<usize, Waker>,
}

/// The sending side of a queue.
#[derive(Clone, Default)]
pub struct QueueSender(Rc<RefCell<Queue>>);
impl QueueSender {
    pub fn receiver(&self, number: usize) -> QueueReceiver {
        QueueReceiver {
            queue: self.0.clone(),
            number,
        }
    }
    pub fn push(&self, item: u32) {
        self.push_quietly(item);
        self.wake_all();
    }
    /// Queue an item without waking a receiver.
    pub fn push_quietly(&self, item: u32) {
        self.0.borrow_mut().items.push_back(item);
    }
    pub fn end(&self) {
        self.0.borrow_mut().ended = true;
        self.wake_all();
    }
    fn wake_all(&self) {
        let waiting = core::mem::take(&mut self.0.borrow_mut().waiting);
        waiting.into_values().for_each(Waker::wake);
    }
}

/// Receives from a queue, keeping the waker of its latest wait only.
pub struct QueueReceiver {
    queue: Rc<RefCell<Queue>>,
    number: usize,
}
family_receiver!(impl [] for QueueReceiver);
impl Drop for QueueReceiver {
    fn drop(&mut self) {
        let waker = self.queue.borrow_mut().waiting.remove(&self.number);
        drop(waker);
    }
}
impl ReceiveItem for QueueReceiver {
    type Item = u32;
    type Metadata = ();
    type Error = !;
    fn poll_receive_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<Value<u32, ()>>, !>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        let mut queue = this.queue.borrow_mut();
        let next = queue.items.pop_front();
        let waits = next.is_none() && !queue.ended;
        let replaced = if waits {
            queue.waiting.insert(this.number, cx.waker().clone())
        } else {
            queue.waiting.remove(&this.number)
        };
        // A waker runs code of its own when dropped: not under the borrow.
        drop(queue);
        drop(replaced);
        if waits {
            return Poll::Pending;
        }
        Poll::Ready(Ok(next.map(|value| Value {
            value,
            metadata: (),
        })))
    }
}
