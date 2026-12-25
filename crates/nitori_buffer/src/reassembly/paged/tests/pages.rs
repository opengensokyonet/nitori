//! How a paged buffer keeps, copies and hands out its pages, for a page
//! size each test names, with any offset type.

use alloc::vec::Vec;

use bytes::Buf;

use super::{TestOffset, data, off, page_address, put, read_all, read_end};
use crate::reassembly::ReassemblyBuffer;
use crate::reassembly::paged::PagedReassemblyBuffer;

const MAX: u64 = 1 << 40;

/// One write across three pages: the two full ones are handed out whole,
/// the last one copied.
pub(super) fn input_across_pages<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    put(&mut buffer, 0, 130);
    assert_eq!(buffer.held_page_count(), 3);
    let lengths: Vec<_> = core::iter::from_fn(|| buffer.read_chunk(off(MAX)))
        .map(|chunk| chunk.remaining())
        .collect();
    assert_eq!(lengths, [64, 64, 2]);
    assert_eq!(read_end(&buffer), 130);
    // The last page is not full and stays for the rest of its bytes.
    assert_eq!(buffer.held_page_count(), 1);
    put(&mut buffer, 130, 62);
    assert_eq!(buffer.read_chunk(off(MAX)).unwrap().remaining(), 62);
    assert_eq!(buffer.held_page_count(), 0);
}

/// Out-of-order and overlapping writes whose repeated bytes agree read back
/// as one run.
pub(super) fn out_of_order_overlapping_writes<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    for (offset, len) in [(150, 50), (40, 100), (0, 50), (120, 40), (130, 70)] {
        put(&mut buffer, offset, len);
    }
    assert_eq!(buffer.held_len(), 200);
    assert_eq!(buffer.held_page_count(), 4);
    assert_eq!(read_all(&mut buffer, MAX), data(0, 200));
}

/// The contiguous end stops at a hole, within a page and across pages, and
/// moves past it once the hole is filled.
pub(super) fn contiguous_end_stops_at_a_hole<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 16>::new();
    put(&mut buffer, 0, 10);
    put(&mut buffer, 11, 40);
    let mut out = Vec::new();
    assert_eq!(buffer.read_into(off(MAX), &mut out), 10);
    assert!(buffer.read_chunk(off(MAX)).is_none());
    assert_eq!(read_end(&buffer), 10);
    // A hole at a page boundary.
    put(&mut buffer, 52, 20);
    put(&mut buffer, 10, 1);
    assert_eq!(buffer.read_into(off(MAX), &mut out), 41);
    assert_eq!(out, data(0, 51));
    put(&mut buffer, 51, 1);
    assert_eq!(read_all(&mut buffer, MAX), data(51, 21));
}

/// A peer writing every other byte fills no page until the gaps arrive, and
/// the pages stay bounded by the range written.
pub(super) fn every_other_byte<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    for at in (1..256).step_by(2) {
        put(&mut buffer, at, 1);
    }
    assert_eq!(buffer.held_page_count(), 4);
    assert!(buffer.read_chunk(off(MAX)).is_none());
    for at in (0..256).step_by(2) {
        put(&mut buffer, at, 1);
    }
    let mut out = Vec::new();
    assert_eq!(buffer.read_into(off(MAX), &mut out), 256);
    assert_eq!(out, data(0, 256));
    assert_eq!(buffer.held_page_count(), 0);
}

/// A full page is handed out whole: the chunk is the page's own memory,
/// starting at the read position.
pub(super) fn full_page_is_handed_out_without_copying<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    put(&mut buffer, 0, 128);
    let first = page_address(&buffer, 0);
    let second = page_address(&buffer, 1);

    let chunk = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(chunk.chunk().as_ptr(), first);
    assert_eq!(&*chunk, &data(0, 64)[..]);

    // Read part of the second page first: the rest is still handed out
    // whole, from the read position.
    let mut out = [0u8; 10];
    assert_eq!(buffer.read_into(off(MAX), &mut &mut out[..]), 10);
    let chunk = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(chunk.chunk().as_ptr(), second.wrapping_add(10));
    assert_eq!(&*chunk, &data(74, 54)[..]);
    assert_eq!(buffer.held_page_count(), 0);
}

