use alloc::vec::Vec;
use bytes::{Buf, Bytes, BytesMut, buf::Chain};

use crate::ReclaimableSlice;

/// A byte sequence that can lend independent read cursors.
///
/// Each call to [`as_buf`](Self::as_buf) starts at the beginning of the
/// sequence currently represented by the value. For a buffer that has
/// already advanced, this means its remaining bytes. Until the value is
/// modified, each cursor must yield the same bytes in the same order,
/// though chunk boundaries may differ.
///
/// Advancing or dropping a cursor must leave the source and all other
/// cursors unchanged. The source need not implement [`Buf`] or [`Clone`].
pub trait AsBuf {
    /// A cursor borrowing the sequence for `'a`.
    type Buf<'a>: Buf
    where
        Self: 'a;

    /// Returns a fresh cursor over the sequence.
    fn as_buf(&self) -> Self::Buf<'_>;
}

macro_rules! as_slice {
    ($ty:ty) => {
        impl AsBuf for $ty {
            type Buf<'a> = &'a [u8];

            fn as_buf(&self) -> &[u8] {
                self
            }
        }
    };
}

as_slice!([u8]);
as_slice!(Vec<u8>);
as_slice!(BytesMut);
as_slice!(ReclaimableSlice);

/// A read cursor borrowed from [`Bytes`]. Advancing it leaves the source
/// unchanged. [`Buf::copy_to_bytes`] shares non-empty ranges with
/// the source. Converting the cursor into a slice borrows the remainder.
#[derive(Clone, Copy)]
pub struct BytesCursor<'a> {
    source: &'a Bytes,
    offset: usize,
}

impl AsBuf for Bytes {
    type Buf<'a> = BytesCursor<'a>;

    fn as_buf(&self) -> BytesCursor<'_> {
        BytesCursor {
            source: self,
            offset: 0,
        }
    }
}

impl Buf for BytesCursor<'_> {
    fn remaining(&self) -> usize {
        self.source.len() - self.offset
    }

    fn chunk(&self) -> &[u8] {
        &self.source[self.offset..]
    }

    fn advance(&mut self, count: usize) {
        assert!(
            count <= self.remaining(),
            "cannot advance past the remaining bytes"
        );
        self.offset += count;
    }

    fn copy_to_bytes(&mut self, len: usize) -> Bytes {
        let start = self.offset;
        self.advance(len);
        self.source.slice(start..self.offset)
    }
}

impl<'a> From<BytesCursor<'a>> for &'a [u8] {
    fn from(cursor: BytesCursor<'a>) -> Self {
        &cursor.source[cursor.offset..]
    }
}

impl<const N: usize> AsBuf for [u8; N] {
    type Buf<'a> = &'a [u8];

    fn as_buf(&self) -> &[u8] {
        self
    }
}

impl<T: AsBuf + ?Sized> AsBuf for &T {
    type Buf<'a>
        = T::Buf<'a>
    where
        Self: 'a;

    fn as_buf(&self) -> Self::Buf<'_> {
        T::as_buf(self)
    }
}

impl<T: AsBuf + ?Sized> AsBuf for &mut T {
    type Buf<'a>
        = T::Buf<'a>
    where
        Self: 'a;

    fn as_buf(&self) -> Self::Buf<'_> {
        T::as_buf(self)
    }
}

impl<A: AsBuf, B: AsBuf> AsBuf for Chain<A, B> {
    type Buf<'a>
        = Chain<A::Buf<'a>, B::Buf<'a>>
    where
        Self: 'a;

    fn as_buf(&self) -> Self::Buf<'_> {
        self.first_ref().as_buf().chain(self.last_ref().as_buf())
    }
}
