#![feature(impl_trait_in_assoc_type)]
//! Buffering writes into units through `UnitWriteBuffer`, over a sink that
//! writes a unit a step per poll.
mod units;

use core::{
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::{Direct, Receiver};
use nitori_io::{Flush, PollWriteExt as _, adapters::UnitWriteBuffer, prelude::*};
use units::{Event, Units, UnitsError, run};

type Buffer<'u, const N: usize> = UnitWriteBuffer<&'u mut Units, [u8; N]>;

fn buffer<const N: usize>(units: &mut Units) -> Buffer<'_, N> {
    UnitWriteBuffer::new(units, [0; N]).unwrap()
}

fn cx() -> Context<'static> {
    Context::from_waker(Waker::noop())
}

/// One write poll: the accepted count, or the error.
fn poll_write<const N: usize>(
    buffer: Pin<&mut Buffer<'_, N>>,
    input: &mut &[u8],
) -> Poll<Result<usize, UnitsError>> {
    buffer
        .poll_write(&mut cx(), input, &())
        .map_ok(|segment| segment.map_or(0, |segment| segment.count.get()))
}

/// One flush poll.
fn poll_flush<const N: usize>(buffer: Pin<&mut Buffer<'_, N>>) -> Poll<Result<(), UnitsError>> {
    <Direct<Buffer<'_, N>> as Flush>::poll_flush(pin!(buffer.view()), &mut cx())
}

/// Poll until ready, counting the polls that returned `Pending`.
fn until_ready<T>(mut poll: impl FnMut() -> Poll<T>) -> (T, usize) {
    for pending in 0..10_000 {
        if let Poll::Ready(value) = poll() {
            return (value, pending);
        }
    }
    panic!("never ready")
}

#[test]
fn a_full_storage_is_written_as_one_unit() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"abcdefghij"[..], ()))
        .0
        .unwrap();
    assert_eq!(buffer.buffer(), b"ij");
    run(buffer.as_mut().flush()).0.unwrap();
    assert_eq!(buffer.buffer(), b"");
    assert_eq!(units.units(), [&b"abcd"[..], b"efgh", b"ij"]);
    assert_eq!(units.flushes(), 1);
}

#[test]
fn a_write_accepts_what_fits() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<4>(&mut units));
    let mut input = &b"ab"[..];
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
    let mut input = &b"cdef"[..];
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
    assert_eq!(input, b"ef");
    assert_eq!(buffer.buffer(), b"abcd");
    // The storage is full: the next write writes it out first.
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
    assert_eq!(buffer.buffer(), b"ef");
    assert_eq!(units.units(), [b"abcd"]);
}

#[test]
fn an_empty_write_accepts_nothing_and_writes_nothing() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<2>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    let mut input = &b""[..];
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(0)));
    assert_eq!(buffer.buffer(), b"ab");
    assert!(units.events.is_empty());
}

#[test]
fn an_empty_write_uses_the_sinks_status_check_by_default() {
    use core::future::Ready;
    use nitori_call::{Emitter, Operation, ReceiverSlot, Start, family_receiver};
    use nitori_io::{WithPayload, WriteUnit};

    struct Closed;
    family_receiver!(impl [] for Closed);

    impl Flush for Closed {
        type Error = UnitsError;

        fn poll_flush<'v>(
            _: Pin<&mut Self::ReceiverView<'v>>,
            _: &mut Context<'_>,
        ) -> Poll<Result<(), UnitsError>>
        where
            Self: 'v,
        {
            Poll::Ready(Err(UnitsError::Closed))
        }
    }

    impl Operation<WithPayload<Closed>> for Closed {
        type Output = Result<(), UnitsError>;
        type Yield = !;
    }

    impl<'s> Start<'s, ReceiverSlot<'s, WithPayload<Closed>>> for Closed {
        type Fut = Ready<Result<(), UnitsError>>;

        fn start(self, _: ReceiverSlot<'s, WithPayload<Closed>>, _: Emitter<'s, !>) -> Self::Fut {
            panic!("an empty write must not start a unit")
        }
    }

    impl WriteUnit for Closed {
        type WritePayload = Closed;

        fn write_payload() -> Self::WritePayload {
            Closed
        }
    }

    let mut buffer = pin!(UnitWriteBuffer::new(Closed, [0; 2]).unwrap());
    assert!(matches!(
        buffer.as_mut().poll_write(&mut cx(), &mut &b""[..], &()),
        Poll::Ready(Err(UnitsError::Closed))
    ));
}

#[test]
fn an_empty_write_reports_a_closed_sink_without_sending_a_unit() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<2>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    buffer.as_mut().get_pin_mut().closed = true;
    assert_eq!(
        poll_write(buffer.as_mut(), &mut &b""[..]),
        Poll::Ready(Err(UnitsError::Closed))
    );
    assert_eq!(buffer.buffer(), b"ab");
    assert!(units.events.is_empty());
}

