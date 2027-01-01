//! Construction, conversion, and bounded payload IO.
use super::{ChangeTypeError, PayloadLen, TlvHeader, TypeField};
use nitori_call::{
    AccessOperation, DirectAccess, IntoReceiverAccess, ProvideAccess, ReceiverAccess,
};
use nitori_codec::{
    BoundedPayload, DecodeFrom, DecodeOn, EncodeInto, EncodeOn, Whole, Widen,
    payload::{
        DecodeToEnd, DecodeToEndError, EncodePayloadError, PayloadAccess, PayloadLimit,
        PayloadMode, Staged, encode_payload,
    },
    staged::{AttachIo, KeepsIo, MapIo},
};
use nitori_io::{AtEnd, ExactLen, ExactLenExt as _, KnownLen, Value, adapters::WriteLimit};
use snafu::{ResultExt, Snafu};

/// A header and the payload it delimits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tlv<T, L, P, M = ()> {
    /// Both fields and their original metadata.
    pub header: TlvHeader<T, L, M>,
    /// The value or the bounded source of its bytes.
    pub payload: P,
}

/// The merged header report and the payload encoder's own output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TlvOutput<R, O> {
    /// Type report followed by length report.
    pub header: R,
    /// The payload encoder's output.
    pub payload: O,
}

/// Why a length could not be obtained or represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum NewTlvError<E, C> {
    /// The payload did not report its length.
    #[snafu(display("could not measure payload"))]
    Measure {
        /// The error querying the payload length.
        source: E,
    },
    /// The measured length cannot be encoded in this field.
    #[snafu(display("payload length does not fit the length field"))]
    Length {
        /// The length conversion error.
        source: C,
    },
}

impl<T, L, P> Tlv<T, L, P> {
    fn measured(r#type: T, payload: P, length: L) -> Self {
        Self {
            header: TlvHeader {
                r#type: Value {
                    value: r#type,
                    metadata: (),
                },
                length: Value {
                    value: length,
                    metadata: (),
                },
            },
            payload,
        }
    }

    /// Measure a value synchronously and convert its length to the wire field.
    pub fn new(r#type: T, payload: P) -> Result<Self, NewTlvError<!, L::Error>>
    where
        P: KnownLen,
        L: TryFrom<P::Length>,
    {
        let length = L::try_from(payload.known_len()).context(new_tlv_error::LengthSnafu)?;
        Ok(Self::measured(r#type, payload, length))
    }

    /// Query the exact remaining length without consuming the payload.
    pub async fn new_async(
        r#type: T,
        mut payload: P,
    ) -> Result<Self, NewTlvError<<P::AccessFamily as AtEnd>::RemainderError, L::Error>>
    where
        P: ProvideAccess<AccessFamily: ExactLen>,
        L: TryFrom<<P::AccessFamily as ExactLen>::Length>,
    {
        let count = payload
            .remaining_len()
            .await
            .context(new_tlv_error::MeasureSnafu)?;
        let length = L::try_from(count).context(new_tlv_error::LengthSnafu)?;
        Ok(Self::measured(r#type, payload, length))
    }
}

impl<T, L, P, M> Tlv<T, L, P, M> {
    /// Discard the header metadata only.
    pub fn without_metadata(self) -> Tlv<T, L, P> {
        Tlv {
            header: self.header.without_metadata(),
            payload: self.payload,
        }
    }

    /// Replace the payload, preserving the original declared length.
    pub fn map_payload<Q>(self, map: impl FnOnce(P) -> Q) -> Tlv<T, L, Q, M> {
        Tlv {
            header: self.header,
            payload: map(self.payload),
        }
    }

    /// Reinterpret the type, returning the complete original value and the rejection.
    #[expect(
        clippy::type_complexity,
        reason = "public return type exposes the target envelope and typed rejection directly"
    )]
    pub fn try_into_type<U>(self) -> Result<Tlv<U, L, P, M>, ChangeTypeError<Self, U::Error>>
    where
        T: TypeField,
        U: TypeField<Raw = T::Raw>,
    {
        match self.header.try_into_type() {
            Ok(header) => Ok(Tlv {
                header,
                payload: self.payload,
            }),
            Err(ChangeTypeError {
                original: header,
                source,
            }) => Err(ChangeTypeError {
                original: Self {
                    header,
                    payload: self.payload,
                },
                source,
            }),
        }
    }
}

impl<T, L, P: MapIo, M> MapIo for Tlv<T, L, P, M> {
    type Io = P::Io;
    type With<U> = Tlv<T, L, P::With<U>, M>;
    fn map_io<U>(self, map: impl FnOnce(P::Io) -> U) -> Self::With<U> {
        self.map_payload(|payload| payload.map_io(map))
    }
}

impl<T, L, P, M> IntoReceiverAccess for Tlv<T, L, P, M>
where
    Self: Unpin,
{
    type Access = DirectAccess<Self>;
    fn into_receiver_access(self) -> Self::Access {
        DirectAccess(self)
    }
}

/// Total declared size including both fields. Widen before adding, saturating
/// at `u128::MAX` only when even that sum is unrepresentable. Encoding checks
/// the payload against its original length independently of this calculation.
impl<T, L: PayloadLen<Length: Widen<u128>>, P, M> KnownLen for Tlv<T, L, P, M>
where
    TlvHeader<T, L, M>: KnownLen<Length = u128>,
{
    type Length = u128;
    fn known_len(&self) -> u128 {
        self.header
            .known_len()
            .saturating_add(self.header.length.value.payload_len().widen())
    }
}

/// Why writing an envelope failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum EncodeTlvError<H, E, L> {
    /// Either header field failed.
    #[snafu(display("could not write header"))]
    Header {
        /// The underlying header error.
        source: H,
    },
    /// The payload encoder failed or completed early.
    #[snafu(display("could not write declared payload"))]
    Payload {
        /// The underlying payload error.
        source: EncodePayloadError<E, L>,
    },
}

impl<'x, S, T, L: PayloadLen, P, M, R, O, H, E> EncodeOn<&'x mut S> for Tlv<T, L, P, M>
where
    S: ReceiverAccess,
    TlvHeader<T, L, M>: for<'a> EncodeInto<&'a mut S, Output = R, Error = H>,
    P: for<'a> EncodeInto<
            WriteLimit<&'x mut S, L::Length, &'a mut L::Length>,
            Output = O,
            Error = E,
        >,
{
    type Output = TlvOutput<R, O>;
    type Error = EncodeTlvError<H, E, L::Length>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
        async move {
            let length = self.header.length.value.payload_len();
            let header = self
                .header
                .encode_into(&mut *io)
                .await
                .context(encode_tlv_error::HeaderSnafu)?;
            let payload = encode_payload(io, length, self.payload)
                .await
                .context(encode_tlv_error::PayloadSnafu)?;
            Ok(TlvOutput { header, payload })
        }
    }
}

