//! A record queue that keeps its records in one growing ring buffer.

use alloc::{collections::VecDeque, vec, vec::Vec};
use core::fmt;

use bytes::{Buf, Bytes, buf::Chain};

use super::{
    FullSnafu, IncompleteSnafu, IndexedRecordQueue, Record, RecordPushError, RecordQueue,
    RecordWriter, WithByteCapacity,
};

/// The size of the first allocation, when the byte capacity allows it.
const FIRST_ALLOCATION: usize = 64;

/// A record queue that keeps its records in one buffer used as a ring.
///
/// The buffer is allocated when the first record is written, and doubles
/// when the records do not fit, up to the byte capacity. Growing moves the
/// records to the start of the new buffer. A record that starts near the end
/// of the buffer continues at its start, so a record is in one or two pieces
/// of memory and the queue does not implement
/// [`ContiguousRecordQueue`](super::ContiguousRecordQueue). Taking a record
/// out frees its space for later records, and the buffer is never shrunk.
///
/// The memory held ([`held_bytes`](RecordQueue::held_bytes)) is the size of
/// the buffer, which never passes the byte capacity. A new buffer is zeroed
/// once; records are written over it afterwards.
///
/// [`pop_front`](RecordQueue::pop_front) copies the record out of the buffer.
pub struct RingRecordQueue<M> {
    /// The ring. Its length is the memory held.
    buffer: Vec<u8>,
    /// The records, oldest first, with where each is in the ring.
    entries: VecDeque<RingEntry<M>>,
    /// The bytes of the records that are in the queue.
    live: usize,
    byte_capacity: usize,
}

struct RingEntry<M> {
    meta: M,
    /// Where the record starts in the buffer, below its length. The record
    /// continues at the start of the buffer when it reaches the end.
    start: usize,
    len: usize,
}

impl<M> RingRecordQueue<M> {
    /// An empty queue that allocates at most `byte_capacity` bytes. It
    /// allocates nothing until a record is written.
    #[must_use]
    pub fn new(byte_capacity: usize) -> Self {
        Self {
            buffer: Vec::new(),
            entries: VecDeque::new(),
            live: 0,
            byte_capacity,
        }
    }

    /// The most bytes the queue holds, as given to [`new`](Self::new).
    #[must_use]
    pub fn byte_capacity(&self) -> usize {
        self.byte_capacity
    }

    /// The start of the oldest record, or of an empty ring.
    fn head(&self) -> usize {
        self.entries.front().map_or(0, |entry| entry.start)
    }

    /// Makes the buffer big enough for `needed` bytes of records. The caller
    /// has checked that `needed` is within the byte capacity.
    fn reserve_ring(&mut self, needed: usize) {
        let size = self.buffer.len();
        if needed <= size {
            return;
        }
        let mut new_size = size.max(FIRST_ALLOCATION);
        while new_size < needed {
            new_size = new_size.saturating_mul(2);
        }
        new_size = new_size.min(self.byte_capacity);
        let mut grown = vec![0; new_size];
        // the records, oldest first, from the start of the new buffer
        let head = self.head();
        let first = self.live.min(size - head);
        grown[..first].copy_from_slice(&self.buffer[head..head + first]);
        grown[first..self.live].copy_from_slice(&self.buffer[..self.live - first]);
        let mut start = 0;
        for entry in &mut self.entries {
            entry.start = start;
            start += entry.len;
        }
        self.buffer = grown;
    }

    /// The two pieces of the buffer that record bytes at `start` of length
    /// `len` occupy; the second is empty when the record does not wrap.
    fn pieces(&self, start: usize, len: usize) -> (&[u8], &[u8]) {
        let end = start + len;
        if end <= self.buffer.len() {
            (&self.buffer[start..end], &[])
        } else {
            let wrapped = end - self.buffer.len();
            (&self.buffer[start..], &self.buffer[..wrapped])
        }
    }

    /// Takes the oldest entry out and frees its space.
    fn take_front(&mut self) -> Option<RingEntry<M>> {
        let entry = self.entries.pop_front()?;
        self.live -= entry.len;
        Some(entry)
    }
}

impl<M> RecordQueue for RingRecordQueue<M> {
    type Meta = M;
    type Owned = Bytes;

    fn push_with<F: FnOnce(&mut RecordWriter<'_>)>(
        &mut self,
        meta: M,
        len: usize,
        fill: F,
    ) -> Result<(), RecordPushError<M>> {
        // what is live passes the byte capacity never, since every record
        // came through this check
        let Some(needed) = self
            .live
            .checked_add(len)
            .filter(|needed| *needed <= self.byte_capacity)
        else {
            return FullSnafu { meta, len }.fail();
        };
        self.reserve_ring(needed);
        let size = self.buffer.len();
        // an empty ring starts over at its beginning
        let tail = (self.head() + self.live).checked_rem(size).unwrap_or(0);
        let empty: &mut [u8] = &mut [];
        let (first, second) = if tail + len <= size {
            (&mut self.buffer[tail..tail + len], empty)
        } else {
            let (wrapped, rest) = self.buffer.split_at_mut(tail);
            (rest, &mut wrapped[..len - (size - tail)])
        };
        let mut writer = RecordWriter::segments(first, second);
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
        self.entries.push_back(RingEntry {
            meta,
            start: tail,
            len,
        });
        self.live += len;
        Ok(())
    }

    fn pop_front(&mut self) -> Option<Record<M, Bytes>> {
        let entry = self.entries.front()?;
        let (first, second) = self.pieces(entry.start, entry.len);
        let mut bytes = Vec::with_capacity(entry.len);
        bytes.extend_from_slice(first);
        bytes.extend_from_slice(second);
        let entry = self.take_front()?;
        Some(Record {
            meta: entry.meta,
            bytes: Bytes::from(bytes),
        })
    }

    fn discard_front(&mut self) -> Option<M> {
        self.take_front().map(|entry| entry.meta)
    }

    fn fits_after_discard_front(&self, count: usize, len: usize) -> bool {
        let discarded: usize = self.entries.iter().take(count).map(|entry| entry.len).sum();
        // as in `push_with`, with what the records left hold
        (self.live - discarded)
            .checked_add(len)
            .is_some_and(|needed| needed <= self.byte_capacity)
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn held_bytes(&self) -> usize {
        self.buffer.len()
    }
}

impl<M> IndexedRecordQueue for RingRecordQueue<M> {
    type RecordBytes<'a>
        = Chain<&'a [u8], &'a [u8]>
    where
        Self: 'a;

    fn get(&self, index: usize) -> Option<Record<&M, Chain<&[u8], &[u8]>>> {
        let entry = self.entries.get(index)?;
        let (first, second) = self.pieces(entry.start, entry.len);
        Some(Record {
            meta: &entry.meta,
            bytes: first.chain(second),
        })
    }

    fn meta_mut(&mut self, index: usize) -> Option<&mut M> {
        self.entries.get_mut(index).map(|entry| &mut entry.meta)
    }
}

impl<M> WithByteCapacity for RingRecordQueue<M> {
    fn with_byte_capacity(byte_capacity: usize) -> Self {
        Self::new(byte_capacity)
    }
}

impl<M> fmt::Debug for RingRecordQueue<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RingRecordQueue")
            .field("len", &self.entries.len())
            .field("live_bytes", &self.live)
            .field("held_bytes", &self.buffer.len())
            .field("byte_capacity", &self.byte_capacity)
            .finish()
    }
}

#[cfg(test)]
mod tests;
