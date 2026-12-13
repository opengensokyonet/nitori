//! First-in first-out storage for byte records, bounded by bytes.
//!
//! A [`RecordQueue`] holds records, each a piece of metadata and the bytes of
//! one received message, in arrival order. It owns the bytes it holds: a
//! caller copies a message in, with [`push`](RecordQueue::push) or into the
//! space [`push_with`](RecordQueue::push_with) reserves, so nothing in the
//! queue shares an allocation with the buffer the message arrived in. The
//! queue decides whether a record fits, because only it knows how much
//! memory it holds for the records, including space that no record can use.
//! It does not limit the number of records, choose what to drop when it is
//! full, or track tickets for the records; the code that holds the queue
//! does.
//!
//! What a queue can do beyond the basics is in separate traits, so that a
//! consumer asks only for what it uses:
//!
//! - [`RecordQueue`]: write a record in, take the oldest one out.
//! - [`ContiguousRecordQueue`]: every record is one slice of memory, and the
//!   oldest can be changed in place.
//! - [`IndexedRecordQueue`]: read any record and change its metadata by
//!   position.
//! - [`WithByteCapacity`]: build an empty queue from a byte capacity.
//!
//! Three implementations keep the bytes differently:
//!
//! - [`BlockRecordQueue`](block::BlockRecordQueue) keeps records one after
//!   another in blocks of a fixed size, never across a block boundary,
//!   counts each block in full from when it is allocated, and frees a block
//!   as soon as its records have been taken out.
//! - [`BoxedRecordQueue`](boxed::BoxedRecordQueue) keeps each record in an
//!   allocation of exactly its size, and hands that allocation out when the
//!   record is taken.
//! - [`RingRecordQueue`](ring::RingRecordQueue) keeps records in one buffer
//!   that grows as needed, up to the byte capacity, and reuses the space of
//!   the records taken out. A record can wrap around the end of the buffer,
//!   so it does not implement [`ContiguousRecordQueue`].
//!
//! A queue takes `&mut self`; sharing one between tasks is up to the holder.

use alloc::vec::Vec;
use core::{fmt, mem};

use bytes::Buf;
use snafu::Snafu;

pub mod block;
pub mod boxed;
pub mod ring;

#[cfg(test)]
mod tests;

/// One record of a [`RecordQueue`]: its metadata and its bytes.
///
/// [`ContiguousRecordQueue::front_mut`] hands out
/// `Record<&mut Meta, &mut [u8]>` to change the oldest record in place,
/// [`IndexedRecordQueue::get`] a record of borrowed parts, and
/// [`RecordQueue::pop_front`] `Record<Meta, Owned>` to take it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record<M, B> {
    /// What the holder of the queue keeps with the record besides its bytes.
    pub meta: M,
    /// The bytes of the record.
    pub bytes: B,
}

/// Why [`RecordQueue::push_with`] did not take a record.
///
/// The record's metadata is given back in either case, with
/// [`into_meta`](Self::into_meta). `M` need not implement `Debug` or `Error`.
#[derive(Snafu)]
#[snafu(visibility(pub(crate)))]
pub enum RecordPushError<M> {
    /// The queue, with this record added, would hold more than its byte
    /// capacity. The queue is unchanged.
    #[snafu(display("a record of {len} bytes would pass the byte capacity of the queue"))]
    Full {
        /// The metadata of the record that did not fit.
        meta: M,
        /// The length of the record that did not fit.
        len: usize,
    },
    /// The closure that fills the reserved space returned before it had
    /// written all `len` bytes. The record was not added.
    #[snafu(display("a record of {len} bytes was filled with only {written} bytes"))]
    Incomplete {
        /// The metadata of the record that was not completed.
        meta: M,
        /// The length that was reserved for the record.
        len: usize,
        /// How many bytes were written, below `len`.
        written: usize,
    },
}

impl<M> RecordPushError<M> {
    /// The metadata of the record that was not taken.
    #[must_use]
    pub fn into_meta(self) -> M {
        match self {
            Self::Full { meta, .. } | Self::Incomplete { meta, .. } => meta,
        }
    }
}

impl<M> fmt::Debug for RecordPushError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full { len, .. } => f
                .debug_struct("Full")
                .field("len", len)
                .finish_non_exhaustive(),
            Self::Incomplete { len, written, .. } => f
                .debug_struct("Incomplete")
                .field("len", len)
                .field("written", written)
                .finish_non_exhaustive(),
        }
    }
}

/// More bytes were written into a [`RecordWriter`] than it has room for.
///
/// Nothing was written.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(crate)))]
#[snafu(display("{attempted} bytes do not fit in the {remaining} bytes left of the record"))]
pub struct RecordOverflowError {
    remaining: usize,
    attempted: usize,
}

impl RecordOverflowError {
    /// The bytes that were left in the writer.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.remaining
    }

    /// The bytes that were to be written, more than [`remaining`](Self::remaining).
    #[must_use]
    pub fn attempted(&self) -> usize {
        self.attempted
    }
}

