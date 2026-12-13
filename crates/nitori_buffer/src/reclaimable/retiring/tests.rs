//! Tests for the retiring pool.

extern crate std;

use alloc::{rc::Rc, vec, vec::Vec};
use core::{
    cell::Cell,
    ops::{Deref, DerefMut},
};

use nitori_bytes::SplitToError;

use super::*;
use crate::reclaimable::block::ReclaimableBlock;

/// The most a read takes: the pool's minimum room.
const RECEIVE_SIZE: usize = 1500;
/// Four reads fill a block.
const BLOCK_SIZE: usize = 4 * RECEIVE_SIZE;
const MAX_RETIRED: usize = 4;

type Pool = RetiringPool<ReclaimableBlock>;

fn pool() -> Pool {
    RetiringPool::new(BLOCK_SIZE, RECEIVE_SIZE, MAX_RETIRED).unwrap()
}

/// Reads `len` bytes, as a receive does: splits them off the room.
fn read<P: ReclaimableBufferPool>(
    pool: &mut P,
    len: usize,
) -> <P::Buffer as ReclaimableBuffer>::Slice {
    pool.room().split_to(len).unwrap()
}

#[test]
fn a_block_whose_slices_are_gone_is_reused() {
    let mut pool = pool();
    // Each receive takes the most a receive can: the fourth leaves less
    // than a receive's room.
    for _ in 0..4 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }
    assert_eq!(pool.allocated, 1);

    // The next receive moves on to a block; none is free yet, since the
    // used-up one is still current.
    drop(read(&mut pool, RECEIVE_SIZE));
    assert_eq!((pool.allocated, pool.reclaimed), (2, 0));
    for _ in 0..3 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }

    // The first block's slices are all gone: it is taken again, whole.
    let datagram = read(&mut pool, 1200);
    assert_eq!((pool.allocated, pool.reclaimed), (2, 1));
    assert_eq!(pool.room().len(), BLOCK_SIZE - 1200);
    assert_eq!(datagram.len(), 1200);
}

#[test]
fn a_block_with_a_slice_left_is_not_reused() {
    let mut pool = pool();
    let kept = read(&mut pool, 1200);
    for _ in 0..4 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }
    for _ in 0..4 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }
    // The first block is pinned by `kept`, the second is current: a third
    // is allocated.
    drop(read(&mut pool, 1200));
    assert_eq!((pool.allocated, pool.reclaimed), (3, 0));

    drop(kept);
    for _ in 0..4 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }
    assert_eq!((pool.allocated, pool.reclaimed), (3, 1));
}

#[test]
fn the_pool_keeps_a_bounded_number_of_used_up_blocks() {
    let mut pool = pool();
    let mut kept = Vec::new();
    for _ in 0..(MAX_RETIRED + 3) {
        // A piece kept pins the block; the rest of it is read at once.
        kept.push(read(&mut pool, 1200));
        drop(read(&mut pool, BLOCK_SIZE - 1200));
    }
    assert_eq!(pool.retired.len(), MAX_RETIRED);
    assert_eq!(pool.allocated, MAX_RETIRED + 3);
}

#[test]
fn the_oldest_used_up_block_is_let_go_first() {
    let mut pool: Pool = RetiringPool::new(BLOCK_SIZE, RECEIVE_SIZE, 2).unwrap();
    // Each block is used up with a piece of it kept: the pieces keep the
    // blocks from being reclaimed, and the pool lets go of the oldest.
    let mut kept = Vec::new();
    for _ in 0..5 {
        kept.push(read(&mut pool, BLOCK_SIZE));
    }
    assert_eq!(pool.retired.len(), 2);
    assert_eq!(pool.allocated, 5);

    // The blocks let go are free once their pieces are dropped, but the
    // pool no longer has them: it allocates.
    kept.drain(..2);
    drop(read(&mut pool, RECEIVE_SIZE));
    assert_eq!(pool.reclaimed, 0);
    assert_eq!(pool.allocated, 6);
}

#[test]
fn a_used_up_block_is_reclaimed_from_the_retired_ones_whichever_is_free() {
    let mut pool = pool();
    let first = read(&mut pool, BLOCK_SIZE);
    let second = read(&mut pool, BLOCK_SIZE);
    let _third = read(&mut pool, BLOCK_SIZE);
    assert_eq!((pool.allocated, pool.retired.len()), (3, 2));

    // The younger retired block is free, the older one is not.
    drop(second);
    drop(read(&mut pool, RECEIVE_SIZE));
    assert_eq!((pool.allocated, pool.reclaimed), (3, 1));
    drop(first);
}

