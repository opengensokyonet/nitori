//! A reassembly buffer that copies data into pages aligned to offsets.
//!
//! [`PagedReassemblyBuffer`] implements [`ReassemblyBuffer`]. Page `k` holds
//! the offsets `[k·S, (k+1)·S)`, where the page size `S` is a power of two
//! given as a const parameter, 16 KiB by default.
//!
//! Data is copied into the pages; the buffer keeps nothing of what it was
//! given. A buffer that kept slices of its input would keep the whole
//! allocation each slice was cut from, typically a received datagram's
//! buffer, for as long as the slice waits to be read: a peer sending one
//! byte at a time could make a small window hold many such allocations.
//! Copied into pages, the memory a buffer holds is bounded by the range of
//! offsets written, rounded out to whole pages, however the peer cuts its
//! data.
//!
//! A page read to its end is handed to the reader without copying, and leaves
//! the buffer. A run that ends within a page is cut off it, without copying
//! too, unless it is short: then it is copied out. All come as a
//! [`PageChunk`].

use alloc::collections::BTreeMap;
use core::{fmt, marker::PhantomData};

use bytes::BufMut;

use super::{OffsetOverflowError, OffsetOverflowSnafu, ReassemblyBuffer};
use page::Page;

mod chunk;
mod page;

pub use chunk::PageChunk;

#[cfg(test)]
mod tests;

/// The fewest bytes ending within a page that are cut off it rather than
/// copied: copying fewer costs less than what a block that shares the page
/// keeps of it.
const LEAST_CUT: usize = 512;

/// A [`ReassemblyBuffer`] that copies data into pages of `PAGE_SIZE` bytes
/// aligned to offsets.
///
/// Page `k` covers `[k·PAGE_SIZE, (k+1)·PAGE_SIZE)`; pages are kept by
/// number and made when data for them first arrives, from zeroed memory.
/// Each page records which of its bytes are written, so data already held is
/// never replaced by later input and the end of the contiguous data is
/// known. A page written from its start in order needs only where the written
/// bytes end; one with a gap keeps a bitmap until the gap is filled.
///
/// Reading takes the data from the read position up to the end of the
/// contiguous data, the `limit` given and the end of the page:
///
/// - [`read_chunk`](ReassemblyBuffer::read_chunk) hands out data that reaches
///   the end of the page with the page, without copying: what is left of the
///   page, from the read position on, is no longer the buffer's.
/// - It cuts data that ends before that off the page, without copying either,
///   if there are at least 512 bytes. The buffer keeps the rest of the page,
///   and data goes on arriving there. The two share the allocation, which
///   stays until every block cut from it is dropped and the buffer has let go
///   of the page: read to its end, released, or dropped with the buffer. A
///   block that is kept keeps `PAGE_SIZE` bytes.
/// - It copies less than that into a block of its own length.
/// - [`read_into`](ReassemblyBuffer::read_into) copies into the caller's
///   buffer.
///
/// Besides the pages the buffer keeps two numbers: the read position and the
/// end of the contiguous data. It keeps no record of which ranges arrived
/// beyond what reading needs.
///
/// The buffer works in `u64` inside: it implements
/// [`ReassemblyBuffer<O>`](ReassemblyBuffer) for an offset type `O` that
/// converts into `u64` and from `u64`. The offsets `O` can represent must be
/// all of `0..=max` for some `max`, as for an integer type or a variable
/// length integer, so that no offset below a representable one is lost. The
/// end of the data of a write, which may be `u64::MAX`, is where the page
/// arithmetic stops: it never goes past `u64::MAX`.
///
/// `PAGE_SIZE` must be a power of two; any other value, zero included, fails
/// to compile when the buffer is made:
///
/// ```compile_fail,E0080
/// let buffer = nitori_buffer::reassembly::paged::PagedReassemblyBuffer::<u64, 3000>::new();
/// ```
///
/// ```compile_fail,E0080
/// let buffer = nitori_buffer::reassembly::paged::PagedReassemblyBuffer::<u64, 0>::new();
/// ```
///
/// # Examples
///
/// ```
/// use bytes::Buf;
/// use nitori_buffer::reassembly::{ReassemblyBuffer, paged::PagedReassemblyBuffer};
///
/// let mut buffer = PagedReassemblyBuffer::<u64, 4096>::new();
/// buffer.write(5, b" world").unwrap();
/// // Nothing is contiguous from offset 0 yet.
/// assert!(buffer.read_chunk(u64::MAX).is_none());
/// buffer.write(0, b"hello").unwrap();
/// let chunk = buffer.read_chunk(u64::MAX).unwrap();
/// assert_eq!(chunk.chunk(), b"hello world");
/// assert_eq!(buffer.read_end(), 11);
/// ```
pub struct PagedReassemblyBuffer<O, const PAGE_SIZE: usize = 16384> {
    by_number: BTreeMap<u64, Page<PAGE_SIZE>>,
    /// The read position: every byte below it was handed out. An offset.
    read_end: u64,
    /// The first offset at or above the read position that is not written:
    /// the data below it, from the read position, can be read. An offset at
    /// most the largest end of data written, so at most `u64::MAX`.
    contiguous_end: u64,
    offset: PhantomData<fn() -> O>,
}