/// First-in first-out storage for byte records, bounded by the bytes it
/// holds.
///
/// A record goes in whole, written into space the queue reserves for it
/// ([`push_with`](Self::push_with)) or copied from a slice
/// ([`push`](Self::push)), and comes out whole, oldest first, with
/// [`pop_front`](Self::pop_front) or [`discard_front`](Self::discard_front).
/// The bytes are copied in, so the queue owns everything it holds. The byte
/// capacity is fixed when the queue is built, and the queue judges whether a
/// record fits against the memory it holds
/// ([`held_bytes`](Self::held_bytes)), which can exceed the sum of the record
/// lengths.
///
/// A holder that makes room for a new record by discarding the oldest ones
/// can ask first, with
/// [`fits_after_discard_front`](Self::fits_after_discard_front), whether
/// discarding that many would be enough, and discard nothing when it would
/// not.
pub trait RecordQueue {
    /// What the holder keeps with each record besides its bytes.
    type Meta;

    /// The bytes of a record taken out with [`pop_front`](Self::pop_front),
    /// owned by whoever took them.
    type Owned: Buf;

    /// Reserves `len` bytes for a new record with `meta` and lets `fill` write
    /// them. The record becomes the newest one only when `fill` wrote all
    /// `len` bytes; otherwise nothing of it is kept.
    ///
    /// `fill` copies from wherever the bytes are, for instance with
    /// [`RecordWriter::put`], so the queue never holds the source.
    ///
    /// # Errors
    ///
    /// - [`RecordPushError::Full`] when the queue, with this record added,
    ///   would hold more than its byte capacity. `fill` is not called, and
    ///   the queue is unchanged.
    /// - [`RecordPushError::Incomplete`] when `fill` returned before writing
    ///   all `len` bytes. The records the queue holds are unchanged; a queue
    ///   that keeps its bytes in one buffer may have grown the buffer to
    ///   make room before `fill` ran.
    ///
    /// Both give `meta` back.
    ///
    /// ```
    /// use bytes::Bytes;
    /// use nitori_buffer::record_queue::{RecordQueue, ring::RingRecordQueue};
    ///
    /// let mut queue = RingRecordQueue::new(1024);
    /// let datagram = Bytes::from_static(b"hello");
    /// // the source is copied in, and the queue holds none of it
    /// queue
    ///     .push_with(7u32, datagram.len(), |writer| {
    ///         writer.put(datagram.clone()).unwrap();
    ///     })
    ///     .unwrap();
    /// let record = queue.pop_front().unwrap();
    /// assert_eq!((record.meta, &record.bytes[..]), (7, &b"hello"[..]));
    /// ```
    fn push_with<F: FnOnce(&mut RecordWriter<'_>)>(
        &mut self,
        meta: Self::Meta,
        len: usize,
        fill: F,
    ) -> Result<(), RecordPushError<Self::Meta>>;

    /// Copies `bytes` in as the newest record, with `meta`.
    ///
    /// # Errors
    ///
    /// [`RecordPushError::Full`], as for [`push_with`](Self::push_with). The
    /// bytes were only borrowed and are still with the caller.
    fn push(&mut self, meta: Self::Meta, bytes: &[u8]) -> Result<(), RecordPushError<Self::Meta>> {
        self.push_with(meta, bytes.len(), |writer| {
            // The writer has room for exactly `bytes.len()` bytes; a
            // failure here would leave the record incomplete and be
            // reported as such.
            let written = writer.put_slice(bytes);
            debug_assert!(written.is_ok(), "the writer has room for the slice");
        })
    }

    /// Takes out the oldest record whole, or `None` when the queue is empty.
    ///
    /// An implementation that keeps each record in an allocation of its own
    /// hands that allocation out without copying; one that keeps records
    /// together copies the bytes out.
    fn pop_front(&mut self) -> Option<Record<Self::Meta, Self::Owned>>;

    /// Drops the oldest record's bytes and gives back its metadata, or
    /// `None` when the queue is empty.
    fn discard_front(&mut self) -> Option<Self::Meta>;

    /// Whether a record of `len` bytes would be taken after the first `count`
    /// records were discarded: [`push_with`](Self::push_with) would not fail
    /// with [`RecordPushError::Full`]. A `count` above [`len`](Self::len)
    /// counts as all of them. Changes nothing.
    ///
    /// The answer is the one [`push_with`](Self::push_with) would give after
    /// [`discard_front`](Self::discard_front) was called that many times, for
    /// any state of the queue. [`RecordPushError::Incomplete`] is a matter of
    /// the closure and does not enter into it.
    fn fits_after_discard_front(&self, count: usize, len: usize) -> bool;

    /// The number of records in the queue.
    fn len(&self) -> usize;

    /// Whether the queue holds no records.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of memory the queue holds for its records, including space
    /// that no record uses: the rest of a block that records are still
    /// written into, or the end of one a record did not fit in.
    fn held_bytes(&self) -> usize;
}

