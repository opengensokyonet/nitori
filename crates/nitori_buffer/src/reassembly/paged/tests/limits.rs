//! The largest offsets: the end of data can be as large as the offset type
//! holds, which for `u64` is `u64::MAX`, and no page arithmetic may pass it.
//! The last page of `u64` offsets ends past `u64::MAX`.

use alloc::{string::ToString, vec::Vec};

use bytes::{BufMut, BytesMut};

use super::{TestOffset, contiguous_end, data, off, put, read_all, read_end};
use crate::reassembly::ReassemblyBuffer;
use crate::reassembly::paged::PagedReassemblyBuffer;

/// Data that ends exactly at the largest offset is written, and so is
/// empty data at that offset.
pub(super) fn the_largest_end_can_be_written<O: TestOffset, const S: usize>() {
    let max = O::MAX;
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, max - 10, 10);
    assert_eq!(buffer.held_len(), 10);
    buffer.write(off(max), &[]).unwrap();
    assert_eq!(buffer.held_len(), 10);
    // Not contiguous from offset 0.
    assert!(buffer.read_chunk(off(max)).is_none());
}

/// An end one byte past the largest offset is refused, whatever the offset
/// the data starts at, and none of the data is written.
pub(super) fn an_end_past_the_largest_offset_is_refused<O: TestOffset, const S: usize>() {
    let max = O::MAX;
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, max - 10, 10);
    let pages = buffer.held_page_count();
    for (offset, len) in [(max - 5, 6), (max, 1), (max - 20, 21)] {
        let error = buffer.write(off(offset), &data(offset, len)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the end of the data cannot be represented as an offset"
        );
        assert_eq!(buffer.held_len(), 10);
        assert_eq!(buffer.held_page_count(), pages);
    }

    // Data that would have been readable is not partly written either.
    let mut buffer = PagedReassemblyBuffer::<O, S>::starting_at(max - 5);
    buffer.write(off(max - 5), &data(max - 5, 6)).unwrap_err();
    assert!(buffer.read_chunk(off(max)).is_none());
    assert_eq!(buffer.held_page_count(), 0);
    assert_eq!(read_end(&buffer), max - 5);
}

/// Reading hands out the data below the largest offset, in the pieces the
/// limits cut it into, and the read position reaches the largest offset.
pub(super) fn data_below_the_largest_offset_reads_back<O: TestOffset, const S: usize>() {
    let max = O::MAX;
    let base = max - 300;
    let mut buffer = PagedReassemblyBuffer::<O, S>::starting_at(base);
    put(&mut buffer, base + 150, 150);
    assert!(buffer.read_chunk(off(max)).is_none());
    put(&mut buffer, base, 157);
    assert_eq!(contiguous_end(&buffer), max);
    let mut out = Vec::new();
    for limit in [base + 1, base + 17, base + 100, max] {
        out.extend(read_all(&mut buffer, limit));
        assert!(read_end(&buffer) <= limit);
    }
    assert_eq!(out, data(base, 300));
    assert_eq!(read_end(&buffer), max);
    // The page of the last byte below `max` is not full: byte `max` was
    // not written.
    assert_eq!(buffer.held_page_count(), 1);
    // Old data and empty data at the read position change nothing.
    put(&mut buffer, max - 1, 1);
    buffer.write(off(max), &[]).unwrap();
    assert_eq!(buffer.held_len(), 0);
    assert!(buffer.read_chunk(off(max)).is_none());
}

pub(super) fn read_into_below_the_largest_offset<O: TestOffset, const S: usize>() {
    let max = O::MAX;
    let mut buffer = PagedReassemblyBuffer::<O, S>::starting_at(max - 100);
    put(&mut buffer, max - 100, 100);
    let mut out = Vec::new();
    loop {
        let mut target = BytesMut::new().limit(33);
        let copied = buffer.read_into(off(max), &mut target);
        out.extend_from_slice(&target.into_inner());
        if copied == 0 {
            break;
        }
    }
    assert_eq!(out, data(max - 100, 100));
    assert_eq!(read_end(&buffer), max);
    assert_eq!(buffer.read_into(off(max), &mut Vec::new()), 0);
}

/// Releasing at and around the largest offset keeps the data below the
/// release point, and the released range can be written again.
pub(super) fn release_near_the_largest_offset<O: TestOffset, const S: usize>() {
    let max = O::MAX;
    let mut buffer = PagedReassemblyBuffer::<O, S>::new();
    put(&mut buffer, max - 9, 9);
    buffer.release_from(off(max));
    assert_eq!(buffer.held_len(), 9);
    buffer.release_from(off(max - 4));
    assert_eq!(buffer.held_len(), 5);
    buffer.release_from(off(max - 9));
    assert_eq!(buffer.held_len(), 0);
    assert_eq!(buffer.held_page_count(), 0);
    put(&mut buffer, max - 9, 9);
    assert_eq!(buffer.held_len(), 9);
    buffer.release_from(off(0));
    assert_eq!(buffer.held_page_count(), 0);
}

/// With the read position at the largest offset nothing more can be held.
pub(super) fn nothing_is_stored_at_a_read_end_of_the_largest_offset<
    O: TestOffset,
    const S: usize,
>() {
    let max = O::MAX;
    let mut buffer = PagedReassemblyBuffer::<O, S>::starting_at(max);
    put(&mut buffer, max - 5, 5);
    buffer.write(off(max), &[]).unwrap();
    buffer.write(off(max), &[1]).unwrap_err();
    assert_eq!(buffer.held_page_count(), 0);
    assert!(buffer.read_chunk(off(max)).is_none());
    assert_eq!(buffer.read_into(off(max), &mut Vec::new()), 0);
    buffer.release_from(off(max));
    buffer.release_from(off(0));
    assert_eq!(read_end(&buffer), max);
}
