//! Byte storage that takes data at any offset and hands it out in order.
//!
//! A [`ReassemblyBuffer`] is the receiving end of a byte stream whose pieces
//! arrive out of order, overlapping or more than once, each at the offset it
//! belongs at. It holds what arrived above the read position, hands out the
//! bytes from the read position on while they are contiguous, and drops what
//! the holder no longer wants. It does not decide what the offsets mean: how
//! far the sender may go, which byte is the last one, which ranges arrived,
//! and when to throw everything away are the business of the code that holds
//! the buffer.
//!
//! The offset type `O` is the holder's own. The trait puts no bound on it;
//! an implementation names what it needs, such as a conversion to and from
//! `u64`.
//!
//! One implementation keeps the bytes in pages:
//!
//! - [`PagedReassemblyBuffer`](paged::PagedReassemblyBuffer) copies data
//!   into pages aligned to offsets. It hands out data that reaches the end
//!   of a page with the page, and cuts longer runs off it, without copying.
//!
//! A buffer takes `&mut self`; sharing one between tasks is up to the holder.

use bytes::{Buf, BufMut};
use snafu::Snafu;

pub mod paged;

/// The end of the data passed to [`ReassemblyBuffer::write`] cannot be
/// represented as an offset.
///
/// Nothing was written.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(crate)))]
#[snafu(display("the end of the data cannot be represented as an offset"))]
pub struct OffsetOverflowError;

/// Byte storage written at arbitrary offsets and read in order from the
/// read position, addressed by offsets of type `O`.
///
/// Data arrives in pieces, each [`write`](Self::write) at the offset of its
/// first byte. The buffer keeps the bytes it did not hold yet, and reading
/// hands out the bytes that are contiguous from the read position, which
/// [`read_end`](Self::read_end) reports. A byte above a gap waits for the
/// gap to be filled. The bytes are copied in, so the buffer holds none of
/// the memory the caller wrote from.
///
/// # Contract
///
/// - **Read position.** Every byte at an offset below
///   [`read_end`](Self::read_end) has been handed out, and no byte at or
///   above it has. The read position starts at offset 0 and never moves
///   back.
/// - **Contiguous end.** Every byte at an offset below
///   [`contiguous_end`](Self::contiguous_end) has been handed out or is
///   held, and the byte at it is not held. It is at or above `read_end`, and
///   equals it when nothing can be handed out. Only a release moves it back.
/// - **Reading.** [`read_chunk`](Self::read_chunk) and
///   [`read_into`](Self::read_into) hand out only data that is contiguous
///   from `read_end` and below the `limit` they are given, each byte at
///   most once. A chunk is never empty. `read_end` advances by exactly the
///   number of bytes handed out. A `limit` that is not above `read_end`
///   hands out nothing.
/// - **Duplicates.** Data written at offsets that were already handed out,
///   or that the buffer already holds, is ignored: a byte that is held is
///   never replaced, so a shorter duplicate does not replace longer held
///   data. A later write fills only the offsets that are neither held nor
///   handed out.
/// - **Release.** [`release_from(end)`](Self::release_from) drops the held
///   data at and above `end`. Data below `end` can still be handed out. An
///   `end` below `read_end` counts as `read_end`. The dropped offsets hold
///   nothing afterwards, so data written there later is kept again, and
///   `contiguous_end` is at most `end` until then.
/// - **Offsets.** [`write`](Self::write) fails with [`OffsetOverflowError`]
///   when the end of the data, `offset + data.len()`, is not an offset `O`
///   can hold, and then writes nothing. No other input makes an
///   implementation panic.
///
/// The buffer keeps nothing beyond this: it has no count of how much data
/// has arrived, no final size and no state for being destroyed. A holder
/// that needs them keeps them next to the buffer.
pub trait ReassemblyBuffer<O> {
    /// The block type [`read_chunk`](Self::read_chunk) hands out, owned by
    /// whoever took it.
    type Chunk: Buf;

    /// Takes `data`, the bytes from `offset` on.
    ///
    /// Bytes that were already handed out or are already held are ignored.
    /// Writing nothing, `data` empty, always succeeds.
    ///
    /// # Errors
    ///
    /// [`OffsetOverflowError`] when `offset + data.len()` is not an offset
    /// `O` can hold. Nothing is written.
    fn write(&mut self, offset: O, data: &[u8]) -> Result<(), OffsetOverflowError>;

    /// How far data has been handed out: every byte below this offset has
    /// been, none at or above it.
    fn read_end(&self) -> O;

    /// How far data has arrived without a gap: every byte below this offset
    /// has been handed out or is held, and the byte at it is not held.
    fn contiguous_end(&self) -> O;

    /// Hands out the next contiguous block below the offset `limit`, if
    /// data is held at [`read_end`](Self::read_end).
    fn read_chunk(&mut self, limit: O) -> Option<Self::Chunk>;

    /// Copies the contiguous data below the offset `limit` into `target`,
    /// as much as fits, and returns the number of bytes copied.
    fn read_into<T: BufMut + ?Sized>(&mut self, limit: O, target: &mut T) -> usize;

    /// Drops the held data at and above `end`; data below `end` stays
    /// available to read.
    fn release_from(&mut self, end: O);
}