/// Failure before the payload or while consuming it as one whole value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum DecodeTlvError<H, E, L> {
    /// Either header field failed or the type was rejected.
    #[snafu(display("could not decode header"))]
    Header {
        /// The underlying header error.
        source: H,
    },
    /// The payload failed or left unread bytes.
    #[snafu(display("could not decode whole payload"))]
    Payload {
        /// The underlying payload error.
        source: DecodeToEndError<E, L>,
    },
}

// Dispatch on the payload's mode. The header and the payload keep their
// concrete error types, and only the staged path needs a vacant IO slot.
trait ReadTlv<A, V> {
    type Error;
    type Decoded;
    type Reading: Future<Output = Result<Self::Decoded, Self::Error>>;
    fn read(io: A) -> Self::Reading;
}

impl<'x, S, T, L: PayloadLen, P, M, D, E, F> DecodeOn<&'x mut S> for Tlv<T, L, P, M>
where
    P: PayloadMode<&'x mut S, L::Length>,
    P::Mode: ReadTlv<&'x mut S, Self, Decoded = D, Error = E, Reading = F>,
    D: AttachIo<S, Self>,
    F: Future<Output = Result<D, E>>,
{
    type Error = E;
    type Decoded = D;
    type DecodingOn = F;
    fn decode_on(io: &'x mut S) -> F {
        P::Mode::read(io)
    }
}

impl<'x, S: ReceiverAccess, T, L: PayloadLen, M, H>
    ReadTlv<&'x mut S, Tlv<T, L, BoundedPayload<S, L::Length>, M>> for Staged
where
    TlvHeader<T, L, M>: DecodeFrom<&'x mut S, Error = H>,
{
    type Error = H;
    type Decoded = KeepsIo<Tlv<T, L, BoundedPayload<S, L::Length>, M>>;
    type Reading = impl Future<Output = Result<Self::Decoded, H>>;
    fn read(io: &'x mut S) -> Self::Reading {
        async move {
            let header = TlvHeader::<T, L, M>::decode_from(io).await?;
            let length = header.length.value.payload_len();
            Ok(KeepsIo::new(|io| Tlv {
                header,
                payload: BoundedPayload::new(io, length),
            }))
        }
    }
}

impl<'x, S: ReceiverAccess, T, L: PayloadLen, P, M, H, E> ReadTlv<&'x mut S, Tlv<T, L, P, M>>
    for Whole<P>
where
    TlvHeader<T, L, M>: for<'a> DecodeFrom<&'a mut S, Error = H>,
    P: for<'v, 't, 'a> DecodeFrom<PayloadAccess<'v, 't, 'a, &'x mut S, L::Length>, Error = E>,
{
    type Error = DecodeTlvError<H, E, L::Length>;
    type Decoded = Tlv<T, L, P, M>;
    type Reading = impl Future<Output = Result<Self::Decoded, Self::Error>>;
    fn read(io: &'x mut S) -> Self::Reading {
        async move {
            let header = TlvHeader::<T, L, M>::decode_from(&mut *io)
                .await
                .context(decode_tlv_error::HeaderSnafu)?;
            let mut limit = PayloadLimit::new(header.length.value.payload_len());
            let payload = DecodeToEnd::<P, _>::new(&mut limit)
                .run_on(io)
                .await
                .context(decode_tlv_error::PayloadSnafu)?;
            Ok(Tlv { header, payload })
        }
    }
}
