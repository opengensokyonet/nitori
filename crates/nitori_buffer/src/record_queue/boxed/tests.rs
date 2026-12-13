//! Tests for the boxed record queue.

use super::*;

#[test]
fn the_boxed_queue_judges_the_capacity_by_the_record_lengths() {
    let mut queue = BoxedRecordQueue::<u32>::new(10);
    queue.push(1, &[1; 6]).unwrap();
    assert_eq!(queue.push(2, &[2; 5]).unwrap_err().into_meta(), 2);
    queue.push(3, &[3; 4]).unwrap();
    assert_eq!((queue.len(), queue.held_bytes()), (2, 10));
    assert_eq!(queue.discard_front(), Some(1));
    assert_eq!(queue.held_bytes(), 4);
    queue.push(4, &[4; 6]).unwrap();
    assert_eq!(queue.held_bytes(), 10);
}

#[test]
fn the_boxed_queue_hands_out_the_allocation() {
    let mut queue = BoxedRecordQueue::<u32>::new(100);
    queue.push(1, &[1, 2, 3, 4]).unwrap();
    let held = queue.records.front().unwrap().bytes.as_ptr();
    let record = queue.pop_front().unwrap();
    assert_eq!(&record.bytes[..], &[1, 2, 3, 4]);
    assert_eq!(record.bytes.as_ptr(), held);
    assert_eq!(queue.held_bytes(), 0);
}

#[test]
fn the_boxed_queue_does_not_overflow_near_usize_max() {
    let mut queue = BoxedRecordQueue::<u32>::new(usize::MAX);
    queue.held_bytes = usize::MAX - 2;
    assert_eq!(queue.push(1, &[1, 2, 3]).unwrap_err().into_meta(), 1);
    assert_eq!(queue.held_bytes(), usize::MAX - 2);
}

#[test]
fn the_boxed_queue_holds_the_record_lengths() {
    let mut queue = BoxedRecordQueue::<u32>::new(100);
    queue.push(1, &[1; 30]).unwrap();
    // an unfilled record holds nothing
    assert!(queue.push_with(2, 40, |_| {}).is_err());
    assert_eq!((queue.len(), queue.held_bytes()), (1, 30));
    queue.push(3, &[]).unwrap();
    assert_eq!(queue.held_bytes(), 30);
    queue.discard_front();
    queue.discard_front();
    assert_eq!((queue.len(), queue.held_bytes()), (0, 0));
}

#[test]
fn debug_shows_counts_and_not_bytes() {
    let mut boxed = BoxedRecordQueue::<u32>::new(1000);
    boxed.push(1, b"secret").unwrap();
    let text = alloc::format!("{boxed:?}");
    assert!(
        text.contains("len: 1") && text.contains("held_bytes: 6"),
        "{text}"
    );
    assert!(!text.contains("secret"));
}
