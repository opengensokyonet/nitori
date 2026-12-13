//! A record queue that keeps each record in an allocation of its own.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use core::fmt;

use bytes::Bytes;

use super::{
    ContiguousRecordQueue, FullSnafu, IncompleteSnafu, IndexedRecordQueue, Record, RecordPushError,
    RecordQueue, RecordWriter, WithByteCapacity,
};

/// A record queue that keeps each record in an allocation of exactly its
/// length.
///
/// [`pop_front`](RecordQueue::pop_front) hands that allocation out as the
/// record's bytes without copying. The memory held
/// ([`held_bytes`](RecordQueue::held_bytes)) is the sum of the record
/// lengths.
pub struct BoxedRecordQueue<M> {
    records: VecDeque<Record<M, Box<[u8]>>>,
    byte_capacity: usize,
    held_bytes: usize,
}

impl<M> BoxedRecordQueue<M> {
    /// An empty queue that holds at most `byte_capacity` bytes of records.
    #[must_use]
    pub fn new(byte_capacity: usize) -> Self {
        Self {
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
}

impl<M> RecordQueue for BoxedRecordQueue<M> {
    type Meta = M;
    type Owned = Bytes;

    fn push_with<F: FnOnce(&mut RecordWriter<'_>)>(
        &mut self,
        meta: M,
        len: usize,
        fill: F,
    ) -> Result<(), RecordPushError<M>> {
        if len > self.byte_capacity.saturating_sub(self.held_bytes) {
            return FullSnafu { meta, len }.fail();
        }
        // Not zeroed: the writer appends, and a record that is not filled
        // is dropped.
        let mut data = Vec::with_capacity(len);
        let mut writer = RecordWriter::appending(&mut data, len);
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
        self.held_bytes += len;
        self.records.push_back(Record {
            meta,
            bytes: data.into_boxed_slice(),
        });
        Ok(())
    }

    fn pop_front(&mut self) -> Option<Record<M, Bytes>> {
        let record = self.records.pop_front()?;
        self.held_bytes -= record.bytes.len();
        Some(Record {
            meta: record.meta,
            bytes: Bytes::from(record.bytes),
        })
    }

    fn discard_front(&mut self) -> Option<M> {
        let record = self.records.pop_front()?;
        self.held_bytes -= record.bytes.len();
        Some(record.meta)
    }

    fn fits_after_discard_front(&self, count: usize, len: usize) -> bool {
        let discarded: usize = self
            .records
            .iter()
            .take(count)
            .map(|record| record.bytes.len())
            .sum();
        // as in `push_with`, with what the records left hold
        len <= self
            .byte_capacity
            .saturating_sub(self.held_bytes - discarded)
    }

    fn len(&self) -> usize {
        self.records.len()
    }

    fn held_bytes(&self) -> usize {
        self.held_bytes
    }
}

impl<M> ContiguousRecordQueue for BoxedRecordQueue<M> {
    fn front_mut(&mut self) -> Option<Record<&mut M, &mut [u8]>> {
        let record = self.records.front_mut()?;
        Some(Record {
            meta: &mut record.meta,
            bytes: &mut record.bytes,
        })
    }
}

impl<M> IndexedRecordQueue for BoxedRecordQueue<M> {
    type RecordBytes<'a>
        = &'a [u8]
    where
        Self: 'a;

    fn get(&self, index: usize) -> Option<Record<&M, &[u8]>> {
        let record = self.records.get(index)?;
        Some(Record {
            meta: &record.meta,
            bytes: &record.bytes,
        })
    }

    fn meta_mut(&mut self, index: usize) -> Option<&mut M> {
        self.records.get_mut(index).map(|record| &mut record.meta)
    }
}

impl<M> WithByteCapacity for BoxedRecordQueue<M> {
    fn with_byte_capacity(byte_capacity: usize) -> Self {
        Self::new(byte_capacity)
    }
}

impl<M> fmt::Debug for BoxedRecordQueue<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoxedRecordQueue")
            .field("len", &self.records.len())
            .field("held_bytes", &self.held_bytes)
            .field("byte_capacity", &self.byte_capacity)
            .finish()
    }
}

#[cfg(test)]
mod tests;