#[test]
fn an_empty_write_waits_for_the_sink_even_without_buffered_bytes() {
    let mut units = Units::paced();
    units.closed = true;
    let mut buffer = pin!(buffer::<2>(&mut units));
    let mut input = &b""[..];
    assert!(poll_write(buffer.as_mut(), &mut input).is_pending());
    assert_eq!(
        poll_write(buffer.as_mut(), &mut input),
        Poll::Ready(Err(UnitsError::Closed))
    );
    assert!(units.events.is_empty());
}

#[test]
fn an_empty_write_resumes_a_sealed_unit_and_reports_its_failure() {
    let mut units = Units::paced();
    units.failures = 1;
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    assert!(poll_flush(buffer.as_mut()).is_pending());
    let (result, pending) = until_ready(|| poll_write(buffer.as_mut(), &mut &b""[..]));
    assert_eq!(result, Err(UnitsError::Unit));
    assert_eq!(pending, 2);
    assert_eq!(buffer.buffer(), b"ab");
    assert_eq!(
        units.events,
        [Event::Head(2), Event::Byte(b'a'), Event::Failed]
    );
}

#[test]
fn an_empty_write_does_not_retry_a_failed_unit() {
    let mut units = Units::new();
    units.failures = 1;
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    assert_eq!(
        poll_flush(buffer.as_mut()),
        Poll::Ready(Err(UnitsError::Unit))
    );
    assert_eq!(
        poll_write(buffer.as_mut(), &mut &b""[..]),
        Poll::Ready(Ok(0))
    );
    assert_eq!(buffer.buffer(), b"ab");
    assert_eq!(
        poll_write(buffer.as_mut(), &mut &b"c"[..]),
        Poll::Ready(Ok(1))
    );
    assert_eq!(buffer.buffer(), b"c");
    assert_eq!(units.units(), [b"ab"]);
}

#[test]
fn flush_writes_out_what_is_held_then_flushes_the_sink() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"abc"[..], ())).0.unwrap();
    run(buffer.as_mut().flush()).0.unwrap();
    assert_eq!(buffer.buffer(), b"");
    assert_eq!(units.units(), [b"abc"]);
    assert_eq!(units.events.last(), Some(&Event::Flushed));
    assert_eq!(units.flushes(), 1);
}

#[test]
fn flushing_an_empty_buffer_only_flushes_the_sink() {
    let mut units = Units::new();
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().flush()).0.unwrap();
    run(buffer.as_mut().flush()).0.unwrap();
    assert_eq!(units.events, [Event::Flushed, Event::Flushed]);
}

#[test]
fn a_waiting_unit_write_continues_where_it_waited() {
    let mut units = Units::paced();
    let mut buffer = pin!(buffer::<3>(&mut units));
    let mut input = &b"abcdef"[..];
    // Filling the storage takes no IO.
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(3)));
    // Writing it out waits before the length, each byte and the end.
    let (accepted, pending) = until_ready(|| poll_write(buffer.as_mut(), &mut input));
    assert_eq!((accepted, pending), (Ok(3), 5));
    assert_eq!(input, b"");
    assert_eq!(buffer.buffer(), b"def");
    assert_eq!(units.units(), [b"abc"]);
}

#[test]
fn a_unit_write_cut_short_finishes_before_the_next_write() {
    let mut units = Units::paced();
    let mut buffer = pin!(buffer::<4>(&mut units));
    let mut input = &b"ab"[..];
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
    // A flush starts writing the two bytes held, then is dropped.
    for _ in 0..3 {
        assert!(poll_flush(buffer.as_mut()).is_pending());
    }
    // The next write finishes that unit, unchanged, before it copies.
    let mut input = &b"cd"[..];
    let (accepted, _) = until_ready(|| poll_write(buffer.as_mut(), &mut input));
    assert_eq!(accepted, Ok(2));
    assert_eq!(buffer.buffer(), b"cd");
    assert_eq!(units.units(), [b"ab"]);
    assert_eq!(units.flushes(), 0);
}

#[test]
fn a_flush_cut_short_continues_with_the_next_flush() {
    let mut units = Units::paced();
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"abc"[..], ())).0.unwrap();
    for _ in 0..4 {
        assert!(poll_flush(buffer.as_mut()).is_pending());
    }
    let (flushed, _) = until_ready(|| poll_flush(buffer.as_mut()));
    flushed.unwrap();
    assert_eq!(units.units(), [b"abc"]);
    assert_eq!(
        units
            .events
            .iter()
            .filter(|event| matches!(event, Event::Head(_)))
            .count(),
        1
    );
    assert_eq!(units.flushes(), 1);
}

#[test]
fn a_failed_unit_write_keeps_the_buffer() {
    let mut units = Units::new();
    units.failures = 1;
    let mut buffer = pin!(buffer::<3>(&mut units));
    let mut input = &b"abcd"[..];
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(3)));
    assert_eq!(
        poll_write(buffer.as_mut(), &mut input),
        Poll::Ready(Err(UnitsError::Unit))
    );
    assert_eq!(input, b"d");
    assert_eq!(buffer.buffer(), b"abc");
    // The next write writes the same bytes again as a new unit.
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(1)));
    assert_eq!(buffer.buffer(), b"d");
    assert_eq!(units.failed(), [b"ab"]);
    assert_eq!(units.units(), [b"abc"]);
}

