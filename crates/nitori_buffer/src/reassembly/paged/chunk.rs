//! The block a [`PagedReassemblyBuffer`](super::PagedReassemblyBuffer) hands
//! out.

use core::{fmt, mem, ops::Deref};

use bytes::{Buf, Bytes, BytesMut};

/// A block of data handed out by a
/// [`PagedReassemblyBuffer`](super::PagedReassemblyBuffer), owned.
///
/// Data that reaches the end of its page comes with the page, and a longer
/// run that does not is cut off it, both without copying: the page's
/// allocation, and with it the bytes read before, stays until every block cut
/// from it is dropped and the buffer has let go of the page. A short run is
/// copied into a block of its own length.
///
/// The block is a [`Buf`]; it also dereferences to its remaining bytes, and
/// compares by them.
pub struct PageChunk(BytesMut);

impl PageChunk {
    /// The data `bytes`, cut off a page.
    pub(super) fn cut(bytes: BytesMut) -> Self {
        Self(bytes)
    }

    /// A copy of `data`.
    pub(super) fn copied(data: &[u8]) -> Self {
        Self(BytesMut::from(data))
    }
}

impl Buf for PageChunk {
    fn remaining(&self) -> usize {
        self.0.len()
    }

    fn chunk(&self) -> &[u8] {
        &self.0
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
        self.0.advance(count);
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
            return mem::take(&mut self.0).freeze();
        }
        let taken = Bytes::copy_from_slice(&self.0[..len]);
        self.0.advance(len);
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
