//! A record queue that keeps records one after another in blocks.

use alloc::{collections::VecDeque, vec::Vec};
use core::fmt;

use bytes::Bytes;

use super::{
    ContiguousRecordQueue, FullSnafu, IncompleteSnafu, IndexedRecordQueue, Record, RecordPushError,
    RecordQueue, RecordWriter, WithByteCapacity,
};

/// A record queue that keeps records one after another in blocks of
/// `BLOCK_SIZE` bytes.
///
/// A record never crosses a block boundary: one that does not fit in the
/// space left in the newest block starts a new block. A record longer than
/// `BLOCK_SIZE` gets a block of exactly its length. Blocks are allocated when
/// needed, without zeroing: a block is written in order as records are copied
/// in. A block is freed as soon as its last record has been taken out; none is
/// kept for reuse.
///
/// The memory held ([`held_bytes`](RecordQueue::held_bytes)) is the memory
/// allocated: a block counts in full from the moment it is allocated, the
/// space no record uses yet included, so the byte capacity bounds what the
/// queue allocates. A queue whose byte capacity is below `BLOCK_SIZE` holds
/// no record, since every block it would need is larger than its capacity.
///
/// [`pop_front`](RecordQueue::pop_front) copies the record out of its block.
///
/// `BLOCK_SIZE` is a power of two and not zero, which is checked when the
/// queue is built. The byte capacity is a value given at construction; it is
/// not rounded to blocks.
pub struct BlockRecordQueue<M, const BLOCK_SIZE: usize = 16384> {
    blocks: VecDeque<Block>,
    records: VecDeque<BlockEntry<M>>,
    byte_capacity: usize,
    held_bytes: usize,
}

/// A block, with what of it is written and how far it has been read.
struct Block {
    /// The records written so far, one after another; its length is the end
    /// of the last record written. The block was allocated with room for
    /// `size` bytes and is never grown.
    data: Vec<u8>,
    /// The bytes allocated for the block, as counted in `held_bytes`.
    size: usize,
    /// The start of the oldest record not yet taken out.
    head: usize,
    /// The records in the block not yet taken out.
    records: usize,
}

impl Block {
    /// The space left after the last record written.
    fn room(&self) -> usize {
        self.size - self.data.len()
    }
}

struct BlockEntry<M> {
    meta: M,
    len: usize,
}

/// Cuts a vector back to `keep` bytes when dropped, so that a record that was
/// not completed, or whose filling panicked, leaves no bytes behind.
struct TruncateOnDrop<'a> {
    data: &'a mut Vec<u8>,
    keep: usize,
}

impl Drop for TruncateOnDrop<'_> {
    fn drop(&mut self) {
        self.data.truncate(self.keep);
    }
}

impl<M, const BLOCK_SIZE: usize> BlockRecordQueue<M, BLOCK_SIZE> {
    /// An empty queue that allocates at most `byte_capacity` bytes for its
    /// blocks.
    ///
    /// Building a queue whose `BLOCK_SIZE` is not a power of two, or is zero,
    /// is a compile-time error.
    #[must_use]
    pub fn new(byte_capacity: usize) -> Self {
        const {
            assert!(
                BLOCK_SIZE.is_power_of_two(),
                "BLOCK_SIZE must be a power of two and not zero"
            );
        }
        Self {
            blocks: VecDeque::new(),
            records: VecDeque::new(),
            byte_capacity,
            held_bytes: 0,
        }
    }

    /// The most bytes the queue holds, as given to [`new`](Self::new).
    #[must_use]
    pub fn byte_capacity(&self) -> usize {
        self.byte_capacity
    }

    /// By how many bytes [`held_bytes`](RecordQueue::held_bytes) grows when
    /// a record of `len` bytes is pushed: nothing when the newest block has
    /// room for it, the size of the new block otherwise. It does not look at
    /// the byte capacity.
    #[must_use]
    pub fn growth_for(&self, len: usize) -> usize {
        match self.blocks.back() {
            Some(block) if block.room() >= len => 0,
            _ => len.max(BLOCK_SIZE),
        }
    }

    /// Puts the records of `front` before the records of this queue, in
    /// their order, with the blocks that hold them; the byte capacity stays
    /// this queue's. Nothing is copied: the blocks move, and what the two
    /// queues held is held by this one.
    ///
    /// The caller keeps what the two hold together within the byte capacity,
    /// as the queue it put records back into would: it does not check, and
    /// a queue holding more than its capacity takes no record until it holds
    /// less again.
    pub fn prepend(&mut self, mut front: Self) {
        front.blocks.append(&mut self.blocks);
        front.records.append(&mut self.records);
        self.blocks = front.blocks;
        self.records = front.records;
        self.held_bytes += front.held_bytes;
    }

    /// Moves past the oldest record, freeing its block if it was the last
    /// one in the block, and returns the record's entry.
    fn advance(&mut self) -> Option<BlockEntry<M>> {
        let entry = self.records.pop_front()?;
        let block = self
            .blocks
            .front_mut()
            .expect("a record is in a block; checked by every push");
        block.head += entry.len;
        block.records -= 1;
        if block.records == 0 {
            self.held_bytes -= block.size;
            self.blocks.pop_front();
        }
        Some(entry)
    }

    /// The block that holds the record at `index`, and where the record
    /// starts in it.
    fn locate(&self, index: usize) -> Option<(&Block, usize)> {
        let mut first = 0;
        for block in &self.blocks {
            if index < first + block.records {
                let before: usize = self
                    .records
                    .range(first..index)
                    .map(|entry| entry.len)
                    .sum();
                return Some((block, block.head + before));
            }
            first += block.records;
        }
        None
    }
}

