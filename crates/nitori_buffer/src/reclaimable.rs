//! Byte blocks to read into again and again, and pools that hand them out.
//!
//! A receiver reads each message into the front of a block and cuts what it
//! read off as a piece of its own. Once every piece cut from a block has
//! been dropped, the block can be used again, whole, without allocating or
//! zeroing it. [`ReclaimableBuffer`] is the capability of such a block, and
//! [`ReclaimableBufferPool`] that of something that hands out a block with
//! room to read into, moving on to another block when the current one has
//! too little left.
//!
//! One block type and one pool are here:
//!
//! - [`ReclaimableBlock`](block::ReclaimableBlock) is a block of
//!   initialized memory whose pieces
//!   ([`ReclaimableSlice`](block::ReclaimableSlice)) share its allocation.
//! - [`RetiringPool`](retiring::RetiringPool) reads into one block at a
//!   time, keeps the used-up blocks that still have pieces out in a short
//!   queue, and takes a block back from it once its pieces are gone.
//!
//! A pool takes `&mut self`; sharing one between tasks is up to the holder.
//!
//! # Reuse a receive buffer
//!
//! `ReclaimableBlock` is a block of bytes to read into again and again, such
//! as the buffer a socket is read into. Each read is cut off the front of
//! the block as a `ReclaimableSlice`, and the block is reused whole once
//! nothing non-empty cut off it is left. The block initializes all of its
//! memory once, when it is created, and `ReclaimableSlice` exposes only
//! initialized `[u8]` views (never spare capacity, shrinking methods, or the
//! underlying `bytes::BytesMut`), so a reused block is handed out without
//! being zeroed again: `bytes::BytesMut` treats the capacity it reclaims as
//! uninitialized, and only the guarantee that callers can never uninitialize
//! those bytes makes the reclaimed memory readable again. A zero-length cut
//! (`split_to(0)`) returns an empty `ReclaimableSlice` without sharing the
//! block's allocation and does not block reclamation.
//!
//! ```
//! use nitori_buffer::reclaimable::{ReclaimableBuffer, block::ReclaimableBlock};
//!
//! let mut block = ReclaimableBlock::zeroed(4096);
//! block[..5].copy_from_slice(b"hello");
//! let read = block.split_to(5).unwrap();
//! assert_eq!(&read[..], b"hello");
//! assert_eq!(block.len(), 4096 - 5);
//!
//! // The block is not reused while a part of it is still held.
//! assert!(!block.try_reclaim());
//! drop(read);
//! assert!(block.try_reclaim());
//! assert_eq!(block.len(), block.size());
//! ```
//!
//! A pool hands out the block to read into:
//!
//! ```
//! use nitori_buffer::reclaimable::{
//!     ReclaimableBufferPool, ReclaimableBuffer, block::ReclaimableBlock,
//!     retiring::RetiringPool,
//! };
//!
//! // Blocks of 4096 bytes, each read has room for 1500, and up to two
//! // used-up blocks wait for their pieces to be dropped.
//! let mut pool = RetiringPool::<ReclaimableBlock>::new(4096, 1500, 2).unwrap();
//! let room = pool.room();
//! room[..4].copy_from_slice(b"ping");
//! let datagram = room.split_to(4).unwrap();
//! assert_eq!(&datagram[..], b"ping");
//! ```

use core::ops::DerefMut;

use nitori_bytes::SplitToError;

pub mod block;
pub mod retiring;

/// A block of bytes to read into again and again, cut from the front, and
/// taken back whole once everything cut off it is released.
///
/// The block dereferences to the bytes not yet cut off, to read into. What
/// is cut off is a [`Slice`](Self::Slice), which holds the block's memory
/// while it is not empty. Once the pieces are released,
/// [`try_reclaim`](Self::try_reclaim) makes the block all of its memory
/// again, [`size`](Self::size) bytes, without zeroing it.
///
/// # Contract
///
/// - **Zeroed.** [`zeroed`](Self::zeroed) returns a block of
///   [`size`](Self::size) bytes, at least the size asked for, all zero.
/// - **Cutting.** [`split_to(at)`](Self::split_to) cuts the first `at` bytes
///   off the front, which the block no longer holds. An `at` above the
///   length of the block fails with [`SplitToError`] and cuts nothing. No
///   other input makes an implementation panic.
/// - **Reclaiming.** [`try_reclaim`](Self::try_reclaim) gives up the bytes
///   the block holds. When every non-empty piece cut off it has been
///   released, it makes the block `size` bytes long again and returns
///   `true`; otherwise it leaves the block empty and returns `false`, to be
///   tried again later.
/// - **Memory.** A block never grows, and its length never exceeds its
///   size.
pub trait ReclaimableBuffer: DerefMut<Target = [u8]> + Sized {
    /// A piece cut off the block: only a view of initialized bytes.
    ///
    /// While it is not empty, it prevents the block from being reclaimed.
    type Slice: DerefMut<Target = [u8]>;

    /// A block of at least `size` bytes, all zero.
    fn zeroed(size: usize) -> Self;

    /// The bytes of the whole block, as it is after
    /// [`try_reclaim`](Self::try_reclaim) returns `true`.
    fn size(&self) -> usize;

    /// Cuts the first `at` bytes off the block, which keeps the rest.
    ///
    /// Fails, leaving the block unchanged, when `at` exceeds the length of
    /// the block.
    fn split_to(&mut self, at: usize) -> Result<Self::Slice, SplitToError>;

    /// Makes the block its whole memory again, if nothing cut off it is
    /// left, and returns whether it did.
    ///
    /// Either way the bytes the block had are given up: when it did not
    /// reclaim, the block is left empty, and is tried again later.
    fn try_reclaim(&mut self) -> bool;
}

/// Something that hands out a block with room to read into, and moves on to
/// another block when the current one has too little left.
///
/// A used-up block waits until what was cut off it has been released, and is
/// then used again; how many wait, and what happens to the others, is the
/// pool's own policy.
pub trait ReclaimableBufferPool {
    /// The block type the pool hands out.
    type Buffer: ReclaimableBuffer;

    /// The current block, with at least the pool's minimum room in front of
    /// it to read into; the caller cuts what it read off it.
    fn room(&mut self) -> &mut Self::Buffer;
}
