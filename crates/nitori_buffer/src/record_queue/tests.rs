//! Tests for what every record queue does, and for the writer and the errors.

use alloc::{collections::VecDeque, format, string::ToString, sync::Arc, vec, vec::Vec};
use core::{
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering},
};

use bytes::{Buf, Bytes};

use super::{
    ContiguousRecordQueue, IndexedRecordQueue, RecordPushError, RecordQueue, RecordWriter,
    WithByteCapacity, block::BlockRecordQueue, boxed::BoxedRecordQueue, ring::RingRecordQueue,
};

/// All the bytes of `buf`, whatever the chunks it is in.
pub(super) fn collect(mut buf: impl Buf) -> Vec<u8> {
    let mut bytes = Vec::new();
    while buf.has_remaining() {
        let chunk = buf.chunk();
        bytes.extend_from_slice(chunk);
        let len = chunk.len();
        buf.advance(len);
    }
    bytes
}

/// Pops the oldest record and returns its metadata and its bytes.
pub(super) fn pop<Q: RecordQueue<Meta = u32>>(queue: &mut Q) -> Option<(u32, Vec<u8>)> {
    let record = queue.pop_front()?;
    Some((record.meta, collect(record.bytes)))
}

/// The record at `index`, as its metadata and bytes.
pub(super) fn get<Q: IndexedRecordQueue<Meta = u32>>(
    queue: &Q,
    index: usize,
) -> Option<(u32, Vec<u8>)> {
    let record = queue.get(index)?;
    Some((*record.meta, collect(record.bytes)))
}

/// Every record of the queue, oldest first.
fn all<Q: IndexedRecordQueue<Meta = u32>>(queue: &Q) -> Vec<(u32, Vec<u8>)> {
    (0..queue.len())
        .map(|index| get(queue, index).unwrap())
        .collect()
}

fn check_empty_queue_answers_none<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    assert!(queue.is_empty());
    assert_eq!(queue.len(), 0);
    assert!(queue.get(0).is_none());
    assert!(queue.meta_mut(0).is_none());
    assert!(queue.pop_front().is_none());
    assert!(queue.discard_front().is_none());
    assert!(queue.is_empty());
}

fn check_get_and_meta_mut<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    queue.push(1, &[1, 2, 3]).unwrap();
    queue.push(2, &[4, 5]).unwrap();
    queue.push(3, &[6]).unwrap();
    assert_eq!(queue.len(), 3);
    assert!(!queue.is_empty());
    assert_eq!(get(&queue, 0), Some((1, vec![1, 2, 3])));
    assert_eq!(get(&queue, 1), Some((2, vec![4, 5])));
    assert_eq!(get(&queue, 2), Some((3, vec![6])));
    assert!(queue.get(3).is_none());
    *queue.meta_mut(1).unwrap() = 20;
    assert!(queue.meta_mut(3).is_none());
    assert_eq!(get(&queue, 1), Some((20, vec![4, 5])));
    assert_eq!(queue.discard_front(), Some(1));
    // positions count from the oldest record that is left
    assert_eq!(get(&queue, 0), Some((20, vec![4, 5])));
    assert_eq!(get(&queue, 1), Some((3, vec![6])));
    assert!(queue.get(2).is_none());
    assert_eq!(pop(&mut queue), Some((20, vec![4, 5])));
}

fn check_push_with_writes_in_pieces<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    queue
        .push_with(1, 6, |writer| {
            writer.put_slice(&[1, 2]).unwrap();
            assert_eq!(writer.remaining(), 4);
            writer.put(Bytes::from_static(&[3, 4])).unwrap();
            writer.put(Buf::chain(&[5u8][..], &[6u8][..])).unwrap();
            assert_eq!(writer.remaining(), 0);
        })
        .unwrap();
    queue.push_with(2, 0, |_| {}).unwrap();
    assert_eq!(all(&queue), [(1, vec![1, 2, 3, 4, 5, 6]), (2, vec![])]);
}

