#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), no_std)]
#![feature(impl_trait_in_assoc_type, associated_type_defaults)]
#![forbid(unsafe_code)]

use core::future::Future;
use nitori_call::{AccessMode, OnAccess, ReceiverAccess};
use staged::AttachIo;

mod entry;
pub mod host;
mod impls;
pub mod option;
pub mod payload;
pub mod prelude;
pub mod staged;
mod value;
pub mod whole;
pub use whole::{Poison, PoisonError, PoisonState, Whole};

/// An access borrowed from the source or sink that holds it: `&mut S`.
///
/// It is the type parameter of [`DecodeOn`] and [`EncodeOn`], which are
/// implemented for `&'x mut S`, and names the holder `S` through
/// [`Owner`](Self::Owner): a value that keeps its IO takes `S` back once
/// it is decoded or encoded ([`AttachIo`]). It is implemented only for
/// `&mut S`, and cannot be implemented elsewhere.
pub trait BorrowedIo: borrowed_sealed::Sealed {
    /// The source or sink the access is borrowed from: `S` for `&mut S`.
    type Owner;
}
mod borrowed_sealed {
    pub trait Sealed {}
}
impl<S> borrowed_sealed::Sealed for &mut S {}
impl<S> BorrowedIo for &mut S {
    type Owner = S;
}

/// Decode a value on an access borrowed for the decoding: what a value
/// implements to be decoded.
///
/// The type parameter `A` is the access borrowed for the decoding, `&mut S`
/// ([`BorrowedIo`]). Implement it for every borrowed access that can provide
/// the value's bytes, usually `&'x mut S` with `S: ReceiverAccess` and a
/// bound on the family:
/// `impl<'x, S: ReceiverAccess<…>> DecodeOn<&'x mut S> for X`. The
/// framework gives [`DecodeFrom`] for it; read the value's fields through
/// [`Decode::decode`] or their [`DecodeFrom`].
///
/// [`Error`](Self::Error) and [`Decoded`](Self::Decoded) must not depend on
/// the lifetime `'x` of the borrow: the framework requires them for every
/// `'x` (`for<'x> DecodeOn<&'x mut S, …>`), so they are one type.
///
/// A bound that is higher-ranked over a local borrow of the access, written
/// inside the operation, can run into
/// [rust#100013](https://github.com/rust-lang/rust/issues/100013); wrap the
/// access you were given by value instead (see
/// [`AccessOperation`](nitori_call::AccessOperation)).
///
/// A value that keeps the source, decoded in stages, reads what comes first
/// and returns [`KeepsIo<Self>`](staged::KeepsIo) as [`Decoded`](Self::Decoded):
/// the framework puts the source in once the value is decoded.
pub trait DecodeOn<A: BorrowedIo>: Sized {
    /// Why decoding failed.
    type Error;
    /// What decoding on the borrowed access gives: the value, or for a value
    /// that keeps the source, the value waiting for it
    /// ([`KeepsIo<Self>`](staged::KeepsIo)).
    type Decoded: AttachIo<A::Owner, Self> = Self;
    /// The future of [`decode_on`](Self::decode_on): it holds the borrowed
    /// access. It has no lifetime parameter of its own: the borrow's lifetime
    /// is in `A`. Implement it as `impl Future<…>`
    /// (`impl_trait_in_assoc_type`).
    type DecodingOn: Future<Output = Result<Self::Decoded, Self::Error>>;
    /// Read the value from `io`, the access borrowed for the decoding.
    fn decode_on(io: A) -> Self::DecodingOn;
}