/// Data of a page that is not full, or cut by the limit, is copied and the
/// page stays.
pub(super) fn page_that_is_not_full_is_copied<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    put(&mut buffer, 0, 10);
    let page = page_address(&buffer, 0);
    let chunk = buffer.read_chunk(off(MAX)).unwrap();
    assert_ne!(chunk.chunk().as_ptr(), page);
    assert_eq!(&*chunk, &data(0, 10)[..]);
    assert_eq!(buffer.held_page_count(), 1);

    // Now full, but the limit cuts it: copied again.
    put(&mut buffer, 10, 54);
    let chunk = buffer.read_chunk(off(20)).unwrap();
    assert_ne!(chunk.chunk().as_ptr(), page.wrapping_add(10));
    assert_eq!(&*chunk, &data(10, 10)[..]);
    // Without the limit, the rest of the page goes whole.
    let chunk = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(chunk.chunk().as_ptr(), page.wrapping_add(20));
    assert_eq!(&*chunk, &data(20, 44)[..]);
}

/// `read_into` copies across pages and stops at the target's room; full
/// pages read to their end leave the buffer.
pub(super) fn read_into_across_pages<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 8>::new();
    put(&mut buffer, 0, 30);
    assert_eq!(buffer.held_page_count(), 4);
    let mut small = [0u8; 13];
    assert_eq!(buffer.read_into(off(MAX), &mut &mut small[..]), 13);
    assert_eq!(&small[..], &data(0, 13)[..]);
    assert_eq!(buffer.held_page_count(), 3);
    let mut out = Vec::new();
    assert_eq!(buffer.read_into(off(MAX), &mut out), 17);
    assert_eq!(out, data(13, 17));
    // [24, 30) of the last page: not full, still held.
    assert_eq!(buffer.held_page_count(), 1);
    put(&mut buffer, 30, 2);
    let mut out = Vec::new();
    assert_eq!(buffer.read_into(off(MAX), &mut out), 2);
    assert_eq!(buffer.held_page_count(), 0);
}

/// Releasing drops the pages above the release point and those left with
/// nothing to read.
pub(super) fn release_drops_pages<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 16>::new();
    put(&mut buffer, 0, 100);
    assert_eq!(buffer.held_page_count(), 7);
    buffer.release_from(off(40));
    assert_eq!(buffer.held_page_count(), 3);
    assert_eq!(read_all(&mut buffer, MAX), data(0, 40));

    let mut buffer = PagedReassemblyBuffer::<O, 16>::new();
    put(&mut buffer, 0, 10);
    put(&mut buffer, 50, 10);
    buffer.release_from(off(52));
    assert_eq!(buffer.held_page_count(), 2);
    // Page 3 keeps nothing below 50.
    buffer.release_from(off(50));
    assert_eq!(buffer.held_page_count(), 1);
    // Release below the read position releases from the read position:
    // the page at it has nothing left to read and goes.
    assert_eq!(read_all(&mut buffer, MAX), data(0, 10));
    buffer.release_from(off(0));
    assert_eq!(buffer.held_page_count(), 0);
    // A page made again at the read position counts what was read as
    // written, so it is full once the rest arrives.
    put(&mut buffer, 10, 6);
    let chunk = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(&*chunk, &data(10, 6)[..]);
    assert_eq!(buffer.held_page_count(), 0);
}

/// Taking all that remains of a chunk as `Bytes` keeps its memory.
pub(super) fn chunk_into_bytes_without_copying<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 64>::new();
    put(&mut buffer, 0, 64);
    let mut out = [0u8; 4];
    buffer.read_into(off(MAX), &mut &mut out[..]);
    let mut chunk = buffer.read_chunk(off(MAX)).unwrap();
    let address = chunk.chunk().as_ptr();
    chunk.advance(2);
    let head = chunk.copy_to_bytes(8);
    assert_eq!(head, data(6, 8));
    let rest = chunk.copy_to_bytes(chunk.remaining());
    assert_eq!(rest.as_ptr(), address.wrapping_add(10));
    assert_eq!(rest, data(14, 50));
    assert!(!chunk.has_remaining());
}

