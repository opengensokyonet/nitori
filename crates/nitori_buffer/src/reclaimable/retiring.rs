//! A pool that reads into one block at a time and keeps a few used-up
//! blocks to take back.

use alloc::collections::VecDeque;

use snafu::{Snafu, ensure};

use super::{ReclaimableBuffer, ReclaimableBufferPool};

/// A minimum room that does not fit in a block.
///
/// Nothing was created.
#[derive(Debug, Snafu)]
#[snafu(display(
    "a minimum room of {min_room} bytes does not fit in a block of {block_size} bytes"
))]
pub struct RoomExceedsBlockSizeError {
    min_room: usize,
    block_size: usize,
}

impl RoomExceedsBlockSizeError {
    /// The minimum room that was asked for.
    #[must_use]
    pub fn min_room(&self) -> usize {
        self.min_room
    }

    /// The size of a block, which is below [`min_room`](Self::min_room).
    #[must_use]
    pub fn block_size(&self) -> usize {
        self.block_size
    }
}

/// A pool that reads into one block at a time and keeps at most a few
/// used-up blocks to take back.
///
/// Each read goes into the front of the current block, and what was read is
/// cut off it. When the block has less than the minimum room left,
/// [`room`](ReclaimableBufferPool::room) moves on to a block none of whose
/// pieces is left, reclaimed whole
/// ([`try_reclaim`](ReclaimableBuffer::try_reclaim)), or else allocates one
/// ([`zeroed`](ReclaimableBuffer::zeroed)). A block is zeroed only when it
/// is allocated: a reclaimed one is read into as it is. The block moved on
/// from waits among the retired ones, oldest first, of which the pool keeps
/// at most `max_retired`; when one more is used up, the oldest is let go,
/// and freed once its last piece is. With `max_retired` of 0 a used-up block
/// is let go at once.
///
/// The blocks have the size of [`zeroed`](ReclaimableBuffer::zeroed) asked
/// for `block_size`, which is at least `min_room`, so a fresh or reclaimed
/// block always has the minimum room.
#[derive(Debug)]
pub struct RetiringPool<B> {
    block_size: usize,
    min_room: usize,
    max_retired: usize,
    /// The block being read into; none before the first read.
    current: Option<B>,
    /// Used-up blocks, oldest first: each is reclaimed once none of its
    /// pieces is left.
    retired: VecDeque<B>,
    /// How many blocks the pool has allocated.
    #[cfg(test)]
    allocated: usize,
    /// How many times the pool has reused a block.
    #[cfg(test)]
    reclaimed: usize,
}

impl<B: ReclaimableBuffer> RetiringPool<B> {
    /// A pool of blocks of `block_size` bytes, each read having room for
    /// `min_room` bytes, that keeps at most `max_retired` used-up blocks.
    ///
    /// The pool has no block yet: the first [`room`] allocates one. A block
    /// size or a `max_retired` of 0 is allowed.
    ///
    /// Fails when `min_room` exceeds `block_size`.
    ///
    /// [`room`]: ReclaimableBufferPool::room
    pub fn new(
        block_size: usize,
        min_room: usize,
        max_retired: usize,
    ) -> Result<Self, RoomExceedsBlockSizeError> {
        ensure!(
            min_room <= block_size,
            RoomExceedsBlockSizeSnafu {
                min_room,
                block_size
            }
        );
        Ok(Self {
            block_size,
            min_room,
            max_retired,
            current: None,
            retired: VecDeque::new(),
            #[cfg(test)]
            allocated: 0,
            #[cfg(test)]
            reclaimed: 0,
        })
    }

    /// A retired block none of whose pieces is left, whole again.
    fn reclaim(&mut self) -> Option<B> {
        let index = self.retired.iter_mut().position(B::try_reclaim)?;
        let block = self.retired.remove(index)?;
        #[cfg(test)]
        {
            self.reclaimed += 1;
        }
        Some(block)
    }

    fn allocate(&mut self) -> B {
        #[cfg(test)]
        {
            self.allocated += 1;
        }
        B::zeroed(self.block_size)
    }

    fn retire(&mut self, used: B) {
        if self.max_retired == 0 {
            return;
        }
        if self.retired.len() >= self.max_retired {
            self.retired.pop_front();
        }
        self.retired.push_back(used);
    }
}

impl<B: ReclaimableBuffer> ReclaimableBufferPool for RetiringPool<B> {
    type Buffer = B;

    fn room(&mut self) -> &mut B {
        let block = match self.current.take() {
            Some(block) if block.len() >= self.min_room => block,
            used => {
                let fresh = match self.reclaim() {
                    Some(block) => block,
                    None => self.allocate(),
                };
                if let Some(used) = used {
                    self.retire(used);
                }
                fresh
            }
        };
        self.current.insert(block)
    }
}

#[cfg(test)]
mod tests;