impl<O, const PAGE_SIZE: usize> PagedReassemblyBuffer<O, PAGE_SIZE> {
    /// Fails to compile unless `PAGE_SIZE` is a power of two, which excludes
    /// zero.
    const PAGE_SIZE_IS_POWER_OF_TWO: () = assert!(
        PAGE_SIZE.is_power_of_two(),
        "the page size must be a power of two"
    );

    /// Creates an empty buffer, with the read position at offset 0.
    #[must_use]
    pub fn new() -> Self {
        let () = Self::PAGE_SIZE_IS_POWER_OF_TWO;
        Self {
            by_number: BTreeMap::new(),
            read_end: 0,
            contiguous_end: 0,
            offset: PhantomData,
        }
    }

    /// The number of pages currently held.
    ///
    /// The buffer's payload memory is this many times `PAGE_SIZE`, plus a
    /// bitmap of one bit per byte, in whole 64-bit words, for each page with
    /// written bytes past one not written.
    #[must_use]
    pub fn held_page_count(&self) -> usize {
        self.by_number.len()
    }

    /// An empty buffer whose read position is `read_end`, to test offsets
    /// the reads would take a long time to reach.
    #[cfg(test)]
    fn starting_at(read_end: u64) -> Self {
        let mut buffer = Self::new();
        buffer.read_end = read_end;
        buffer.contiguous_end = read_end;
        buffer
    }

    /// The number of written bytes held at and above the read position.
    #[cfg(test)]
    fn held_len(&self) -> usize {
        let read_page = page_number::<PAGE_SIZE>(self.read_end);
        self.by_number
            .iter()
            .map(|(&number, page)| {
                let from = if number == read_page {
                    in_page::<PAGE_SIZE>(self.read_end)
                } else {
                    0
                };
                page.written_len_from(from)
            })
            .sum()
    }

    /// Writes `data`, which goes to `[start, start + len)` at or above the
    /// read position, into the bytes not written yet, and moves the
    /// contiguous end over what became contiguous. The end of the range is
    /// an offset, at most `u64::MAX`.
    fn write_above_read_end(&mut self, start: u64, data: &[u8]) {
        let read_page = page_number::<PAGE_SIZE>(self.read_end);
        let mut at = start;
        let mut rest = data;
        while !rest.is_empty() {
            let number = page_number::<PAGE_SIZE>(at);
            let from = in_page::<PAGE_SIZE>(at);
            let (head, tail) = rest.split_at(rest.len().min(PAGE_SIZE - from));
            // A new page at the read position counts the bytes before it as
            // written: they were handed out, and the page becomes full when
            // the rest arrives.
            let page = self.by_number.entry(number).or_insert_with(|| {
                Page::new(if number == read_page {
                    in_page::<PAGE_SIZE>(self.read_end)
                } else {
                    0
                })
            });
            page.write(from, head);
            // invariant: `at` stays at most the end of the data, which is an
            // offset; no page start or page end is computed here, which for
            // the last page would be past `u64::MAX`.
            at += head.len() as u64;
            rest = tail;
        }
        if (start..at).contains(&self.contiguous_end) {
            self.advance_contiguous_end();
        }
    }

