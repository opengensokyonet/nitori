//! The contract of [`ReassemblyBuffer`] as it holds for a paged buffer of
//! any page size, with any offset type.

use alloc::vec::Vec;

use bytes::{Buf, BufMut, BytesMut};

use super::{TestOffset, contiguous_end, data, off, put, read_all, read_end};
use crate::reassembly::ReassemblyBuffer;
use crate::reassembly::paged::PagedReassemblyBuffer;

/// [100, 200), then [0, 100): data becomes contiguous only with the second
/// write; everything is handed out once 200 is read.
pub(super) fn out_of_order_then_fill<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 100, 100);
    assert!(buffer.read_chunk(off(u64::MAX >> 2)).is_none());
    assert_eq!(read_end(&buffer), 0);

    put(&mut buffer, 0, 100);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 200));
    assert_eq!(read_end(&buffer), 200);
    assert_eq!(buffer.held_len(), 0);
}

/// [512, 768) then [0, 256): the readable end is 256 while data up to 768
/// is held.
pub(super) fn readable_end_stops_at_the_first_gap<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 512, 256);
    put(&mut buffer, 0, 256);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 256));
    assert_eq!(read_end(&buffer), 256);
    assert_eq!(buffer.held_len(), 256);
}

/// The contiguous end moves over a gap once it is filled, stays while the
/// data below it is read, and moves back only when that data is released.
pub(super) fn the_contiguous_end_follows_writes_and_releases_but_not_reads<
    O: TestOffset,
    const S: usize,
>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    assert_eq!(contiguous_end(&buffer), 0);
    put(&mut buffer, 100, 100);
    assert_eq!(contiguous_end(&buffer), 0);
    put(&mut buffer, 0, 40);
    assert_eq!(contiguous_end(&buffer), 40);
    put(&mut buffer, 40, 60);
    assert_eq!(contiguous_end(&buffer), 200);

    assert_eq!(read_all(&mut buffer, 70), data(0, 70));
    assert_eq!(contiguous_end(&buffer), 200);
    buffer.release_from(off(300));
    assert_eq!(contiguous_end(&buffer), 200);
    buffer.release_from(off(120));
    assert_eq!(contiguous_end(&buffer), 120);
    // A release below the read position goes no lower than it.
    buffer.release_from(off(10));
    assert_eq!(contiguous_end(&buffer), 70);
    put(&mut buffer, 70, 30);
    assert_eq!(contiguous_end(&buffer), 100);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(70, 30));
    assert_eq!(contiguous_end(&buffer), 100);
}

/// Releasing the tail leaves the data below it to read.
pub(super) fn release_keeps_the_data_below<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 768);
    buffer.release_from(off(256));
    assert_eq!(buffer.held_len(), 256);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 256));
}

pub(super) fn shorter_duplicate_does_not_replace_longer_data<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    buffer.write(off(0), &[0xee; 50]).unwrap();
    assert_eq!(buffer.held_len(), 100);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 100));
}

pub(super) fn overlapping_writes_store_only_uncovered_pieces<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 10, 10);
    put(&mut buffer, 30, 10);
    // Covers both pieces and the gaps around them, with different bytes.
    buffer.write(off(0), &[0xee; 50]).unwrap();
    assert_eq!(buffer.held_len(), 50);
    let read = read_all(&mut buffer, 1 << 40);
    assert_eq!(&read[..10], &[0xee; 10]);
    assert_eq!(&read[10..20], &data(10, 10)[..]);
    assert_eq!(&read[20..30], &[0xee; 10]);
    assert_eq!(&read[30..40], &data(30, 10)[..]);
    assert_eq!(&read[40..], &[0xee; 10]);
}

/// With nothing held the read position still filters old duplicates.
pub(super) fn delivered_data_is_not_stored_again<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    assert_eq!(read_all(&mut buffer, 1 << 40).len(), 100);
    put(&mut buffer, 0, 100);
    put(&mut buffer, 50, 60);
    assert_eq!(buffer.held_len(), 10);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(100, 10));
}