/// Encode a value on an access borrowed for the encoding: what a value
/// implements to be encoded.
///
/// As for [`DecodeOn`], the type parameter `A` is the access borrowed for
/// the encoding, `&mut S` ([`BorrowedIo`]), implemented as
/// `impl<'x, S: ReceiverAccess<…>> EncodeOn<&'x mut S> for X`, and the
/// framework gives [`EncodeInto`] for it. [`Error`](Self::Error),
/// [`Output`](Self::Output) and [`Encoded`](Self::Encoded) must not depend
/// on the lifetime `'x` of the borrow: the framework requires them for every
/// `'x`.
///
/// The value chooses its output: usually the sink's reports of the bytes
/// written, merged; for a source written out as a payload, also the count
/// and the merged metadata of what was read; for a value written in stages,
/// a value that keeps the sink to write the rest, returned as
/// [`KeepsIo<Self::Output>`](staged::KeepsIo) in
/// [`Encoded`](Self::Encoded).
pub trait EncodeOn<A: BorrowedIo> {
    /// What encoding produced.
    type Output;
    /// Why encoding failed.
    type Error;
    /// What encoding on the borrowed access gives: the output, or for an
    /// output that keeps the sink, the output waiting for it.
    type Encoded: AttachIo<A::Owner, Self::Output> = Self::Output;
    /// The future of [`encode_on`](Self::encode_on): it holds the borrowed
    /// access. It has no lifetime parameter of its own: the borrow's lifetime
    /// is in `A`. Implement it as `impl Future<…>`
    /// (`impl_trait_in_assoc_type`).
    type EncodingOn: Future<Output = Result<Self::Encoded, Self::Error>>;
    /// Write the value into `io`, the access borrowed for the encoding.
    fn encode_on(self, io: A) -> Self::EncodingOn;
}

/// Decode a value from a source of type `S`: the access by value or as
/// `&mut` ([`OnAccess`]), or a receiver held by value ([`OnReceiver`](nitori_call::OnReceiver)),
/// which decodes in a call on it a value that keeps the receiver.
///
/// The framework implements it for every [`DecodeOn`] value; values do not
/// implement it themselves.
#[diagnostic::on_unimplemented(
    note = "the framework gives `DecodeFrom` for each `DecodeOn` implementation: check the bounds of the value's `DecodeOn` for this source, such as the metadata the source must give; and that its `Error` and `Decoded` do not depend on the lifetime of the borrow"
)]
pub trait DecodeFrom<S, How: AccessMode = OnAccess>: Sized {
    /// Why decoding failed.
    type Error;
    /// The future of [`decode_from`](Self::decode_from). It is named, not
    /// `impl Future`, so that a call generic over the source can prove the
    /// future `Send` (rust#100013).
    type Decoding: Future<Output = Result<Self, Self::Error>>;
    /// Read the value from `source`.
    fn decode_from(source: S) -> Self::Decoding;
    #[doc(hidden)]
    fn __framework(_: entry::Framework);
}

/// Encode a value into a sink of type `S`, as [`DecodeFrom`] decodes.
///
/// The framework implements it for every [`EncodeOn`] value; values do not
/// implement it themselves.
#[diagnostic::on_unimplemented(
    note = "the framework gives `EncodeInto` for each `EncodeOn` implementation: check the bounds of the value's `EncodeOn` for this sink; a bare source is written through `payload::Chunks`, `Fill` or `Buffered`; and that its `Error`, `Output` and `Encoded` do not depend on the lifetime of the borrow"
)]
pub trait EncodeInto<S, How: AccessMode = OnAccess> {
    /// What encoding produced.
    type Output;
    /// Why encoding failed.
    type Error;
    /// The future of [`encode_into`](Self::encode_into). It is named, not
    /// `impl Future`, so that a call generic over the sink can prove the
    /// future `Send` (rust#100013); it pairs with
    /// [`DecodeFrom::Decoding`].
    type Encoding: Future<Output = Result<Self::Output, Self::Error>>;
    /// Write the value into `sink`.
    fn encode_into(self, sink: S) -> Self::Encoding;
    #[doc(hidden)]
    fn __framework(_: entry::Framework);
}

/// The number of bytes a value encodes to.
///
/// Telling it can wait, as for a value whose bytes come from a source that
/// learns its length later, and can fail, as for such a source after a
/// reset; `&mut self` lets such a value query its source. A value that
/// always knows its length at once also implements [`KnownLen`].
pub trait EncodedLen {
    /// The type of the length: `usize` for a value in memory, a wider type
    /// where a length can exceed `usize`, such as `u64` for QUIC lengths on
    /// a 32-bit target. A value made of fields chooses its own and widens
    /// the fields' lengths into it with [`Widen`].
    type Length;
    /// Why the length cannot be known; `!` for a value that always knows
    /// it.
    type LengthError;
    /// The future of [`encoded_len`](Self::encoded_len): it borrows the value
    /// for `'a`. A value that always knows its length at once can use
    /// [`core::future::Ready`].
    type Measuring<'a>: Future<Output = Result<Self::Length, Self::LengthError>>
    where
        Self: 'a;
    /// Return the encoded byte length.
    fn encoded_len(&mut self) -> Self::Measuring<'_>;
}

