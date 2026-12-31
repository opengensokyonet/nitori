//! Taking a prefix as a fixed-size array or a piece of the source.
use bytes::{Buf, Bytes, BytesMut};
use snafu::{Snafu, ensure};

/// Asked to cut more bytes off a buffer than it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("cannot cut {at} bytes off a buffer of {length} bytes"))]
pub struct SplitToError {
    at: usize,
    length: usize,
}

impl SplitToError {
    /// Check that `at` bytes can be cut off a buffer of `length` bytes.
    ///
    /// Fails exactly when `at` exceeds `length`. An implementation of
    /// [`SplitTo`] outside this crate calls it before cutting, so that it
    /// reports the same error as the implementations here.
    pub fn check(at: usize, length: usize) -> Result<(), Self> {
        ensure!(at <= length, SplitToSnafu { at, length });
        Ok(())
    }

    /// The number of bytes that was asked for.
    pub fn at(&self) -> usize {
        self.at
    }

    /// The length of the buffer, which is below [`at`](Self::at).
    pub fn length(&self) -> usize {
        self.length
    }
}

/// Copy the first `N` bytes into an array and advance the cursor by `N`.
///
/// The bytes may span multiple chunks. If fewer than `N` bytes remain,
/// return a [`SplitToError`] and leave the cursor unchanged.
pub fn read_array<const N: usize>(src: &mut (impl Buf + ?Sized)) -> Result<[u8; N], SplitToError> {
    SplitToError::check(N, src.remaining())?;
    let mut bytes = [0; N];
    src.copy_to_slice(&mut bytes);
    Ok(bytes)
}

/// A buffer that can cut its first bytes off as a piece of their own.
///
/// Only cutting from the start is defined, because that is what splitting a
/// datagram into packets needs. The trait does not require `AsRef<[u8]>` or
/// `AsMut<[u8]>`: code that must read the bytes adds the former, and code that
/// rewrites them in place adds the latter.
pub trait SplitTo: Sized {
    /// Cut the first `at` bytes off as a piece of their own; `self` keeps the
    /// rest.
    ///
    /// Fails, leaving `self` unchanged, when `at` exceeds the length of
    /// `self`.
    fn split_to(&mut self, at: usize) -> Result<Self, SplitToError>;
}

/// Zero-copy: both pieces share the allocation, and each is writable on its own.
impl SplitTo for BytesMut {
    fn split_to(&mut self, at: usize) -> Result<Self, SplitToError> {
        SplitToError::check(at, self.len())?;
        Ok(BytesMut::split_to(self, at))
    }
}

/// Zero-copy: both pieces share the allocation and are read-only.
impl SplitTo for Bytes {
    fn split_to(&mut self, at: usize) -> Result<Self, SplitToError> {
        SplitToError::check(at, self.len())?;
        Ok(Bytes::split_to(self, at))
    }
}

/// The borrowed form: the piece and the rest are subslices of the same bytes.
impl SplitTo for &[u8] {
    fn split_to(&mut self, at: usize) -> Result<Self, SplitToError> {
        SplitToError::check(at, self.len())?;
        let (head, tail) = self.split_at(at);
        *self = tail;
        Ok(head)
    }
}