fn check_an_unfilled_record_is_not_kept<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    queue.push(1, &[1; 5]).unwrap();
    let before = all(&queue);
    let error = queue
        .push_with(2, 8, |writer| writer.put_slice(&[9; 3]).unwrap())
        .unwrap_err();
    assert!(matches!(
        error,
        RecordPushError::Incomplete {
            meta: 2,
            len: 8,
            written: 3
        }
    ));
    assert_eq!(error.into_meta(), 2);
    assert!(matches!(
        queue.push_with(3, 4, |_| {}).unwrap_err(),
        RecordPushError::Incomplete {
            meta: 3,
            len: 4,
            written: 0
        }
    ));
    assert_eq!(all(&queue), before);
    // the queue goes on as if nothing was tried
    queue.push(4, &[4; 6]).unwrap();
    assert_eq!(get(&queue, 1), Some((4, vec![4; 6])));
    assert_eq!(queue.len(), 2);
}

fn check_writing_too_much_is_refused<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    let refusals = Cell::new(Vec::new());
    let error = queue
        .push_with(1, 3, |writer| {
            writer.put_slice(&[1, 2]).unwrap();
            let mut refusals_now = Vec::new();
            for result in [writer.put_slice(&[7, 7]), writer.put(&[8u8, 8, 8][..])] {
                let error = result.unwrap_err();
                refusals_now.push((error.remaining(), error.attempted()));
            }
            // a refusal wrote nothing
            assert_eq!(writer.remaining(), 1);
            refusals.set(refusals_now);
        })
        .unwrap_err();
    assert_eq!(refusals.take(), [(1, 2), (1, 3)]);
    assert!(matches!(
        error,
        RecordPushError::Incomplete {
            len: 3,
            written: 2,
            ..
        }
    ));
    assert!(queue.is_empty());
}

fn check_full_leaves_the_queue_alone<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    queue.push(1, &[1; 10]).unwrap();
    let called = Cell::new(false);
    let error = queue.push_with(2, 5000, |_| called.set(true)).unwrap_err();
    assert!(!called.get());
    assert!(matches!(
        error,
        RecordPushError::Full { meta: 2, len: 5000 }
    ));
    assert_eq!(all(&queue), [(1, vec![1; 10])]);
}

fn check_a_record_of_the_capacity_fits_alone<Q: IndexedRecordQueue<Meta = u32>>(
    mut queue: Q,
    capacity: usize,
) {
    queue.push(1, &vec![1; capacity]).unwrap();
    assert!(queue.held_bytes() <= capacity);
    assert_eq!(queue.push(2, &[2]).unwrap_err().into_meta(), 2);
    assert_eq!(pop(&mut queue), Some((1, vec![1; capacity])));
}

fn check_order_is_first_in_first_out<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    for i in 0..20u32 {
        let byte = u8::try_from(i).unwrap();
        queue.push(i, &vec![byte; 5 + i as usize]).unwrap();
    }
    for i in 0..20u32 {
        let byte = u8::try_from(i).unwrap();
        assert_eq!(get(&queue, 0), Some((i, vec![byte; 5 + i as usize])));
        if i % 3 == 0 {
            assert_eq!(queue.discard_front(), Some(i));
        } else {
            assert_eq!(pop(&mut queue), Some((i, vec![byte; 5 + i as usize])));
        }
    }
    assert!(queue.is_empty());
}

fn check_zero_length_records_are_records<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    queue.push(1, &[]).unwrap();
    queue.push(2, &[8]).unwrap();
    queue.push(3, &[]).unwrap();
    assert_eq!(queue.len(), 3);
    assert_eq!(get(&queue, 2), Some((3, vec![])));
    assert_eq!(pop(&mut queue), Some((1, vec![])));
    assert_eq!(pop(&mut queue), Some((2, vec![8])));
    assert_eq!(pop(&mut queue), Some((3, vec![])));
    // and after they were all taken out
    queue.push(4, &[4]).unwrap();
    assert_eq!(pop(&mut queue), Some((4, vec![4])));
}

fn check_the_queue_copies_in<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    let mut source = [1u8, 2, 3];
    queue.push(1, &source).unwrap();
    source.fill(9);
    assert_eq!(source, [9; 3]);
    assert_eq!(pop(&mut queue), Some((1, vec![1, 2, 3])));
}

