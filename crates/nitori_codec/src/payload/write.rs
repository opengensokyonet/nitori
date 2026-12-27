//! Checking an encoded value against a declared payload length.
use super::PayloadRemainder;
use crate::EncodeInto;
use nitori_io::ByteLength;
use nitori_io::adapters::WriteLimit;
use snafu::{ResultExt as _, Snafu};

/// Encode a value into a sink bounded by its declared payload length.
///
/// Pass a reborrow of the sink to continue writing afterwards. Both ordinary
/// and lent writes spend the same budget. Cancellation or failure leaves any
/// accepted prefix in the sink.
///
/// # Errors
///
/// [`EncodePayloadError::Value`] preserves the encoder's error, including
/// zero progress at the boundary. A successful encoder that left bytes
/// unwritten gives [`EncodePayloadError::ShortPayload`].
pub async fn encode_payload<S, V, O, E, L: ByteLength>(
    sink: S,
    length: L,
    value: V,
) -> Result<O, EncodePayloadError<E, L>>
where
    V: for<'a> EncodeInto<WriteLimit<S, L, &'a mut L>, Output = O, Error = E>,
{
    let mut remaining = length.clone();
    let output = value
        .encode_into(WriteLimit::borrowing(sink, &mut remaining))
        .await
        .context(encode_payload_error::ValueSnafu)?;
    if let Some(missing) = PayloadRemainder::new(remaining) {
        return Err(ShortPayloadError { length, missing }.into());
    }
    Ok(output)
}

/// Why a payload could not be written in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum EncodePayloadError<E, L = usize> {
    /// The value could not be encoded.
    #[snafu(display("could not encode payload"))]
    Value {
        /// The encoder's failure.
        source: E,
    },
    /// The encoder succeeded before reaching the boundary.
    #[snafu(transparent)]
    ShortPayload {
        /// The declared length and the missing byte count.
        source: ShortPayloadError<L>,
    },
}

/// The value wrote fewer bytes than its declared length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(display("payload ended {missing} bytes short of its declared length {length}"))]
pub struct ShortPayloadError<L = usize> {
    length: L,
    missing: PayloadRemainder<L>,
}

impl<L: ByteLength> ShortPayloadError<L> {
    /// Declared payload length in bytes.
    pub fn length(&self) -> L {
        self.length.clone()
    }

    /// Bytes still missing when encoding completed.
    pub fn missing(&self) -> PayloadRemainder<L> {
        self.missing.clone()
    }
}
