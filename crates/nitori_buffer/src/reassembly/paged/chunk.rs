//! The block a [`PagedReassemblyBuffer`](super::PagedReassemblyBuffer) hands
//! out.

use alloc::boxed::Box;
use core::{fmt, mem, ops::Deref};

use bytes::{Buf, Bytes};

/// A block of data handed out by a
/// [`PagedReassemblyBuffer`](super::PagedReassemblyBuffer): owned bytes and
/// the position the data starts at.
///
/// A full page is handed out whole, without copying: the block owns the
/// page's allocation and starts where reading stood in the page, so the
/// bytes before it, already read, stay in the allocation until the block is
/// dropped. Data of a page that is not full is copied into a block of its
/// own length, starting at 0.
///
/// The block is a [`Buf`]; it also dereferences to its remaining bytes, and
/// compares by them.
pub struct PageChunk {
    bytes: Box<[u8]>,
    /// Where the remaining data starts in `bytes`; at most `bytes.len()`.
    start: usize,
}

impl PageChunk {
    /// The data of `bytes` from `start` on; `start` is at most the length.
    pub(super) fn new(bytes: Box<[u8]>, start: usize) -> Self {
        debug_assert!(start <= bytes.len());
        Self { bytes, start }
    }

    /// A copy of `data`.
    pub(super) fn copied(data: &[u8]) -> Self {
        Self {
            bytes: Box::from(data),
            start: 0,
        }
    }
}

impl Buf for PageChunk {
    fn remaining(&self) -> usize {
        self.bytes.len() - self.start
    }

    fn chunk(&self) -> &[u8] {
        &self.bytes[self.start..]
    }

    /// Skips `count` bytes.
    ///
    /// # Panics
    ///
    /// If `count` is more than [`remaining`](Buf::remaining), as
    /// [`Buf::advance`] allows.
    fn advance(&mut self, count: usize) {
        assert!(
            count <= self.remaining(),
            "cannot advance {count} bytes past the {} remaining",
            self.remaining()
        );
        self.start += count;
    }

    /// Takes the first `len` bytes as [`Bytes`]: all that remains without
    /// copying, since the block's allocation becomes the `Bytes`'; less as
    /// a copy.
    ///
    /// # Panics
    ///
    /// If `len` is more than [`remaining`](Buf::remaining), as
    /// [`Buf::copy_to_bytes`] allows.
    fn copy_to_bytes(&mut self, len: usize) -> Bytes {
        if len == self.remaining() {
            let start = mem::take(&mut self.start);
            return Bytes::from(mem::take(&mut self.bytes)).slice(start..);
        }
        let taken = Bytes::copy_from_slice(&self.chunk()[..len]);
        self.start += len;
        taken
    }
}

impl Deref for PageChunk {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.chunk()
    }
}

impl AsRef<[u8]> for PageChunk {
    fn as_ref(&self) -> &[u8] {
        self.chunk()
    }
}

/// Chunks are equal when their remaining bytes are, wherever they start.
impl PartialEq for PageChunk {
    fn eq(&self, other: &Self) -> bool {
        self.chunk() == other.chunk()
    }
}

impl Eq for PageChunk {}

/// The remaining bytes, escaped as a byte string literal.
impl fmt::Debug for PageChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PageChunk(b\"{}\")", self.chunk().escape_ascii())
    }
}