#[test]
fn a_minimum_room_above_the_block_size_is_refused() {
    let error = Pool::new(100, 101, 4).unwrap_err();
    assert_eq!((error.min_room(), error.block_size()), (101, 100));
    assert_eq!(
        alloc::string::ToString::to_string(&error),
        "a minimum room of 101 bytes does not fit in a block of 100 bytes"
    );
    assert!(Pool::new(100, 100, 4).is_ok());
    assert!(Pool::new(0, 0, 0).is_ok());
}

#[test]
fn a_pool_that_keeps_no_used_up_block_lets_each_go_at_once() {
    let mut pool: Pool = RetiringPool::new(BLOCK_SIZE, RECEIVE_SIZE, 0).unwrap();
    for _ in 0..3 {
        drop(read(&mut pool, BLOCK_SIZE));
    }
    // Every block that was used up was let go, and none could be taken
    // again.
    assert_eq!((pool.allocated, pool.reclaimed), (3, 0));
    assert!(pool.retired.is_empty());
}

#[test]
fn a_pool_of_empty_blocks_with_no_minimum_room_keeps_its_block() {
    let mut pool: Pool = RetiringPool::new(0, 0, 0).unwrap();
    assert_eq!(pool.room().len(), 0);
    assert!(read(&mut pool, 0).is_empty());
    assert_eq!(pool.room().len(), 0);
    assert_eq!((pool.allocated, pool.reclaimed), (1, 0));
}

std::thread_local! {
    /// How many `Counted` blocks `zeroed` made, on this thread.
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
    /// How many `try_reclaim` calls on this thread succeeded.
    static RECLAIMED: Cell<usize> = const { Cell::new(0) };
}

/// A block that is not a `ReclaimableBlock`: it counts the blocks made and
/// the reclaims that succeeded, so a test can tell what the pool asked of
/// the trait.
struct Counted {
    bytes: Vec<u8>,
    start: usize,
    /// One reference per non-empty piece cut off, and one of the block's own.
    pieces: Rc<()>,
}

/// A piece of a [`Counted`] block, which holds the block's `pieces`.
struct CountedSlice {
    bytes: Vec<u8>,
    _pin: Option<Rc<()>>,
}

impl Deref for Counted {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[self.start..]
    }
}

impl DerefMut for Counted {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes[self.start..]
    }
}

impl Deref for CountedSlice {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl DerefMut for CountedSlice {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

impl ReclaimableBuffer for Counted {
    type Slice = CountedSlice;

    fn zeroed(size: usize) -> Self {
        ALLOCATED.with(|count| count.set(count.get() + 1));
        Self {
            bytes: vec![0; size],
            start: 0,
            pieces: Rc::new(()),
        }
    }

    fn size(&self) -> usize {
        self.bytes.len()
    }

    fn split_to(&mut self, at: usize) -> Result<CountedSlice, SplitToError> {
        SplitToError::check(at, self.len())?;
        let bytes = self.bytes[self.start..self.start + at].to_vec();
        self.start += at;
        let pin = (at > 0).then(|| Rc::clone(&self.pieces));
        Ok(CountedSlice { bytes, _pin: pin })
    }

    fn try_reclaim(&mut self) -> bool {
        self.start = self.bytes.len();
        if Rc::strong_count(&self.pieces) > 1 {
            return false;
        }
        self.start = 0;
        RECLAIMED.with(|count| count.set(count.get() + 1));
        true
    }
}

#[test]
fn the_pool_works_through_the_trait_alone() {
    let mut pool: RetiringPool<Counted> = RetiringPool::new(BLOCK_SIZE, RECEIVE_SIZE, 1).unwrap();
    let allocated = || ALLOCATED.with(Cell::get);
    let reclaimed = || RECLAIMED.with(Cell::get);

    // Four reads use up the first block, the fifth moves on.
    for round in 0..4u8 {
        let room = pool.room();
        room[..RECEIVE_SIZE].fill(round);
        drop(room.split_to(RECEIVE_SIZE).unwrap());
    }
    assert_eq!((allocated(), reclaimed()), (1, 0));
    let kept = read(&mut pool, RECEIVE_SIZE);
    assert_eq!((allocated(), reclaimed()), (2, 0));

    // The second block is used up with a piece kept: the first, free,
    // block is the one that comes back, and it was not zeroed again.
    for _ in 0..3 {
        drop(read(&mut pool, RECEIVE_SIZE));
    }
    let room = pool.room();
    assert_eq!((allocated(), reclaimed()), (2, 1));
    assert_eq!(room.len(), BLOCK_SIZE);
    assert_eq!(room[0], 0);
    assert_eq!(room[RECEIVE_SIZE], 1);

    // The pool counted what the double saw.
    assert_eq!((pool.allocated, pool.reclaimed), (2, 1));
    drop(kept);
}
