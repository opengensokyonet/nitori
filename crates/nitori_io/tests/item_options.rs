//! Sending items through an options mapping: the sink gets the mapped
//! options, and an item it does not accept is back in the slot with its own.
#![feature(impl_trait_in_assoc_type)]
use core::{
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::{ReceiverAccess, call, family_receiver};
use nitori_io::{
    Value,
    adapters::{FixedOptions, MapOptions, MappedOptions, MappedOptionsParts},
    prelude::*,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

mod item_hosts;
use item_hosts::{ClosedError, Endpoint, Priority};

/// Whether an item is urgent.
#[derive(Debug, PartialEq, Eq)]
struct Urgent(bool);

/// Lends one of two kept priorities, neither of which can be cloned, and
/// counts its calls.
struct ByUrgency {
    urgent: Priority,
    rest: Priority,
    calls: usize,
}
impl ByUrgency {
    fn new() -> Self {
        Self {
            urgent: Priority(0),
            rest: Priority(9),
            calls: 0,
        }
    }
}
impl MapOptions<Urgent> for ByUrgency {
    type Options = Priority;
    fn map_options<'a>(&'a mut self, options: &'a Urgent) -> &'a Priority {
        self.calls += 1;
        if options.0 { &self.urgent } else { &self.rest }
    }
}

fn slot<O>(options: &O) -> Option<Value<Box<str>, &O>> {
    Some(Value {
        value: "ab".into(),
        metadata: options,
    })
}

/// The item is in the slot with the very options it was offered with.
fn assert_kept<O>(slot: &Option<Value<Box<str>, &O>>, options: &O) {
    let kept = slot.as_ref().expect("the item is back in the slot");
    assert_eq!(&*kept.value, "ab");
    assert!(core::ptr::eq(kept.metadata, options));
}

#[test]
fn each_item_is_sent_with_the_options_it_is_mapped_to() {
    let mut sink = MappedOptions::new(Endpoint::new(), ByUrgency::new());
    assert_eq!(
        sink.sync_send_unpin(Box::from("a"), Urgent(true)).unwrap(),
        1
    );
    assert_eq!(
        sink.sync_send_unpin(Box::from("b"), Urgent(false)).unwrap(),
        2
    );
    assert_eq!(sink.get_ref().sent, [("a".into(), 0), ("b".into(), 9)]);
}

#[test]
fn an_item_the_sink_does_not_accept_is_back_in_the_slot_with_its_options() {
    let mut sink = MappedOptions::new(Endpoint::new(), ByUrgency::new());
    let options = Urgent(true);
    let mut slot = slot(&options);

    sink.get_mut().pending = 1;
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        pin!(sink.send_item_unpin(&mut slot))
            .poll(&mut cx)
            .is_pending()
    );
    assert_kept(&slot, &options);

    sink.get_mut().closed = true;
    assert_eq!(sink.sync_send_item_unpin(&mut slot), Err(ClosedError));
    assert_kept(&slot, &options);

    sink.get_mut().closed = false;
    sink.get_mut().full = true;
    assert_eq!(sink.sync_send_item_unpin(&mut slot), Ok(None));
    assert_kept(&slot, &options);

    sink.get_mut().full = false;
    assert_eq!(sink.sync_send_item_unpin(&mut slot), Ok(Some(1)));
    assert!(slot.is_none());
    // Once for each poll that offered the item.
    assert_eq!(sink.map().calls, 4);
}

#[test]
fn an_empty_slot_reaches_the_sink_without_calling_the_mapping() {
    let mut sink = MappedOptions::new(Endpoint::new(), ByUrgency::new());
    let mut empty: Option<Value<Box<str>, &Urgent>> = None;
    assert_eq!(sink.sync_send_item_unpin(&mut empty), Ok(None));
    sink.get_mut().closed = true;
    assert_eq!(sink.sync_send_item_unpin(&mut empty), Err(ClosedError));
    let MappedOptionsParts { io: endpoint, map } = sink.into_parts();
    assert_eq!((endpoint.empty_polls, map.calls), (2, 0));
}

#[test]
fn fixed_options_send_every_item_with_them_whatever_it_is_sent_with() {
    let mut sink = MappedOptions::new(Endpoint::new(), FixedOptions(Priority(3)));
    sink.sync_send_unpin(Box::from("a"), ()).unwrap();
    sink.sync_send_unpin(Box::from("b"), Urgent(true)).unwrap();
    assert_eq!(sink.get_ref().sent, [("a".into(), 3), ("b".into(), 3)]);
}

#[test]
fn a_mapping_composes_on_an_access_inside_an_operation() {
    #[call(sync)]
    async fn urgent<F>(io: &mut impl ReceiverAccess<Family = F>)
    where
        F: SendItem<Box<str>, Priority, Report = usize, Error = ClosedError>,
    {
        let mut mapped = MappedOptions::new(io, ByUrgency::new());
        mapped.send("a".into(), Urgent(true)).await.unwrap();
    }
    let mut endpoint = Endpoint::new();
    endpoint.sync_urgent_unpin();
    assert_eq!(endpoint.sent, [("a".into(), 0)]);
}

struct PanickingMap;
impl MapOptions<Urgent> for PanickingMap {
    type Options = Priority;
    fn map_options<'a>(&'a mut self, _: &'a Urgent) -> &'a Priority {
        panic!("the mapping panics")
    }
}

#[test]
fn a_mapping_that_panics_leaves_the_item_in_the_slot() {
    let mut sink = MappedOptions::new(Endpoint::new(), PanickingMap);
    let options = Urgent(true);
    let mut slot = slot(&options);
    let panicked = catch_unwind(AssertUnwindSafe(|| sink.sync_send_item_unpin(&mut slot)));
    assert!(panicked.is_err());
    assert_kept(&slot, &options);
    assert_eq!(sink.get_ref().polls, 0);
}

/// Panics when polled, after taking the item or before.
struct PanickingSink {
    takes: bool,
}
family_receiver!(impl [] for PanickingSink);
impl SendItem<Box<str>, Priority> for PanickingSink {
    type Report = ();
    type Error = !;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        value: &mut Option<Value<Box<str>, &Priority>>,
    ) -> Poll<Result<Option<()>, !>>
    where
        Self: 'v,
    {
        let _taken = host.get_pin_mut().takes.then(|| value.take());
        panic!("the sink panics")
    }
}

#[test]
fn a_sink_that_panics_before_taking_the_item_leaves_it_in_the_slot() {
    let options = Urgent(true);
    for takes in [false, true] {
        let mut sink = MappedOptions::new(PanickingSink { takes }, ByUrgency::new());
        let mut slot = slot(&options);
        let panicked = catch_unwind(AssertUnwindSafe(|| sink.sync_send_item_unpin(&mut slot)));
        assert!(panicked.is_err());
        if takes {
            assert!(slot.is_none());
        } else {
            assert_kept(&slot, &options);
        }
    }
}