/// The number of bytes a value encodes to, known at once: what a value in
/// memory, such as a byte array or a literal, tells without waiting.
///
/// A value that wraps a source, such as [`payload::Chunks`], implements
/// only [`EncodedLen`]. A constructor that needs a length comes in a pair:
/// the synchronous one under the plain name takes a `KnownLen` value, the
/// one suffixed `_async` takes an [`EncodedLen`] value.
pub trait KnownLen: EncodedLen<LengthError = !> {
    /// Return the encoded byte length.
    fn known_len(&self) -> Self::Length;
}

/// Convert a length into a wider integer type without losing its value,
/// to add the lengths of fields of different types.
///
/// Implemented from each unsigned integer type into itself and into every
/// wider one, `usize` included where the target's pointer width makes the
/// conversion lossless; the standard library has no `From<usize> for u64`.
pub trait Widen<T> {
    /// The same value as a `T`.
    fn widen(self) -> T;
}

impl<T> Widen<T> for T {
    fn widen(self) -> T {
        self
    }
}

macro_rules! widen {
    ($($from:ty => $($to:ty),+;)+) => {$($(
        impl Widen<$to> for $from {
            fn widen(self) -> $to {
                <$to>::from(self)
            }
        }
    )+)+};
}
widen! {
    u8 => u16, u32, u64, u128, usize;
    u16 => u32, u64, u128, usize;
    u32 => u64, u128;
    u64 => u128;
}

/// A `usize` widened by the pointer width the target has.
macro_rules! widen_usize {
    ($($width:literal: $($from:ty => $to:ty),+;)+) => {$($(
        #[cfg(target_pointer_width = $width)]
        impl Widen<$to> for $from {
            fn widen(self) -> $to {
                // invariant: the pointer width checked above makes the
                // conversion lossless.
                self as $to
            }
        }
    )+)+};
}
widen_usize! {
    "16": usize => u16, usize => u32, usize => u64, usize => u128;
    "32": u32 => usize, usize => u32, usize => u64, usize => u128;
    "64": u32 => usize, u64 => usize, usize => u64, usize => u128;
}

/// Decode values from this access inside an operation: `io.decode::<V>()`.
pub trait Decode: ReceiverAccess {
    /// Decode a `V` from this access, borrowed for the decoding.
    ///
    /// The future is [`DecodeFrom::decode_from`]'s, named, so a call
    /// generic over the access can prove it `Send`, also for a value that
    /// keeps the borrowed access.
    fn decode<'a, V: DecodeFrom<&'a mut Self>>(&'a mut self) -> Decoding<V, V::Decoding>
    where
        Self: Sized,
    {
        Decoding {
            future: V::decode_from(self),
            value: core::marker::PhantomData,
        }
    }
}
impl<A: ReceiverAccess + ?Sized> Decode for A {}

pin_project_lite::pin_project! {
    /// The future of [`Decode::decode`]: `F`, the
    /// [`Decoding`](DecodeFrom::Decoding) of `V`, which names `V` so that
    /// `io.decode::<V>()` leaves nothing to infer.
    pub struct Decoding<V, F> {
        #[pin]
        future: F,
        value: core::marker::PhantomData<fn() -> V>,
    }
}
impl<V, E, F: Future<Output = Result<V, E>>> Future for Decoding<V, F> {
    type Output = Result<V, E>;
    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Self::Output> {
        self.project().future.poll(cx)
    }
}

/// Encode values into this access inside an operation: `io.encode(value)`.
pub trait Encode: ReceiverAccess {
    /// Encode `value` into this access, borrowed for the encoding. It
    /// returns the value's [`Encoding`](EncodeInto::Encoding) as it is; the
    /// value's type is already in the call, so no wrapper names it as
    /// [`Decoding`] does for [`Decode::decode`].
    fn encode<'a, V: EncodeInto<&'a mut Self>>(&'a mut self, value: V) -> V::Encoding
    where
        Self: Sized,
    {
        value.encode_into(self)
    }
}
impl<A: ReceiverAccess + ?Sized> Encode for A {}
