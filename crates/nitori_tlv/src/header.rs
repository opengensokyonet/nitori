//! Reading, interpreting and writing the two fields of a header.
use super::TypeField;
use nitori_call::{DirectAccess, IntoReceiverAccess, ReceiverAccess};
use nitori_codec::{DecodeFrom, DecodeOn, EncodeInto, EncodeOn, Widen};
use nitori_io::{Combine, KnownLen, Value};
use snafu::{ResultExt, Snafu};

/// Reinterpreting the type failed. The original value retains its metadata
/// and, for an envelope, its payload and any IO it owns.
#[derive(Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("could not change type field"))]
pub struct ChangeTypeError<T, E> {
    /// The original header or envelope.
    pub original: T,
    /// The rejection reported by the target type.
    pub source: E,
}

impl<T, E: core::fmt::Debug> core::fmt::Debug for ChangeTypeError<T, E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChangeTypeError")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// A type and a length, each with its own byte metadata or write options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TlvHeader<T, L, M = ()> {
    /// Type field.
    pub r#type: Value<T, M>,
    /// Length field.
    pub length: Value<L, M>,
}

impl<T, L, M> TlvHeader<T, L, M> {
    /// Discard both fields' metadata without changing either encoding.
    pub fn without_metadata(self) -> TlvHeader<T, L> {
        TlvHeader {
            r#type: Value {
                value: self.r#type.value,
                metadata: (),
            },
            length: Value {
                value: self.length.value,
                metadata: (),
            },
        }
    }

    fn with_type<U>(self, value: U) -> TlvHeader<U, L, M> {
        TlvHeader {
            r#type: Value {
                value,
                metadata: self.r#type.metadata,
            },
            length: self.length,
        }
    }

    /// Reinterpret the type, returning the original header and the rejection.
    pub fn try_into_type<U>(self) -> Result<TlvHeader<U, L, M>, ChangeTypeError<Self, U::Error>>
    where
        T: TypeField,
        U: TypeField<Raw = T::Raw>,
    {
        match U::try_from_raw(self.r#type.value.to_raw()) {
            Ok(value) => Ok(self.with_type(value)),
            Err(source) => Err(ChangeTypeError {
                original: self,
                source,
            }),
        }
    }
}

/// The raw fields are both read before interpretation. Even EOF before the
/// first byte is reported through [`Type`](Self::Type).
#[derive(Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum ReadHeaderError<A, B, C, H> {
    /// Reading the type field failed.
    #[snafu(display("could not read type field"))]
    Type {
        /// The type field codec error.
        source: A,
    },
    /// Reading the length field failed.
    #[snafu(display("could not read length field"))]
    Length {
        /// The length field codec error.
        source: B,
    },
    /// Interpretation failed after reading the entire raw header.
    #[snafu(display("could not interpret type field"))]
    InvalidType {
        /// The reason the raw type was rejected.
        source: C,
        /// The complete raw header, including the length.
        header: H,
    },
}

impl<A: core::fmt::Debug, B: core::fmt::Debug, C: core::fmt::Debug, H> core::fmt::Debug
    for ReadHeaderError<A, B, C, H>
{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Type { source } => f.debug_struct("Type").field("source", source).finish(),
            Self::Length { source } => f.debug_struct("Length").field("source", source).finish(),
            Self::InvalidType { source, .. } => f
                .debug_struct("InvalidType")
                .field("source", source)
                .finish_non_exhaustive(),
        }
    }
}

impl<'x, S, T, L, M, A, B> DecodeOn<&'x mut S> for TlvHeader<T, L, M>
where
    S: ReceiverAccess,
    T: TypeField<Raw: Clone>,
    Value<T::Raw, M>: for<'a> DecodeFrom<&'a mut S, Error = A>,
    Value<L, M>: for<'a> DecodeFrom<&'a mut S, Error = B>,
{
    type Error = ReadHeaderError<A, B, T::Error, TlvHeader<T::Raw, L, M>>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let r#type = Value::<T::Raw, M>::decode_from(&mut *io)
                .await
                .context(read_header_error::TypeSnafu)?;
            let length = Value::<L, M>::decode_from(io)
                .await
                .context(read_header_error::LengthSnafu)?;
            let header = TlvHeader { r#type, length };
            match T::try_from_raw(header.r#type.value.clone()) {
                Ok(value) => Ok(header.with_type(value)),
                Err(source) => Err(ReadHeaderError::InvalidType { source, header }),
            }
        }
    }
}

/// The field whose encoding failed. An accepted prefix remains in the sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum WriteHeaderError<A, B> {
    /// Writing the type failed.
    #[snafu(display("could not write type field"))]
    Type {
        /// The type field codec error.
        source: A,
    },
    /// Writing the length failed.
    #[snafu(display("could not write length field"))]
    Length {
        /// The length field codec error.
        source: B,
    },
}

impl<'x, S, T, L, M, R, A, B> EncodeOn<&'x mut S> for TlvHeader<T, L, M>
where
    S: ReceiverAccess,
    R: Combine,
    Value<T, M>: for<'a> EncodeInto<&'a mut S, Output = R, Error = A>,
    Value<L, M>: for<'a> EncodeInto<&'a mut S, Output = R, Error = B>,
{
    type Output = R;
    type Error = WriteHeaderError<A, B>;
    type EncodingOn = impl Future<Output = Result<R, Self::Error>>;
    fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
        async move {
            let first = self
                .r#type
                .encode_into(&mut *io)
                .await
                .context(write_header_error::TypeSnafu)?;
            let second = self
                .length
                .encode_into(io)
                .await
                .context(write_header_error::LengthSnafu)?;
            Ok(first.combine(second))
        }
    }
}

/// The combined encoded field widths, widened before addition and capped
/// at `u128::MAX` if even the widened sum overflows.
impl<T: KnownLen<Length: Widen<u128>>, L: KnownLen<Length: Widen<u128>>, M> KnownLen
    for TlvHeader<T, L, M>
{
    type Length = u128;
    fn known_len(&self) -> u128 {
        self.r#type
            .known_len()
            .widen()
            .saturating_add(self.length.known_len().widen())
    }
}

impl<T, L, M> IntoReceiverAccess for TlvHeader<T, L, M>
where
    Self: Unpin,
{
    type Access = DirectAccess<Self>;
    fn into_receiver_access(self) -> Self::Access {
        DirectAccess(self)
    }
}
