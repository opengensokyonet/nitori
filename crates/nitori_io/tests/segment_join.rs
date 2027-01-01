//! Integration tests for `nitori_io` (segment join).

#![feature(impl_trait_in_assoc_type)]
//! Reading across segments through `SegmentJoin`, from a source that waits
//! once before each byte and before EOF.
mod frames;

use core::{
    cell::Cell,
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use frames::{DATA, Frames, HeadError, NextData, Position, REFUSED, StreamError, poll_once, run};
use nitori_call::{CallSlot, Receiver, ReceiverAccess, call};
use nitori_io::{adapters::SegmentJoin, prelude::*};

type Slot<'d> = CallSlot<Frames<'d>, NextData>;
type Owning<'d> = SegmentJoin<Frames<'d>, Slot<'d>>;

#[call]
async fn query_end<F: AtEnd>(
    source: &mut impl ReceiverAccess<Family = F>,
) -> Result<bool, F::RemainderError> {
    source.at_end().await
}

/// Read to the end, returning the bytes read before the end or the error.
fn read_all(mut stream: Pin<&mut Owning<'_>>) -> (Vec<u8>, Result<(), StreamError>) {
    let mut out = Vec::new();
    let result = run(stream.as_mut().read_to_end(&mut out)).0;
    (
        out,
        result
            .map(|_| ())
            .map_err(|error| *error.host_error().unwrap()),
    )
}

#[test]
fn segments_read_as_one_stream() {
    let data = [DATA, 3, b'a', b'b', b'c', DATA, 0, DATA, 2, b'd', b'e'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    let mut out = Vec::new();
    let (total, pending) = run(stream.as_mut().read_to_end(&mut out));
    assert_eq!(total.unwrap().count, 5);
    assert_eq!(out, b"abcde");
    // Each byte is taken once, and the end once.
    assert_eq!(pending, data.len() + 1);
    assert_eq!(stream.as_mut().get_pin_mut().position, Position::Ended);

    // The end stays the end, without waiting.
    let (total, pending) = run(stream.as_mut().read_to_end(&mut out));
    assert_eq!((total.unwrap().count, pending), (0, 0));
}

#[test]
fn wide_exact_skip_spans_segments_without_consuming_the_suffix() {
    let data = [DATA, 1, b'a', DATA, 0, DATA, 2, b'b', b'c'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    run(stream.as_mut().skip_exact(2u128)).0.unwrap();
    assert_eq!(read_all(stream), (b"c".to_vec(), Ok(())));
}

#[test]
fn other_segments_are_skipped_on_the_way_to_the_next() {
    let data = [
        7, 2, b'x', b'y', DATA, 1, b'a', 9, 0, 8, 1, b'z', DATA, 1, b'b',
    ];
    let stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(read_all(stream), (b"ab".to_vec(), Ok(())));
}

#[test]
fn an_empty_source_ends_at_once() {
    let stream = pin!(SegmentJoin::new(Frames::new(&[])));
    assert_eq!(read_all(stream), (Vec::new(), Ok(())));
}

#[test]
fn truncation_inside_a_segment_is_the_source_error() {
    let data = [DATA, 3, b'a', b'b'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(
        read_all(stream.as_mut()),
        (b"ab".to_vec(), Err(StreamError::Truncated))
    );
    // Later reads report it again.
    assert_eq!(
        read_all(stream.as_mut()),
        (Vec::new(), Err(StreamError::Truncated))
    );
}

#[test]
fn a_failed_move_to_the_next_segment_is_reported_and_read_again() {
    let truncated_head = [DATA, 1, b'a', DATA];
    let truncated_skip = [DATA, 1, b'a', 7, 2, b'x'];
    let refused = [DATA, 1, b'a', REFUSED, 0, DATA, 1, b'b'];
    for (data, error) in [
        (&truncated_head[..], HeadError::Truncated),
        (&truncated_skip[..], HeadError::Truncated),
        (&refused[..], HeadError::Refused),
    ] {
        let mut stream = pin!(SegmentJoin::new(Frames::new(data)));
        let error = StreamError::Head(error);
        assert_eq!(read_all(stream.as_mut()), (b"a".to_vec(), Err(error)));
        // The family recorded the failure; the source reports it.
        assert_eq!(
            stream.as_mut().get_pin_mut().position,
            Position::Failed(error)
        );
        assert_eq!(read_all(stream.as_mut()), (Vec::new(), Err(error)));
    }
}

/// Bytes `x` and `y` would read as the head of a long segment if the
/// move into the next segment started over after them.
const INTERRUPTED: [u8; 8] = [7, 2, b'x', b'y', DATA, 2, b'a', b'b'];

#[test]
fn a_dropped_operation_leaves_the_move_running() {
    let mut stream = pin!(SegmentJoin::new(Frames::new(&INTERRUPTED)));
    {
        let mut read = pin!(stream.as_mut().read_array::<1>());
        // The first poll waits; each later one takes a byte: the kind, the
        // length and `x`.
        for _ in 0..4 {
            assert!(poll_once(read.as_mut()).is_pending());
        }
    }
    assert_eq!(stream.as_mut().get_pin_mut().bytes, b"y\0\x02ab");
    assert_eq!(read_all(stream), (b"ab".to_vec(), Ok(())));
}

#[test]
fn a_borrowed_slot_outlives_the_view() {
    let mut source = Frames::new(&INTERRUPTED);
    let mut slot = pin!(Slot::new());
    {
        let mut stream = SegmentJoin::borrowing(&mut source, slot.as_mut());
        let mut read = pin!(stream.read_array_unpin::<1>());
        for _ in 0..4 {
            assert!(poll_once(read.as_mut()).is_pending());
        }
    }
    assert_eq!(source.bytes, b"y\0\x02ab");
    let mut out = Vec::new();
    let mut stream = SegmentJoin::borrowing(&mut source, slot.as_mut());
    let total = run(stream.read_to_end_unpin(&mut out)).0.unwrap();
    assert_eq!((total.count, out), (2, b"ab".to_vec()));
}

/// Poll `slot` with a view of `source`, counting the calls of `start`.
fn poll_slot<'d>(
    slot: Pin<&mut Slot<'d>>,
    source: &mut Frames<'d>,
    started: &Cell<usize>,
    start: bool,
) -> Poll<Option<Result<(), HeadError>>> {
    let mut view = pin!(Pin::new(source).view());
    let mut cx = Context::from_waker(Waker::noop());
    slot.poll_with(view.as_mut(), &mut cx, |_| {
        started.set(started.get() + 1);
        start.then_some(NextData)
    })
}

#[test]
fn a_slot_without_a_start_only_advances_its_call() {
    let data = [7, 1, b'x', DATA, 1, b'a'];
    let mut source = Frames::new(&data);
    let mut slot = pin!(Slot::new());
    let started = Cell::new(0);

    // An empty slot given no operation stays empty.
    let poll = poll_slot(slot.as_mut(), &mut source, &started, false);
    assert_eq!(poll, Poll::Ready(None));
    assert_eq!(source.bytes, &data[..]);

    // Once started, the call runs without asking for another.
    assert!(poll_slot(slot.as_mut(), &mut source, &started, true).is_pending());
    let mut pending = 1;
    let output = loop {
        match poll_slot(slot.as_mut(), &mut source, &started, false) {
            Poll::Ready(output) => break output,
            Poll::Pending => pending += 1,
        }
    };
    assert_eq!(output, Some(Ok(())));
    // One wait before each of the five bytes.
    assert_eq!((started.get(), pending), (2, 5));
    assert_eq!(source.position, Position::Inside { remaining: 1 });

    // Finished, the slot is empty again.
    let poll = poll_slot(slot.as_mut(), &mut source, &started, false);
    assert_eq!(poll, Poll::Ready(None));
    assert_eq!(started.get(), 3);
}

#[test]
fn chunks_are_cut_at_segment_ends() {
    let data = [DATA, 3, b'a', b'b', b'c', 7, 1, b'z', DATA, 2, b'd', b'e'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    let maximum = NonZeroUsize::new(8).unwrap();
    let mut chunks = Vec::new();
    while let Some(segment) = run(stream.as_mut().read_chunk(maximum)).0.unwrap() {
        chunks.push(segment.chunk);
    }
    assert_eq!(chunks, [&b"ab"[..], b"c", b"de"]);

    let data = [DATA, 1, b'a', DATA, 2, b'b'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(
        run(stream.as_mut().read_chunk(maximum))
            .0
            .unwrap()
            .unwrap()
            .chunk,
        &b"a"[..]
    );
    assert_eq!(
        run(stream.as_mut().read_chunk(maximum))
            .0
            .unwrap()
            .unwrap()
            .chunk,
        &b"b"[..]
    );
    assert_eq!(
        run(stream.as_mut().read_chunk(maximum)).0.unwrap_err(),
        StreamError::Truncated
    );
}

#[test]
fn skips_continue_in_the_next_segment() {
    let data = [DATA, 3, b'a', b'b', b'c', 7, 1, b'z', DATA, 2, b'd', b'e'];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(run(stream.as_mut().skip(2usize)).0, Ok(Some(2)));
    assert_eq!(
        run(stream.as_mut().read_array::<2>()).0.unwrap().value,
        *b"cd"
    );
    // A skip stops at the end of a segment.
    assert_eq!(run(stream.as_mut().skip(5usize)).0, Ok(Some(1)));
    assert_eq!(run(stream.as_mut().skip(5usize)).0, Ok(None));

    let data = [DATA, 1, b'a', REFUSED, 0];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(run(stream.as_mut().skip(5usize)).0, Ok(Some(1)));
    let refused = Err(StreamError::Head(HeadError::Refused));
    assert_eq!(run(stream.as_mut().skip(5usize)).0, refused);
}

#[test]
fn the_end_is_known_after_moving_on() {
    let data = [7, 1, b'z', DATA, 1, b'a', DATA, 0];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(run(stream.as_mut().query_end()).0, Ok(false));
    assert_eq!(
        run(stream.as_mut().read_array::<1>()).0.unwrap().value,
        *b"a"
    );
    // Moving on reads the empty segment and then the end.
    assert_eq!(run(stream.as_mut().query_end()).0, Ok(true));

    let data = [DATA, 1, b'a', 7];
    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    assert_eq!(
        run(stream.as_mut().read_array::<1>()).0.unwrap().value,
        *b"a"
    );
    let truncated = Err(StreamError::Head(HeadError::Truncated));
    assert_eq!(run(stream.as_mut().query_end()).0, truncated);
    assert_eq!(run(stream.as_mut().query_end()).0, truncated);
}

fn assert_unpin<T: Unpin>() {}
fn assert_send<T: Send>() {}

/// Makes the call ambiguous, and the test fail to compile, when `T: Unpin`.
trait AmbiguousIfUnpin<A> {
    fn some() {}
}
impl<T: ?Sized> AmbiguousIfUnpin<()> for T {}
impl<T: ?Sized + Unpin> AmbiguousIfUnpin<u8> for T {}

macro_rules! assert_not_unpin {
    ($t:ty) => {
        let _ = <$t as AmbiguousIfUnpin<_>>::some;
    };
}

#[test]
fn a_slot_of_its_own_pins_the_source() {
    assert_not_unpin!(Slot<'static>);
    assert_not_unpin!(Owning<'static>);
    assert_unpin::<SegmentJoin<&mut Frames<'static>, Pin<&mut Slot<'static>>>>();
    assert_send::<Owning<'static>>();
    assert_send::<SegmentJoin<&mut Frames<'static>, Pin<&mut Slot<'static>>>>();
}