/// A record queue that keeps every record as one slice of memory, so that
/// the oldest can be changed in place.
pub trait ContiguousRecordQueue: RecordQueue {
    /// The oldest record, with its metadata and bytes open to change in
    /// place, or `None` when the queue is empty.
    ///
    /// The length of the bytes cannot change.
    fn front_mut(&mut self) -> Option<Record<&mut Self::Meta, &mut [u8]>>;
}

/// A record queue whose records can be read, and their metadata changed, by
/// position. Position 0 is the oldest record.
pub trait IndexedRecordQueue: RecordQueue {
    /// The bytes of a record, borrowed from the queue.
    type RecordBytes<'a>: Buf
    where
        Self: 'a;

    /// The record at `index`, or `None` when the queue holds no such record.
    fn get(&self, index: usize) -> Option<Record<&Self::Meta, Self::RecordBytes<'_>>>;

    /// The metadata of the record at `index`, open to change, or `None` when
    /// the queue holds no such record.
    fn meta_mut(&mut self, index: usize) -> Option<&mut Self::Meta>;
}

/// A record queue that can be built empty from the most bytes it may hold.
pub trait WithByteCapacity {
    /// An empty queue that holds at most `byte_capacity` bytes, counted as
    /// its [`held_bytes`](RecordQueue::held_bytes) are.
    #[must_use]
    fn with_byte_capacity(byte_capacity: usize) -> Self;
}

/// The space a [`RecordQueue`] reserved for one record, which the closure
/// given to [`push_with`](RecordQueue::push_with) fills.
///
/// It only takes bytes in: a caller copies into it and cannot read, or write
/// more than was reserved. A write that does not fit returns
/// [`RecordOverflowError`] and writes nothing. The space is not required to
/// be cleared first, and the writer does not need `unsafe`.
pub struct RecordWriter<'a> {
    target: Target<'a>,
    remaining: usize,
}

enum Target<'a> {
    /// The end of a vector that has room for the record.
    Appending(&'a mut Vec<u8>),
    /// One or two slices of memory of the queue, filled in this order.
    Segments {
        first: &'a mut [u8],
        second: &'a mut [u8],
    },
}

impl<'a> RecordWriter<'a> {
    /// A writer that appends up to `len` bytes to `vec`.
    ///
    /// For implementations of [`RecordQueue`]: `vec` must have room for
    /// `len` more bytes without growing, so that writing never moves what the
    /// queue already holds there.
    #[must_use]
    pub fn appending(vec: &'a mut Vec<u8>, len: usize) -> Self {
        Self {
            target: Target::Appending(vec),
            remaining: len,
        }
    }

    /// A writer that fills `first` and then `second`, whose lengths together
    /// are the length of the record.
    ///
    /// For implementations of [`RecordQueue`] that keep a record in one or
    /// two pieces of a buffer.
    #[must_use]
    pub fn segments(first: &'a mut [u8], second: &'a mut [u8]) -> Self {
        let remaining = first.len() + second.len();
        Self {
            target: Target::Segments { first, second },
            remaining,
        }
    }

    /// How many more bytes the record takes.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.remaining
    }

    /// Copies `bytes` to the end of what is written.
    ///
    /// # Errors
    ///
    /// [`RecordOverflowError`] when `bytes` is longer than
    /// [`remaining`](Self::remaining). Nothing is written.
    pub fn put_slice(&mut self, bytes: &[u8]) -> Result<(), RecordOverflowError> {
        if bytes.len() > self.remaining {
            return RecordOverflowSnafu {
                remaining: self.remaining,
                attempted: bytes.len(),
            }
            .fail();
        }
        self.write(bytes);
        Ok(())
    }

    /// Copies all of `src`, chunk by chunk, to the end of what is written.
    ///
    /// # Errors
    ///
    /// [`RecordOverflowError`] when `src` has more bytes than
    /// [`remaining`](Self::remaining). Nothing is written, and `src` is not
    /// advanced.
    pub fn put(&mut self, mut src: impl Buf) -> Result<(), RecordOverflowError> {
        if src.remaining() > self.remaining {
            return RecordOverflowSnafu {
                remaining: self.remaining,
                attempted: src.remaining(),
            }
            .fail();
        }
        while src.has_remaining() {
            let chunk = src.chunk();
            if chunk.is_empty() {
                // a `Buf` that reports bytes and gives none
                break;
            }
            let len = chunk.len();
            self.write(chunk);
            src.advance(len);
        }
        Ok(())
    }

    /// Writes `bytes`, which are known to fit.
    fn write(&mut self, bytes: &[u8]) {
        match &mut self.target {
            Target::Appending(vec) => vec.extend_from_slice(bytes),
            Target::Segments { first, second } => {
                let (head, tail) = bytes.split_at(bytes.len().min(first.len()));
                let (into, rest) = mem::take(first).split_at_mut(head.len());
                into.copy_from_slice(head);
                *first = rest;
                let (into, rest) = mem::take(second).split_at_mut(tail.len());
                into.copy_from_slice(tail);
                *second = rest;
            }
        }
        self.remaining -= bytes.len();
    }
}

impl fmt::Debug for RecordWriter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecordWriter")
            .field("remaining", &self.remaining)
            .finish_non_exhaustive()
    }
}