#[test]
fn a_failed_flush_keeps_the_buffer() {
    let mut units = Units::new();
    units.failures = 1;
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    assert_eq!(
        poll_flush(buffer.as_mut()),
        Poll::Ready(Err(UnitsError::Unit))
    );
    assert_eq!(buffer.buffer(), b"ab");
    assert_eq!(poll_flush(buffer.as_mut()), Poll::Ready(Ok(())));
    assert_eq!(buffer.buffer(), b"");
    assert_eq!(units.units(), [b"ab"]);
    assert_eq!(units.flushes(), 1);
}

#[test]
fn a_refused_flush_of_the_sink_is_reported_after_the_unit() {
    let mut units = Units::new();
    units.refuse_flush = true;
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    assert_eq!(
        poll_flush(buffer.as_mut()),
        Poll::Ready(Err(UnitsError::Flush))
    );
    assert_eq!(buffer.buffer(), b"");
    assert_eq!(units.units(), [b"ab"]);
}

#[test]
fn dropping_the_buffer_discards_its_bytes() {
    let mut units = Units::new();
    {
        let mut buffer = pin!(buffer::<4>(&mut units));
        run(buffer.as_mut().write_all(&b"abc"[..], ())).0.unwrap();
    }
    assert!(units.events.is_empty());
}

#[test]
fn dropping_the_buffer_drops_the_running_unit_write() {
    let mut units = Units::paced();
    {
        let mut buffer = pin!(buffer::<2>(&mut units));
        let mut input = &b"abc"[..];
        assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
        // Past the length and the first byte, waiting before the second.
        for _ in 0..3 {
            assert!(poll_write(buffer.as_mut(), &mut input).is_pending());
        }
    }
    // What the sink makes of a unit write cut short is its own.
    assert!(units.writing());
    assert_eq!(units.events, [Event::Head(2), Event::Byte(b'a')]);
}

#[test]
fn zero_capacity_is_refused() {
    let error = UnitWriteBuffer::new(Units::new(), [0u8; 0]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unit write buffer storage has zero capacity"
    );
    let parts = error.into_parts();
    assert!(parts.sink.events.is_empty());
    assert_eq!(parts.storage, [0u8; 0]);
    assert!(UnitWriteBuffer::new(Units::new(), Vec::<u8>::new()).is_err());
}

#[test]
fn storage_of_any_kind_sets_the_capacity() {
    let mut units = Units::new();
    let mut buffer =
        pin!(UnitWriteBuffer::new(&mut units, vec![0u8; 3].into_boxed_slice()).unwrap());
    assert_eq!(buffer.capacity(), 3);
    run(buffer.as_mut().write_all(&b"abcdefg"[..], ()))
        .0
        .unwrap();
    run(buffer.as_mut().flush()).0.unwrap();
    assert_eq!(units.units(), [&b"abc"[..], b"def", b"g"]);
}

#[test]
fn an_unpinned_buffer_hands_back_its_parts() {
    let buffer = UnitWriteBuffer::new(Units::new(), [7u8; 2]).unwrap();
    assert_eq!(buffer.capacity(), 2);
    assert_eq!(buffer.buffer(), b"");
    let parts = buffer.into_parts();
    assert_eq!(parts.storage, [7, 7]);
}

fn assert_send<T: Send>() {}

/// Makes the call ambiguous, and the test fail to compile, when `T: Unpin`.
trait AmbiguousIfUnpin<A> {
    fn some() {}
}
impl<T: ?Sized> AmbiguousIfUnpin<()> for T {}
impl<T: ?Sized + Unpin> AmbiguousIfUnpin<u8> for T {}

#[test]
fn the_buffer_is_pinned_and_sendable() {
    let _ = <Buffer<'static, 4> as AmbiguousIfUnpin<_>>::some;
    assert_send::<Buffer<'static, 4>>();
}

#[test]
fn a_failed_partial_unit_is_retried_before_accepting_more_input() {
    let mut units = Units::new();
    units.failures = 2;
    let mut buffer = pin!(buffer::<4>(&mut units));
    run(buffer.as_mut().write_all(&b"ab"[..], ())).0.unwrap();
    assert_eq!(
        poll_flush(buffer.as_mut()),
        Poll::Ready(Err(UnitsError::Unit))
    );
    let mut input = &b"cd"[..];
    assert_eq!(
        poll_write(buffer.as_mut(), &mut input),
        Poll::Ready(Err(UnitsError::Unit))
    );
    assert_eq!(input, b"cd");
    assert_eq!(buffer.buffer(), b"ab");
    assert_eq!(poll_write(buffer.as_mut(), &mut input), Poll::Ready(Ok(2)));
    assert_eq!(buffer.buffer(), b"cd");
    assert_eq!(poll_flush(buffer.as_mut()), Poll::Ready(Ok(())));
    assert_eq!(units.units(), [b"ab", b"cd"]);
}