    /// Moves the contiguous end over the written bytes that follow it.
    fn advance_contiguous_end(&mut self) {
        loop {
            let number = page_number::<PAGE_SIZE>(self.contiguous_end);
            let Some(page) = self.by_number.get(&number) else {
                return;
            };
            let until = page.written_until(in_page::<PAGE_SIZE>(self.contiguous_end));
            // The end of the contiguous data is an offset written, at most
            // `u64::MAX`, so it is never the end of the last page, which
            // would take the byte at `u64::MAX`; the sum does not overflow.
            let end = page_start::<PAGE_SIZE>(number).checked_add(until as u64);
            debug_assert!(end.is_some(), "the contiguous end passed u64::MAX");
            self.contiguous_end = end.unwrap_or(u64::MAX);
            if until < PAGE_SIZE {
                return;
            }
        }
    }

    /// Forgets the bytes at and above `end`, which is at or above the read
    /// position, and drops the pages left with nothing to read.
    fn release_above_read_end(&mut self, end: u64) {
        let number = page_number::<PAGE_SIZE>(end);
        let from = in_page::<PAGE_SIZE>(end);
        // The page of `end` and those above it leave the map. Taking the
        // page of `end` too, rather than finding the first page above it,
        // needs no `number + 1`, which is past `u64::MAX` for the last page
        // of a page size of one.
        let mut released = self.by_number.split_off(&number);
        if from != 0
            && let Some(mut page) = released.remove(&number)
        {
            page.unwrite_from(from);
            let readable_from = if number == page_number::<PAGE_SIZE>(self.read_end) {
                in_page::<PAGE_SIZE>(self.read_end)
            } else {
                0
            };
            if page.any_written_from(readable_from) {
                self.by_number.insert(number, page);
            }
        }
        self.contiguous_end = self.contiguous_end.min(end);
    }
}

impl<O, const PAGE_SIZE: usize> Default for PagedReassemblyBuffer<O, PAGE_SIZE> {
    fn default() -> Self {
        Self::new()
    }
}

impl<O, const PAGE_SIZE: usize> fmt::Debug for PagedReassemblyBuffer<O, PAGE_SIZE> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PagedReassemblyBuffer")
            .field("page_size", &PAGE_SIZE)
            .field("pages", &self.by_number.len())
            .field("read_end", &self.read_end)
            .field("contiguous_end", &self.contiguous_end)
            .finish()
    }
}

/// The number of the page that holds `offset`.
fn page_number<const S: usize>(offset: u64) -> u64 {
    offset >> S.trailing_zeros()
}

/// Where `offset` lies in its page.
fn in_page<const S: usize>(offset: u64) -> usize {
    // The value is below `S`, a `usize`.
    (offset & (S as u64 - 1)) as usize
}

/// The first offset of page `number`, for a page that exists: its first
/// offset is at most an offset written.
fn page_start<const S: usize>(number: u64) -> u64 {
    number << S.trailing_zeros()
}

/// The read position or the contiguous end `value` of a buffer, as an offset.
fn position<O: TryFrom<u64>>(value: u64) -> O {
    match O::try_from(value) {
        Ok(offset) => offset,
        // invariant: both positions are at most the end of data that `write`
        // found `O` can hold, and the offsets of `O` start at 0 without a
        // gap.
        Err(_) => unreachable!("a position of the buffer is not an offset"),
    }
}

