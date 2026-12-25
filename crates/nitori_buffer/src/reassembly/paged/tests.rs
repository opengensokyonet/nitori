//! Tests for the paged reassembly buffer.
//!
//! The contract and limit tests run with each offset type, `u64` and
//! [`Offset62`], and with page sizes of 16384, 64 and 8; the page tests
//! with each offset type and the page size they name.

use alloc::vec::Vec;
use core::fmt::Debug;

use bytes::Buf;

use super::PagedReassemblyBuffer;
use crate::reassembly::ReassemblyBuffer;

mod contract;
mod limits;
mod model;
mod pages;

/// A stand-in for a variable-length integer: the offsets `0` to `2^62 - 1`,
/// which the standalone `u64` offsets do not stop at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offset62(u64);

/// `u64` is above what an [`Offset62`] holds.
#[derive(Debug)]
struct AboveOffset62;

impl From<Offset62> for u64 {
    fn from(offset: Offset62) -> Self {
        offset.0
    }
}

impl TryFrom<u64> for Offset62 {
    type Error = AboveOffset62;

    fn try_from(value: u64) -> Result<Self, AboveOffset62> {
        if value < 1 << 62 {
            Ok(Self(value))
        } else {
            Err(AboveOffset62)
        }
    }
}

/// An offset type the tests run with.
trait TestOffset: Copy + Into<u64> + TryFrom<u64> + Debug {
    /// The largest offset the type holds.
    const MAX: u64;
}

impl TestOffset for u64 {
    const MAX: u64 = u64::MAX;
}

impl TestOffset for Offset62 {
    const MAX: u64 = (1 << 62) - 1;
}

/// The offset `value`, which the type holds.
fn off<O: TestOffset>(value: u64) -> O {
    match O::try_from(value) {
        Ok(offset) => offset,
        Err(_) => panic!("{value} is not an offset of the type"),
    }
}

/// The byte of the test data at `offset`.
fn byte_at(offset: u64) -> u8 {
    u8::try_from(offset % 251).unwrap()
}

/// `len` bytes whose values are their offsets modulo 251.
fn data(offset: u64, len: u64) -> Vec<u8> {
    (0..len).map(|at| byte_at(offset + at)).collect()
}

/// Writes `len` bytes of [`data`] at `offset`.
fn put<O: TestOffset, const S: usize>(
    buffer: &mut PagedReassemblyBuffer<O, S>,
    offset: u64,
    len: u64,
) {
    buffer.write(off(offset), &data(offset, len)).unwrap();
}

fn read_end<O: TestOffset, const S: usize>(buffer: &PagedReassemblyBuffer<O, S>) -> u64 {
    buffer.read_end().into()
}

fn contiguous_end<O: TestOffset, const S: usize>(buffer: &PagedReassemblyBuffer<O, S>) -> u64 {
    buffer.contiguous_end().into()
}

/// Everything `read_chunk` hands out below `limit`.
fn read_all<O: TestOffset, const S: usize>(
    buffer: &mut PagedReassemblyBuffer<O, S>,
    limit: u64,
) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(chunk) = buffer.read_chunk(off(limit)) {
        assert!(chunk.has_remaining(), "a chunk is never empty");
        out.extend_from_slice(&chunk);
    }
    out
}

/// Where the bytes of page `number` live.
fn page_address<O, const S: usize>(buffer: &PagedReassemblyBuffer<O, S>, number: u64) -> *const u8 {
    buffer.by_number[&number].bytes(0, S).as_ptr()
}

/// Runs each test of `$path`, which is generic over an offset type and a
/// page size, in module `$name` with each of them.
macro_rules! each_case {
    (mod $name:ident => $path:ident; $($test:ident),* $(,)?) => {
        mod $name {
            each_case!(@case u64_page_16384, u64, 16384, $path; $($test),*);
            each_case!(@case u64_page_64, u64, 64, $path; $($test),*);
            each_case!(@case u64_page_8, u64, 8, $path; $($test),*);
            each_case!(@case offset62_page_16384, super::super::Offset62, 16384, $path; $($test),*);
            each_case!(@case offset62_page_64, super::super::Offset62, 64, $path; $($test),*);
            each_case!(@case offset62_page_8, super::super::Offset62, 8, $path; $($test),*);
        }
    };
    (@case $module:ident, $offset:ty, $size:literal, $path:ident; $($test:ident),*) => {
        mod $module {
            $(
                #[test]
                fn $test() {
                    super::super::$path::$test::<$offset, $size>();
                }
            )*
        }
    };
}

/// Runs each test of `$path`, which is generic over an offset type, in
/// module `$name` with each of them.
macro_rules! each_offset {
    (mod $name:ident => $path:ident; $($test:ident),* $(,)?) => {
        mod $name {
            mod u64_offsets {
                $(
                    #[test]
                    fn $test() {
                        super::super::$path::$test::<u64>();
                    }
                )*
            }
            mod offset62 {
                $(
                    #[test]
                    fn $test() {
                        super::super::$path::$test::<super::super::Offset62>();
                    }
                )*
            }
        }
    };
}

each_case!(
    mod contract_cases => contract;
    out_of_order_then_fill,
    readable_end_stops_at_the_first_gap,
    the_contiguous_end_follows_writes_and_releases_but_not_reads,
    release_keeps_the_data_below,
    shorter_duplicate_does_not_replace_longer_data,
    overlapping_writes_store_only_uncovered_pieces,
    delivered_data_is_not_stored_again,
    reads_stop_at_the_limit,
    a_limit_not_above_the_read_end_hands_out_nothing,
    read_into_spans_writes,
    release_truncates_straddling_data,
    release_below_the_read_end_counts_as_the_read_end,
    released_range_can_be_written_again,
    chunks_are_not_empty_and_the_read_end_follows_them,
    an_empty_write_changes_nothing,
);

each_case!(
    mod limit_cases => limits;
    the_largest_end_can_be_written,
    an_end_past_the_largest_offset_is_refused,
    data_below_the_largest_offset_reads_back,
    read_into_below_the_largest_offset,
    release_near_the_largest_offset,
    nothing_is_stored_at_a_read_end_of_the_largest_offset,
);

each_offset!(
    mod page_cases => pages;
    input_across_pages,
    out_of_order_overlapping_writes,
    contiguous_end_stops_at_a_hole,
    every_other_byte,
    full_page_is_handed_out_without_copying,
    page_that_is_not_full_is_copied,
    read_into_across_pages,
    release_drops_pages,
    chunk_into_bytes_without_copying,
    a_long_run_is_cut_off_its_page,
    a_page_is_filled_behind_what_was_cut_off,
    pages_of_one_byte,
);

each_case!(
    mod model_cases => model;
    follows_the_model_from_zero,
    follows_the_model_near_the_largest_offset,
);

each_offset!(
    mod scaled_model_cases => model;
    follows_the_model_with_long_runs,
);
