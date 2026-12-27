//! Checking an encoded value against a declared payload length.
use crate::EncodeInto;
use core::num::NonZeroU64;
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
pub async fn encode_payload<S, V, O, E>(
    sink: S,
    length: u64,
    value: V,
) -> Result<O, EncodePayloadError<E>>
where
    V: for<'a> EncodeInto<WriteLimit<S, u64, &'a mut u64>, Output = O, Error = E>,
{
    let mut remaining = length;
    let output = value
        .encode_into(WriteLimit::borrowing(sink, &mut remaining))
        .await
        .context(encode_payload_error::ValueSnafu)?;
    if let Some(missing) = NonZeroU64::new(remaining) {
        return Err(ShortPayloadError { length, missing }.into());
    }
    Ok(output)
}

/// Why a payload could not be written in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(module)]
pub enum EncodePayloadError<E> {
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
        source: ShortPayloadError,
    },
}

/// The value wrote fewer bytes than its declared length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
#[snafu(display("payload ended {missing} bytes short of its declared length {length}"))]
pub struct ShortPayloadError {
    length: u64,
    missing: NonZeroU64,
}

impl ShortPayloadError {
    /// Declared payload length in bytes.
    pub const fn length(&self) -> u64 {
        self.length
    }

    /// Bytes still missing when encoding completed.
    pub const fn missing(&self) -> NonZeroU64 {
        self.missing
    }
}