impl<O, const PAGE_SIZE: usize> ReassemblyBuffer<O> for PagedReassemblyBuffer<O, PAGE_SIZE>
where
    O: Into<u64> + TryFrom<u64>,
{
    type Chunk = PageChunk;

    fn write(&mut self, offset: O, data: &[u8]) -> Result<(), OffsetOverflowError> {
        let offset: u64 = offset.into();
        // The end of the data, if `O` can hold it.
        let end = u64::try_from(data.len())
            .ok()
            .and_then(|len| offset.checked_add(len))
            .filter(|&end| O::try_from(end).is_ok());
        let Some(end) = end else {
            return OffsetOverflowSnafu.fail();
        };
        let start = offset.max(self.read_end);
        if start >= end {
            return Ok(());
        }
        // `start` is below `end`, so the part to skip is shorter than `data`.
        let skipped = usize::try_from(start - offset).unwrap_or(data.len());
        self.write_above_read_end(start, &data[skipped..]);
        Ok(())
    }

    fn read_end(&self) -> O {
        position(self.read_end)
    }

    fn contiguous_end(&self) -> O {
        position(self.contiguous_end)
    }

    fn read_chunk(&mut self, limit: O) -> Option<PageChunk> {
        let available = self.contiguous_end.min(limit.into());
        if available <= self.read_end {
            return None;
        }
        let number = page_number::<PAGE_SIZE>(self.read_end);
        let from = in_page::<PAGE_SIZE>(self.read_end);
        // invariant: the byte at the read position is written, so its page
        // is held.
        let Some(entry) = self.by_number.get_mut(&number) else {
            debug_assert!(false, "the page at the read position is missing");
            return None;
        };
        // The page covers `available` to its end if the data from the read
        // position on reaches past the page; `available - page start` is
        // computed without the page end, which can pass `u64::MAX`.
        let to = if available - page_start::<PAGE_SIZE>(number) >= PAGE_SIZE as u64 {
            PAGE_SIZE
        } else {
            in_page::<PAGE_SIZE>(available)
        };
        // At most `available`, so an offset.
        self.read_end += (to - from) as u64;
        if to < PAGE_SIZE {
            return Some(if to - from < LEAST_CUT {
                PageChunk::copied(entry.bytes(from, to))
            } else {
                PageChunk::cut(entry.cut_to(from, to))
            });
        }
        // Every byte of the page is written: those before the read position
        // were handed out, the rest are contiguous.
        debug_assert!(entry.is_full());
        let page = self.by_number.remove(&number)?;
        Some(PageChunk::cut(page.into_bytes(from)))
    }

    fn read_into<T: BufMut + ?Sized>(&mut self, limit: O, target: &mut T) -> usize {
        let available = self.contiguous_end.min(limit.into());
        let mut copied = 0;
        while target.has_remaining_mut() && self.read_end < available {
            let number = page_number::<PAGE_SIZE>(self.read_end);
            let from = in_page::<PAGE_SIZE>(self.read_end);
            // invariant: the byte at the read position is written, so its
            // page is held.
            let Some(page) = self.by_number.get(&number) else {
                debug_assert!(false, "the page at the read position is missing");
                break;
            };
            let page_room = PAGE_SIZE - from;
            let count = usize::try_from(available - self.read_end)
                .map_or(page_room, |run| run.min(page_room))
                .min(target.remaining_mut());
            let to = from + count;
            target.put_slice(page.bytes(from, to));
            if to == PAGE_SIZE {
                self.by_number.remove(&number);
            }
            // At most `available`, so an offset.
            self.read_end += count as u64;
            copied += count;
        }
        copied
    }

    fn release_from(&mut self, end: O) {
        self.release_above_read_end(Into::<u64>::into(end).max(self.read_end));
    }
}
