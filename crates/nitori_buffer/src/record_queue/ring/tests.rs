//! Tests for the ring record queue.

use alloc::{vec, vec::Vec};

use bytes::Buf;

use super::*;
use crate::record_queue::tests::{get, pop};

/// The pieces of the record at `index`, as its buffer holds them.
fn pieces_of(queue: &RingRecordQueue<u32>, index: usize) -> (Vec<u8>, Vec<u8>) {
    let record = queue.get(index).unwrap();
    (
        record.bytes.first_ref().to_vec(),
        record.bytes.last_ref().to_vec(),
    )
}

#[test]
fn nothing_is_allocated_until_a_record_is_written() {
    let mut queue = RingRecordQueue::<u32>::new(1000);
    assert_eq!(queue.held_bytes(), 0);
    queue.push(1, &[]).unwrap();
    assert_eq!((queue.len(), queue.held_bytes()), (1, 0));
    queue.push(2, &[7]).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    assert_eq!(pop(&mut queue), Some((1, vec![])));
    assert_eq!(pop(&mut queue), Some((2, vec![7])));
}

#[test]
fn a_record_that_reaches_the_end_continues_at_the_start() {
    let mut queue = RingRecordQueue::<u32>::new(100);
    queue.push(1, &[1; 40]).unwrap();
    queue.push(2, &[2; 20]).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    assert_eq!(queue.discard_front(), Some(1));
    // 4 bytes are left at the end of the buffer, and 40 free at its start
    queue.push(3, &(0..30).collect::<Vec<u8>>()).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    assert_eq!(queue.entries[1].start, 60);
    // the two pieces, which `get` gives as a chain
    let (first, second) = pieces_of(&queue, 1);
    assert_eq!(first, (0..4).collect::<Vec<u8>>());
    assert_eq!(second, (4..30).collect::<Vec<u8>>());
    assert_eq!(queue.get(1).unwrap().bytes.remaining(), 30);
    assert_eq!(get(&queue, 1), Some((3, (0..30).collect())));
    // a record that does not wrap has an empty second piece
    let (first, second) = pieces_of(&queue, 0);
    assert_eq!((first, second), (vec![2; 20], vec![]));
    // taking out copies the two pieces together
    assert_eq!(pop(&mut queue), Some((2, vec![2; 20])));
    assert_eq!(pop(&mut queue), Some((3, (0..30).collect())));
}

#[test]
fn a_record_ending_at_the_end_does_not_wrap() {
    let mut queue = RingRecordQueue::<u32>::new(100);
    queue.push(1, &[1; 44]).unwrap();
    queue.push(2, &[2; 20]).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    let (first, second) = pieces_of(&queue, 1);
    assert_eq!((first, second), (vec![2; 20], vec![]));
    // the next record starts at the beginning
    queue.discard_front();
    queue.push(3, &[3; 44]).unwrap();
    assert_eq!(queue.entries[1].start, 0);
    assert_eq!(get(&queue, 1), Some((3, vec![3; 44])));
}

#[test]
fn growing_moves_the_records_to_the_start_with_their_contents() {
    let mut queue = RingRecordQueue::<u32>::new(1000);
    queue.push(1, &[1; 40]).unwrap();
    queue.push(2, &[2; 20]).unwrap();
    queue.discard_front();
    queue.push(3, &[3; 30]).unwrap();
    // the third record wraps around the end of the 64 bytes
    assert_eq!(queue.entries[1].start, 60);
    assert_eq!(queue.held_bytes(), 64);
    // 50 live bytes and 40 more do not fit: the buffer doubles
    queue.push(4, &[4; 40]).unwrap();
    assert_eq!(queue.held_bytes(), 128);
    let starts: Vec<usize> = queue.entries.iter().map(|entry| entry.start).collect();
    assert_eq!(starts, [0, 20, 50]);
    assert_eq!(
        [get(&queue, 0), get(&queue, 1), get(&queue, 2)],
        [
            Some((2, vec![2; 20])),
            Some((3, vec![3; 30])),
            Some((4, vec![4; 40]))
        ]
    );
    // no record wraps now
    assert!((0..3).all(|index| pieces_of(&queue, index).1.is_empty()));
    assert_eq!(queue.held_bytes(), queue.buffer.len());
}

#[test]
fn the_buffer_doubles_up_to_the_byte_capacity_and_no_further() {
    let mut queue = RingRecordQueue::<u32>::new(300);
    queue.push(1, &[1; 64]).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    queue.push(2, &[2; 1]).unwrap();
    assert_eq!(queue.held_bytes(), 128);
    queue.push(3, &[3; 100]).unwrap();
    assert_eq!(queue.held_bytes(), 256);
    // 165 live bytes: 135 more fit, in a buffer that stops at the capacity,
    // and one more byte after that does not
    queue.push(4, &[4; 135]).unwrap();
    assert_eq!(queue.held_bytes(), 300);
    assert_eq!(queue.push(5, &[5]).unwrap_err().into_meta(), 5);
    assert_eq!(queue.held_bytes(), 300);
}

#[test]
fn a_first_record_the_size_of_the_capacity_allocates_the_capacity() {
    let mut queue = RingRecordQueue::<u32>::new(300);
    queue.push(1, &[1; 300]).unwrap();
    assert_eq!(queue.held_bytes(), 300);
    let mut small = RingRecordQueue::<u32>::new(10);
    small.push(1, &[1; 10]).unwrap();
    assert_eq!(small.held_bytes(), 10);
}

#[test]
fn space_of_taken_records_is_used_again_without_growing() {
    let mut queue = RingRecordQueue::<u32>::new(64);
    queue.push(1, &[1; 32]).unwrap();
    queue.push(2, &[2; 32]).unwrap();
    assert_eq!(queue.held_bytes(), 64);
    assert_eq!(queue.push(3, &[3; 1]).unwrap_err().into_meta(), 3);
    for round in 0..20u8 {
        let meta = u32::from(round) + 10;
        queue.discard_front();
        queue.push(meta, &[round; 32]).unwrap();
        assert_eq!(queue.held_bytes(), 64);
        assert!(queue.push(0, &[0]).is_err());
    }
    assert_eq!(get(&queue, 1), Some((29, vec![19; 32])));
}

#[test]
fn an_emptied_ring_starts_over_at_its_beginning() {
    let mut queue = RingRecordQueue::<u32>::new(100);
    queue.push(1, &[1; 50]).unwrap();
    queue.push(2, &[2; 10]).unwrap();
    queue.discard_front();
    queue.discard_front();
    assert!(queue.is_empty());
    // the buffer stays, and holds nothing live
    assert_eq!(queue.held_bytes(), 64);
    queue.push(3, &[3; 60]).unwrap();
    assert_eq!(queue.entries[0].start, 0);
    assert!(pieces_of(&queue, 0).1.is_empty());
}

#[test]
fn the_ring_does_not_overflow_near_usize_max() {
    let mut queue = RingRecordQueue::<u32>::new(usize::MAX);
    queue.live = usize::MAX - 2;
    assert_eq!(queue.push(1, &[1, 2, 3]).unwrap_err().into_meta(), 1);
}

#[test]
fn debug_shows_counts_and_not_bytes() {
    let mut queue = RingRecordQueue::<u32>::new(1000);
    queue.push(1, b"secret").unwrap();
    let text = alloc::format!("{queue:?}");
    assert!(
        text.contains("len: 1")
            && text.contains("live_bytes: 6")
            && text.contains("held_bytes: 64"),
        "{text}"
    );
    assert!(!text.contains("secret"));
}
