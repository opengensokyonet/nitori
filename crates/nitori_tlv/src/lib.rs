//! Protocol-independent type-length-value envelopes.
//!
//! [`TlvHeader`] decodes both raw fields before interpreting the type.
//! [`TypeField`] defines that interpretation. [`PayloadLen`] extracts the
//! payload byte count from the length field. The field codecs choose their
//! own representation and the caller chooses the payload mode:
//!
//! - [`Tlv`] with a [`BoundedPayload`](nitori_codec::BoundedPayload) keeps
//!   the source after reading the header. Read or skip the payload before
//!   decoding the next envelope.
//! - A value payload is decoded as a [`Whole`](nitori_codec::Whole) value.
//!   Unread bytes cause an error and remain in the source.
//!
//! On write both header fields encode with their own options. The payload
//! receives a bounded sink. [`TlvOutput`] keeps the combined header report
//! separate from the payload's output. Neither cancellation nor failure
//! rolls back bytes already consumed or accepted.
#![no_std]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![forbid(unsafe_code)]
#![feature(impl_trait_in_assoc_type, const_trait_impl, const_cmp)]

mod envelope;
mod header;
mod parts;
pub use envelope::{DecodeTlvError, EncodeTlvError, NewTlvError, Tlv, TlvOutput};
pub use header::{ChangeTypeError, ReadHeaderError, TlvHeader, WriteHeaderError};
pub use parts::{
    ClaimedValues, ClosedType, OpenType, TypeAlternatives, TypePart, TypeSet, UnclaimedTypeError,
};

/// The interpretation of a type field. Successful conversion must preserve
/// the complete raw representation, including any encoding-width choice.
pub trait TypeField: Sized {
    /// The field before interpretation.
    type Raw;
    /// Why this interpretation rejected the field.
    type Error;
    /// Recover the original field.
    fn to_raw(&self) -> Self::Raw;
    /// Interpret the field, rejecting lossy conversions.
    fn try_from_raw(raw: Self::Raw) -> Result<Self, Self::Error>;
}

/// The number of payload bytes represented by an encoded length field.
/// Construction uses the field's standard `TryFrom` conversions.
pub trait PayloadLen {
    /// The logical byte count, independent of the field's encoded width.
    type Length: nitori_io::ByteLength;
    /// Extract the declared byte count.
    fn payload_len(&self) -> Self::Length;
}

macro_rules! unsigned_fields {
    ($($n:ty),*) => {$(
        impl PayloadLen for $n {
            type Length = Self;
            fn payload_len(&self) -> Self { *self }
        }
        /// An uninterpreted unsigned field recognizes its entire domain.
        impl TypePart<Self> for $n {
            type Type = Self;
            const CLAIMED: ClaimedValues<Self> = ClaimedValues::new(&[Self::MIN..=Self::MAX]);
        }
        impl TypeField for $n {
            type Raw = Self;
            type Error = !;
            fn to_raw(&self) -> Self { *self }
            fn try_from_raw(raw: Self) -> Result<Self, !> { Ok(raw) }
        }
    )*};
}
unsigned_fields!(u8, u16, u32, u64, u128, usize);

/// Fixed-width opaque tags can be read before choosing an interpretation.
impl<const N: usize> TypeField for [u8; N] {
    type Raw = Self;
    type Error = !;
    fn to_raw(&self) -> Self {
        *self
    }
    fn try_from_raw(raw: Self) -> Result<Self, !> {
        Ok(raw)
    }
}

/// An uninterpreted byte array recognizes every tag of its width.
impl<const N: usize> TypePart<Self> for [u8; N] {
    type Type = Self;
    const CLAIMED: ClaimedValues<Self> = ClaimedValues::new(&[[0; N]..=[u8::MAX; N]]);
}