/// A queue judged against a plain model over many pushes and takes.
fn check_matches_a_model<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q, capacity: usize) {
    let mut model: VecDeque<(u32, Vec<u8>)> = VecDeque::new();
    let mut seed = 12345u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        usize::try_from(seed >> 8).unwrap()
    };
    let mut refused = 0;
    // Miri is too slow for all of them.
    let steps = if cfg!(miri) { 300 } else { 3000u32 };
    for step in 0..steps {
        match next() % 5 {
            0..=2 => {
                let len = next() % 90;
                let bytes = vec![u8::try_from(step % 251).unwrap(); len];
                if queue.push(step, &bytes).is_ok() {
                    model.push_back((step, bytes));
                } else {
                    refused += 1;
                }
            }
            3 => assert_eq!(pop(&mut queue), model.pop_front()),
            _ => assert_eq!(queue.discard_front(), model.pop_front().map(|r| r.0)),
        }
        assert_eq!(queue.len(), model.len());
        assert!(queue.held_bytes() <= capacity);
        let held: usize = model.iter().map(|record| record.1.len()).sum();
        assert!(held <= queue.held_bytes());
        for (index, record) in model.iter().enumerate() {
            assert_eq!(get(&queue, index).as_ref(), Some(record));
        }
    }
    assert!(refused > 0, "the model never filled the queue");
}

/// The bytes of a source that counts when it is dropped.
struct CountedSource {
    bytes: [u8; 8],
    dropped: Arc<AtomicUsize>,
}