/// A page of one byte is full with its byte; reads and releases work at
/// every offset, including a release that has no page above it.
pub(super) fn pages_of_one_byte<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 1>::new();
    put(&mut buffer, 3, 4);
    put(&mut buffer, 0, 3);
    assert_eq!(buffer.held_page_count(), 7);
    buffer.release_from(off(5));
    assert_eq!(buffer.held_page_count(), 5);
    assert_eq!(read_all(&mut buffer, MAX), data(0, 5));
    assert_eq!(buffer.held_page_count(), 0);
    buffer.release_from(off(MAX));
    put(&mut buffer, 5, 2);
    assert_eq!(read_all(&mut buffer, MAX), data(5, 2));
}

/// A run of 512 bytes or more that ends within its page is cut off it, one
/// that is shorter is copied, and one that reaches the end takes the page.
pub(super) fn a_long_run_is_cut_off_its_page<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 4096>::new();
    put(&mut buffer, 0, 600);
    let page = page_address(&buffer, 0);
    let first = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(first.chunk().as_ptr(), page);
    assert_eq!(buffer.held_page_count(), 1);

    put(&mut buffer, 600, 511);
    let short = buffer.read_chunk(off(MAX)).unwrap();
    assert_ne!(short.chunk().as_ptr(), page.wrapping_add(600));

    // What was read before is skipped, and the limit cuts too.
    put(&mut buffer, 1111, 1500);
    let mut out = [0u8; 9];
    assert_eq!(buffer.read_into(off(MAX), &mut &mut out[..]), 9);
    let second = buffer.read_chunk(off(1120 + 512)).unwrap();
    assert_eq!(second.chunk().as_ptr(), page.wrapping_add(1120));
    assert_eq!(second.remaining(), 512);

    put(&mut buffer, 2611, 4096 - 2611);
    let last = buffer.read_chunk(off(MAX)).unwrap();
    assert_eq!(last.chunk().as_ptr(), page.wrapping_add(1632));
    assert_eq!(buffer.held_page_count(), 0);

    // Each block keeps its bytes, whatever was written behind it.
    assert_eq!(&*first, &data(0, 600)[..]);
    assert_eq!(&*short, &data(600, 511)[..]);
    assert_eq!(&out[..], &data(1111, 9)[..]);
    assert_eq!(&*second, &data(1120, 512)[..]);
    assert_eq!(&*last, &data(1632, 4096 - 1632)[..]);
    let mut second = second;
    assert_eq!(second.copy_to_bytes(512).as_ptr(), page.wrapping_add(1120));
}

/// Data with a gap, repeated data and a release behind bytes that were cut
/// off are kept as in a whole page.
pub(super) fn a_page_is_filled_behind_what_was_cut_off<O: TestOffset>() {
    let mut buffer = PagedReassemblyBuffer::<O, 4096>::new();
    put(&mut buffer, 0, 1000);
    put(&mut buffer, 1500, 100);
    let mut held = Vec::new();
    held.push(buffer.read_chunk(off(MAX)).unwrap());
    assert_eq!(held[0].remaining(), 1000);
    assert_eq!(buffer.held_len(), 100);
    // The gap, over what was cut off and what is there.
    put(&mut buffer, 900, 650);
    assert_eq!(buffer.held_len(), 600);
    held.push(buffer.read_chunk(off(MAX)).unwrap());
    assert_eq!(held[1].remaining(), 600);

    put(&mut buffer, 1600, 1400);
    buffer.release_from(off(2200));
    put(&mut buffer, 2300, 700);
    held.push(buffer.read_chunk(off(MAX)).unwrap());
    assert_eq!(held[2].remaining(), 600);
    // All that is left is released: the page goes, and is made again.
    buffer.release_from(off(0));
    assert_eq!(buffer.held_page_count(), 0);
    put(&mut buffer, 2200, 4096 - 2200);
    held.push(buffer.read_chunk(off(MAX)).unwrap());
    assert_eq!(buffer.held_page_count(), 0);
    let read: Vec<u8> = held.iter().flat_map(|chunk| chunk.to_vec()).collect();
    assert_eq!(read, data(0, 4096));
}