impl<M, const BLOCK_SIZE: usize> RecordQueue for BlockRecordQueue<M, BLOCK_SIZE> {
    type Meta = M;
    type Owned = Bytes;

    fn push_with<F: FnOnce(&mut RecordWriter<'_>)>(
        &mut self,
        meta: M,
        len: usize,
        fill: F,
    ) -> Result<(), RecordPushError<M>> {
        if let Some(block) = self.blocks.back_mut().filter(|block| block.room() >= len) {
            // The block was counted in full when it was allocated, and has
            // room for the record without growing.
            let mut rollback = TruncateOnDrop {
                keep: block.data.len(),
                data: &mut block.data,
            };
            let mut writer = RecordWriter::appending(&mut *rollback.data, len);
            fill(&mut writer);
            let remaining = writer.remaining();
            if remaining != 0 {
                return IncompleteSnafu {
                    meta,
                    len,
                    written: len - remaining,
                }
                .fail();
            }
            rollback.keep = rollback.data.len();
            block.records += 1;
        } else {
            let size = len.max(BLOCK_SIZE);
            // what is held passes the capacity only after a `prepend` the
            // caller did not keep within it; nothing more fits then
            if size > self.byte_capacity.saturating_sub(self.held_bytes) {
                return FullSnafu { meta, len }.fail();
            }
            // Not zeroed: the records are written in order, and nothing
            // past the last one is read.
            let mut data = Vec::with_capacity(size);
            let mut writer = RecordWriter::appending(&mut data, len);
            fill(&mut writer);
            let remaining = writer.remaining();
            if remaining != 0 {
                // the block was never added, so nothing is held for it
                return IncompleteSnafu {
                    meta,
                    len,
                    written: len - remaining,
                }
                .fail();
            }
            self.blocks.push_back(Block {
                data,
                size,
                head: 0,
                records: 1,
            });
            self.held_bytes += size;
        }
        self.records.push_back(BlockEntry { meta, len });
        Ok(())
    }

    fn pop_front(&mut self) -> Option<Record<M, Bytes>> {
        let len = self.records.front()?.len;
        let block = self.blocks.front()?;
        let bytes = Bytes::copy_from_slice(&block.data[block.head..block.head + len]);
        let entry = self.advance()?;
        Some(Record {
            meta: entry.meta,
            bytes,
        })
    }

    fn discard_front(&mut self) -> Option<M> {
        self.advance().map(|entry| entry.meta)
    }

    fn fits_after_discard_front(&self, count: usize, len: usize) -> bool {
        // As the records are taken out in order, a block is freed when the
        // `count` covers all its records, and only the blocks at the front
        // are freed. The newest block is freed only with all the others;
        // while it stays, `push_with` writes into it when it has room, since
        // taking records out does not give room back to a block.
        let mut left = count;
        let mut held = self.held_bytes;
        let mut freed = 0;
        for block in &self.blocks {
            if left < block.records {
                break;
            }
            left -= block.records;
            held -= block.size;
            freed += 1;
        }
        if freed < self.blocks.len() && self.blocks.back().is_some_and(|block| block.room() >= len)
        {
            return true;
        }
        // as in `push_with`, for a block of its own, with what the blocks
        // left hold
        len.max(BLOCK_SIZE) <= self.byte_capacity.saturating_sub(held)
    }

    fn len(&self) -> usize {
        self.records.len()
    }

    fn held_bytes(&self) -> usize {
        self.held_bytes
    }
}

impl<M, const BLOCK_SIZE: usize> ContiguousRecordQueue for BlockRecordQueue<M, BLOCK_SIZE> {
    fn front_mut(&mut self) -> Option<Record<&mut M, &mut [u8]>> {
        let entry = self.records.front_mut()?;
        let block = self.blocks.front_mut()?;
        Some(Record {
            meta: &mut entry.meta,
            bytes: &mut block.data[block.head..block.head + entry.len],
        })
    }
}

impl<M, const BLOCK_SIZE: usize> IndexedRecordQueue for BlockRecordQueue<M, BLOCK_SIZE> {
    type RecordBytes<'a>
        = &'a [u8]
    where
        Self: 'a;

    /// Finds the block by the number of records each holds, so the cost
    /// grows with the blocks before the record and the records before it in
    /// its block.
    fn get(&self, index: usize) -> Option<Record<&M, &[u8]>> {
        let entry = self.records.get(index)?;
        let (block, start) = self.locate(index)?;
        Some(Record {
            meta: &entry.meta,
            bytes: &block.data[start..start + entry.len],
        })
    }

    fn meta_mut(&mut self, index: usize) -> Option<&mut M> {
        self.records.get_mut(index).map(|entry| &mut entry.meta)
    }
}

impl<M, const BLOCK_SIZE: usize> WithByteCapacity for BlockRecordQueue<M, BLOCK_SIZE> {
    fn with_byte_capacity(byte_capacity: usize) -> Self {
        Self::new(byte_capacity)
    }
}

impl<M, const BLOCK_SIZE: usize> fmt::Debug for BlockRecordQueue<M, BLOCK_SIZE> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockRecordQueue")
            .field("block_size", &BLOCK_SIZE)
            .field("len", &self.records.len())
            .field("blocks", &self.blocks.len())
            .field("held_bytes", &self.held_bytes)
            .field("byte_capacity", &self.byte_capacity)
            .finish()
    }
}

#[cfg(test)]
mod tests;
