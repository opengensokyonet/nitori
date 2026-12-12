#![no_std]
#![deny(unsafe_code)]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core,
    clippy::undocumented_unsafe_blocks
)]
#![doc = include_str!("../README.md")]

extern crate alloc;

mod as_buf;
mod join;

pub use as_buf::{AsBuf, BytesCursor};
pub use join::Join;

use core::{
    fmt,
    ops::{Deref, DerefMut},
};

use bytes::BytesMut;

/// A block of bytes to read into again and again, reused whole once nothing
/// split off it is left.
///
/// The block is the bytes not yet split off its front ([`split_to`]); it
/// dereferences to them, to read into. What is split off is a
/// [`ReclaimableSlice`] that shares the block's allocation (except a zero-length
/// split, which returns an unshared empty slice). Once every non-empty slice
/// split off has been dropped, [`try_reclaim`] makes the block its whole
/// allocation again, [`size`] bytes long, without zeroing it: all of its memory
/// was initialized when the block was created, and neither the block nor
/// [`ReclaimableSlice`] exposes spare capacity, length-shrinking methods, or
/// the underlying [`BytesMut`], so callers can never write uninitialized values
/// (`MaybeUninit::uninit()`) back into the allocation.
///
/// The block never reallocates: it offers no way to grow, and reclaiming takes
/// back only the allocation it was created with.
///
/// [`split_to`]: Self::split_to
/// [`try_reclaim`]: Self::try_reclaim
/// [`size`]: Self::size
pub struct ReclaimableBlock {
    /// The bytes not yet split off.
    ///
    /// Invariant: it is a handle to the allocation made by [`Self::zeroed`],
    /// all of whose capacity was written then, and it has never reallocated.
    bytes: BytesMut,
    /// The capacity of the allocation, all of it initialized.
    size: usize,
}

impl ReclaimableBlock {
    /// A block of at least `size` bytes, all zero.
    ///
    /// The allocation may be larger than `size`; the block is all of it, and
    /// all of it is zeroed.
    pub fn zeroed(size: usize) -> Self {
        let mut bytes = BytesMut::with_capacity(size);
        let size = bytes.capacity();
        // Within the capacity: writes the zeros in place, without
        // reallocating.
        bytes.resize(size, 0);
        Self { bytes, size }
    }

    /// The bytes of the whole block, as it is after [`try_reclaim`]
    /// succeeds.
    ///
    /// [`try_reclaim`]: Self::try_reclaim
    pub fn size(&self) -> usize {
        self.size
    }

    /// Splits off the first `at` bytes of the block, which keeps the rest.
    ///
    /// When `at == 0`, returns an empty [`ReclaimableSlice`] without sharing
    /// the block's allocation, so holding that empty slice does not prevent
    /// [`try_reclaim`](Self::try_reclaim) from succeeding.
    ///
    /// Otherwise, the returned slice shares the block's allocation and keeps
    /// the block from being reclaimed until it is dropped, along with every
    /// other non-empty slice split off it.
    ///
    /// # Panics
    ///
    /// Panics if `at` is greater than the length of the block.
    pub fn split_to(&mut self, at: usize) -> ReclaimableSlice {
        if at == 0 {
            return ReclaimableSlice(BytesMut::new());
        }
        ReclaimableSlice(self.bytes.split_to(at))
    }

    /// Makes the block its whole allocation again, if nothing split off it is
    /// left, and returns whether it did.
    ///
    /// Either way the bytes the block had are given up: if it did not
    /// reclaim, the block is left empty, and is tried again later.
    pub fn try_reclaim(&mut self) -> bool {
        self.bytes.clear();
        if !self.bytes.try_reclaim(self.size) {
            return false;
        }
        // `try_reclaim` never allocates, and succeeds only when this is the
        // only handle to the allocation: the block's bytes are now the start
        // of that allocation, or a part of it, with room for `size` bytes.
        debug_assert!(self.bytes.capacity() >= self.size);
        #[allow(unsafe_code)]
        // SAFETY: the capacity holds `size` bytes (checked by `try_reclaim`),
        // all within the allocation `zeroed` made, never reallocated (the
        // field's invariant). `zeroed` initialized every byte of that
        // allocation to zero, and neither `ReclaimableBlock` nor
        // `ReclaimableSlice` exposes the underlying `BytesMut`,
        // `spare_capacity_mut`, `BufMut`, `clear`, `truncate`, or any other
        // method that could shrink a slice and expose uninitialized capacity
        // to `MaybeUninit::uninit()` writes. External callers only ever obtain
        // `&[u8]` or `&mut [u8]`, `try_reclaim` itself never writes
        // uninitialized bytes, and every non-empty `ReclaimableSlice` split
        // off the block had no spare capacity and was dropped before this
        // handle became the only one. All `size` bytes therefore remain
        // initialized.
        unsafe {
            self.bytes.set_len(self.size);
        }
        true
    }
}

impl Deref for ReclaimableBlock {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl DerefMut for ReclaimableBlock {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl fmt::Debug for ReclaimableBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReclaimableBlock")
            .field("len", &self.bytes.len())
            .field("size", &self.size)
            .finish()
    }
}

/// An initialized byte slice split off the front of a [`ReclaimableBlock`].
///
/// When non-empty, it shares the block's allocation and prevents
/// [`ReclaimableBlock::try_reclaim`] from succeeding until dropped. It exposes
/// only initialized byte-slice views (`[u8]` / `&mut [u8]`) and intentionally
/// withholds `BytesMut` methods such as `clear`, `truncate`,
/// `spare_capacity_mut`, `BufMut`, or `into_inner` so callers cannot
/// de-initialize bytes of the shared allocation.
pub struct ReclaimableSlice(BytesMut);

impl ReclaimableSlice {
    /// Returns the number of bytes in the slice.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if the slice has a length of zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Deref for ReclaimableSlice {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for ReclaimableSlice {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl AsRef<[u8]> for ReclaimableSlice {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AsMut<[u8]> for ReclaimableSlice {
    fn as_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl fmt::Debug for ReclaimableSlice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReclaimableSlice")
            .field("len", &self.0.len())
            .finish()
    }
}

impl PartialEq for ReclaimableSlice {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl Eq for ReclaimableSlice {}

impl PartialEq<[u8]> for ReclaimableSlice {
    fn eq(&self, other: &[u8]) -> bool {
        &self[..] == other
    }
}

#[cfg(test)]
mod tests;