pub(super) fn reads_stop_at_the_limit<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    // A chunk ends at a page boundary too: small pages take several.
    assert_eq!(read_all(&mut buffer, 30), data(0, 30));
    assert!(buffer.read_chunk(off(30)).is_none());

    let mut target = [0u8; 50];
    let mut slice = &mut target[..];
    assert_eq!(buffer.read_into(off(60), &mut slice), 30);
    assert_eq!(&target[..30], &data(30, 30)[..]);
    assert_eq!(read_end(&buffer), 60);

    let mut small = [0u8; 7];
    let mut slice = &mut small[..];
    assert_eq!(buffer.read_into(off(1 << 40), &mut slice), 7);
    assert_eq!(&small[..], &data(60, 7)[..]);
    let mut rest = Vec::new();
    assert_eq!(buffer.read_into(off(1 << 40), &mut rest), 33);
    assert_eq!(rest, data(67, 33));
}

/// A limit at or below the read position hands out nothing, however much is
/// held.
pub(super) fn a_limit_not_above_the_read_end_hands_out_nothing<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    assert!(buffer.read_chunk(off(0)).is_none());
    assert_eq!(buffer.read_into(off(0), &mut Vec::new()), 0);
    assert_eq!(read_all(&mut buffer, 30), data(0, 30));
    for limit in [0, 10, 29, 30] {
        assert!(buffer.read_chunk(off(limit)).is_none());
        assert_eq!(buffer.read_into(off(limit), &mut Vec::new()), 0);
    }
    assert_eq!(read_end(&buffer), 30);
    assert_eq!(buffer.held_len(), 70);
}

pub(super) fn read_into_spans_writes<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 10);
    put(&mut buffer, 10, 10);
    put(&mut buffer, 30, 10);
    let mut out = Vec::new();
    assert_eq!(buffer.read_into(off(1 << 40), &mut out), 20);
    assert_eq!(out, data(0, 20));
}

pub(super) fn release_truncates_straddling_data<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    put(&mut buffer, 150, 100);
    buffer.release_from(off(50));
    assert_eq!(buffer.held_len(), 50);
    // The buffer keeps accepting data above the release point.
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 50));
}

/// A release point below the read position counts as the read position:
/// what is held from there on goes, what was read stays read.
pub(super) fn release_below_the_read_end_counts_as_the_read_end<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 100);
    assert_eq!(read_all(&mut buffer, 40), data(0, 40));
    buffer.release_from(off(10));
    assert_eq!(read_end(&buffer), 40);
    assert_eq!(buffer.held_len(), 0);
    assert!(buffer.read_chunk(off(1 << 40)).is_none());
    // The released range can arrive again, and what was read does not.
    put(&mut buffer, 0, 100);
    assert_eq!(buffer.held_len(), 60);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(40, 60));
}

/// Released data inside a page can arrive again and be read.
pub(super) fn released_range_can_be_written_again<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 64);
    buffer.release_from(off(20));
    put(&mut buffer, 10, 30);
    assert_eq!(read_all(&mut buffer, 1 << 40), data(0, 40));
}

/// Every chunk and every `read_into` moves the read position by exactly the
/// bytes it hands out, and no chunk is empty.
pub(super) fn chunks_are_not_empty_and_the_read_end_follows_them<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, 0, 300);
    let mut seen = Vec::new();
    for step in 0..40 {
        let before = read_end(&buffer);
        let limit = before + 1 + step * 3;
        if step % 2 == 0 {
            let Some(chunk) = buffer.read_chunk(off(limit)) else {
                break;
            };
            assert!(chunk.has_remaining());
            assert_eq!(read_end(&buffer), before + chunk.remaining() as u64);
            assert!(read_end(&buffer) <= limit);
            seen.extend_from_slice(&chunk);
        } else {
            let mut target = BytesMut::new().limit(5 + step as usize);
            let copied = buffer.read_into(off(limit), &mut target);
            assert_eq!(read_end(&buffer), before + copied as u64);
            assert!(read_end(&buffer) <= limit);
            seen.extend_from_slice(&target.into_inner());
        }
    }
    seen.extend(read_all(&mut buffer, 1 << 40));
    assert_eq!(seen, data(0, 300));
}

pub(super) fn an_empty_write_changes_nothing<O: TestOffset, const S: usize>() {
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    buffer.write(off(5), &[]).unwrap();
    buffer.write(off(0), &[]).unwrap();
    assert_eq!(buffer.held_page_count(), 0);
    assert_eq!(buffer.held_len(), 0);
    assert!(buffer.read_chunk(off(1 << 40)).is_none());
}