impl AsRef<[u8]> for CountedSource {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for CountedSource {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

fn counted(byte: u8, dropped: &Arc<AtomicUsize>) -> Bytes {
    Bytes::from_owner(CountedSource {
        bytes: [byte; 8],
        dropped: Arc::clone(dropped),
    })
}

fn check_the_queue_does_not_keep_the_source<Q: IndexedRecordQueue<Meta = u32>>(mut queue: Q) {
    let dropped = Arc::new(AtomicUsize::new(0));
    let source = counted(1, &dropped);
    let rest = counted(2, &dropped);
    queue
        .push_with(1, 16, |writer| {
            writer.put(source.chain(rest)).unwrap();
        })
        .unwrap();
    // both owners are gone, though the record is still in the queue
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
    assert_eq!(get(&queue, 0), Some((1, [vec![1; 8], vec![2; 8]].concat())));
    // an unfilled record gives the source up as well
    let source = counted(3, &dropped);
    assert!(
        queue
            .push_with(2, 100, |writer| writer.put(source).unwrap())
            .is_err()
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 3);
}

fn check_contiguous_front_mut_changes_are_seen<Q: ContiguousRecordQueue<Meta = u32>>(mut queue: Q) {
    assert!(queue.front_mut().is_none());
    queue.push(1, &[1, 2, 3]).unwrap();
    queue.push(2, &[4, 5]).unwrap();
    {
        let front = queue.front_mut().unwrap();
        assert_eq!((*front.meta, &*front.bytes), (1, &[1, 2, 3][..]));
        front.bytes[0] = 9;
        front.bytes[2] = 7;
        *front.meta = 10;
    }
    assert_eq!(pop(&mut queue), Some((10, vec![9, 2, 7])));
    let front = queue.front_mut().unwrap();
    assert_eq!((*front.meta, &*front.bytes), (2, &[4, 5][..]));
}

/// One step of the script that brings a queue to a state under test.
#[derive(Clone, Copy)]
enum Step {
    Push(usize),
    Pop,
}

/// A queue built by `new`, taken through `steps`, with each pushed record
/// filled with the number of its step and given that number as metadata.
fn in_state<Q: RecordQueue<Meta = u32>>(new: &impl Fn() -> Q, steps: &[Step]) -> Q {
    let mut queue = new();
    for (index, step) in steps.iter().enumerate() {
        match *step {
            Step::Push(len) => {
                let number = u32::try_from(index).unwrap();
                queue
                    .push(number, &vec![u8::try_from(index).unwrap(); len])
                    .unwrap();
            }
            Step::Pop => {
                queue.pop_front().unwrap();
            }
        }
    }
    queue
}

/// Asks `queue` whether a record of `len` bytes fits after `count` records
/// were discarded, checks that the answer is the one a copy of the queue
/// gives when it really discards and pushes, and that asking changed nothing.
/// `copy` builds a queue with the same content as `queue`.
pub(super) fn check_fits_after_discard_front_matches<Q: IndexedRecordQueue<Meta = u32>>(
    queue: &Q,
    copy: impl FnOnce() -> Q,
    count: usize,
    len: usize,
) -> bool {
    let (records, held) = (all(queue), queue.held_bytes());
    let answer = queue.fits_after_discard_front(count, len);
    assert_eq!(
        (all(queue), queue.held_bytes()),
        (records, held),
        "asking changed the queue"
    );
    let mut copy = copy();
    for _ in 0..count.min(copy.len()) {
        copy.discard_front().unwrap();
    }
    // the closure runs only for a record the queue takes
    let pushed = copy.push_with(u32::MAX, len, |writer| {
        writer.put(Bytes::from(vec![0; len])).unwrap();
    });
    let taken = match pushed {
        Ok(()) => true,
        Err(RecordPushError::Full { .. }) => false,
        Err(error @ RecordPushError::Incomplete { .. }) => panic!("{error:?}"),
    };
    assert_eq!(answer, taken, "count {count}, len {len}");
    answer
}

fn check_fits_after_discard_front_matches_discarding<Q: IndexedRecordQueue<Meta = u32>>(
    new: impl Fn() -> Q,
) {
    use Step::{Pop, Push};
    // for a byte capacity of 200 and blocks of 64 bytes
    let states: [&[Step]; 12] = [
        &[],
        &[Push(10)],
        &[Push(0), Push(5), Push(0)],
        &[Push(10), Push(20), Push(30)],
        &[Push(15); 10],
        // a queue that holds all its capacity in one record
        &[Push(200)],
        &[Push(100), Push(100)],
        // blocks with space left in them
        &[Push(40), Push(40), Push(30)],
        &[Push(40), Push(40), Push(40), Pop],
        // records that wrapped around the end of the ring
        &[Push(60), Push(60), Pop, Push(60)],
        &[Push(60), Push(60), Pop, Push(60), Pop, Push(60), Push(50)],
        &[Push(64), Push(64), Push(64), Pop, Pop],
    ];
    // Miri is too slow for every length.
    let stride = if cfg!(miri) { 40 } else { 1 };
    let lens = (0..=202)
        .step_by(stride)
        .chain([usize::MAX - 1, usize::MAX]);
    for steps in states {
        let queue = in_state(&new, steps);
        let counts = (0..=queue.len() + 2).chain([usize::MAX]);
        for count in counts {
            for len in lens.clone() {
                check_fits_after_discard_front_matches(
                    &queue,
                    || in_state(&new, steps),
                    count,
                    len,
                );
            }
        }
    }
}

macro_rules! generic_tests {
    ($module:ident, $queue:ty) => {
        mod $module {
            use super::*;

            fn new() -> $queue {
                <$queue>::with_byte_capacity(1000)
            }

            #[test]
            fn empty_queue_answers_none() {
                check_empty_queue_answers_none(new());
            }

            #[test]
            fn get_and_meta_mut_work_by_position() {
                check_get_and_meta_mut(new());
            }

            #[test]
            fn push_with_takes_a_record_written_in_pieces() {
                check_push_with_writes_in_pieces(new());
            }

            #[test]
            fn an_unfilled_record_is_not_kept() {
                check_an_unfilled_record_is_not_kept(new());
            }

            #[test]
            fn writing_too_much_is_refused() {
                check_writing_too_much_is_refused(new());
            }

            #[test]
            fn full_leaves_the_queue_alone() {
                check_full_leaves_the_queue_alone(new());
            }

            #[test]
            fn a_record_of_the_capacity_fits_alone() {
                check_a_record_of_the_capacity_fits_alone(new(), 1000);
            }

            #[test]
            fn order_is_first_in_first_out() {
                check_order_is_first_in_first_out(<$queue>::with_byte_capacity(100_000));
            }

            #[test]
            fn zero_length_records_are_kept() {
                check_zero_length_records_are_records(new());
            }

            #[test]
            fn the_queue_copies_in() {
                check_the_queue_copies_in(new());
            }

            #[test]
            fn the_queue_matches_a_model() {
                check_matches_a_model(<$queue>::with_byte_capacity(300), 300);
            }

            #[test]
            fn fits_after_discard_front_matches_discarding() {
                check_fits_after_discard_front_matches_discarding(|| {
                    <$queue>::with_byte_capacity(200)
                });
            }

            #[test]
            fn the_queue_does_not_keep_the_source() {
                check_the_queue_does_not_keep_the_source(new());
            }
        }
    };
}

generic_tests!(block, BlockRecordQueue<u32, 64>);
generic_tests!(boxed, BoxedRecordQueue<u32>);
generic_tests!(ring, RingRecordQueue<u32>);

#[test]
fn the_contiguous_queues_change_their_front_in_place() {
    check_contiguous_front_mut_changes_are_seen(BlockRecordQueue::<u32, 64>::new(1000));
    check_contiguous_front_mut_changes_are_seen(BoxedRecordQueue::<u32>::new(1000));
}

#[test]
fn an_appending_writer_adds_to_the_end_of_the_vector() {
    let mut vec = Vec::with_capacity(16);
    vec.push(0);
    let mut writer = RecordWriter::appending(&mut vec, 5);
    assert_eq!(writer.remaining(), 5);
    writer.put_slice(&[1, 2]).unwrap();
    writer.put(Bytes::from_static(&[3])).unwrap();
    assert_eq!(writer.remaining(), 2);
    let error = writer.put_slice(&[9; 3]).unwrap_err();
    assert_eq!((error.remaining(), error.attempted()), (2, 3));
    assert_eq!(writer.remaining(), 2);
    writer.put_slice(&[4, 5]).unwrap();
    assert_eq!(writer.remaining(), 0);
    assert_eq!(vec, [0, 1, 2, 3, 4, 5]);
}

#[test]
fn a_segment_writer_fills_the_first_segment_then_the_second() {
    let mut first = [0u8; 3];
    let mut second = [0u8; 4];
    let mut writer = RecordWriter::segments(&mut first, &mut second);
    assert_eq!(writer.remaining(), 7);
    writer.put_slice(&[1, 2]).unwrap();
    // one write that crosses from the first segment into the second
    writer.put_slice(&[3, 4, 5]).unwrap();
    assert_eq!(writer.remaining(), 2);
    writer.put(Buf::chain(&[6u8][..], &[7u8][..])).unwrap();
    assert_eq!(writer.remaining(), 0);
    writer.put_slice(&[]).unwrap();
    assert_eq!(first, [1, 2, 3]);
    assert_eq!(second, [4, 5, 6, 7]);
}

#[test]
fn a_segment_writer_with_an_empty_first_segment_writes_the_second() {
    let mut second = [0u8; 2];
    let mut writer = RecordWriter::segments(&mut [], &mut second);
    writer.put_slice(&[1, 2]).unwrap();
    assert_eq!(second, [1, 2]);
}

#[test]
fn an_overflowing_put_writes_nothing_and_keeps_the_source() {
    let mut first = [0u8; 2];
    let mut second = [0u8; 1];
    let mut writer = RecordWriter::segments(&mut first, &mut second);
    let mut source: &[u8] = &[1, 2, 3, 4];
    let error = writer.put(&mut source).unwrap_err();
    assert_eq!((error.remaining(), error.attempted()), (3, 4));
    assert_eq!(source, [1, 2, 3, 4]);
    assert_eq!(writer.remaining(), 3);
    assert_eq!(
        error.to_string(),
        "4 bytes do not fit in the 3 bytes left of the record"
    );
    assert_eq!(first, [0; 2]);
    assert_eq!(second, [0; 1]);
}

struct NoDebug;

#[test]
fn push_errors_give_the_meta_back_and_need_nothing_of_it() {
    fn is_error<E: core::error::Error>(_: &E) {}

    let full = RecordPushError::Full {
        meta: NoDebug,
        len: 9,
    };
    is_error(&full);
    assert_eq!(
        full.to_string(),
        "a record of 9 bytes would pass the byte capacity of the queue"
    );
    assert_eq!(format!("{full:?}"), "Full { len: 9, .. }");
    let _: NoDebug = full.into_meta();
    let incomplete = RecordPushError::Incomplete {
        meta: NoDebug,
        len: 9,
        written: 4,
    };
    assert_eq!(
        incomplete.to_string(),
        "a record of 9 bytes was filled with only 4 bytes"
    );
    assert_eq!(
        format!("{incomplete:?}"),
        "Incomplete { len: 9, written: 4, .. }"
    );
    let _: NoDebug = incomplete.into_meta();
}
