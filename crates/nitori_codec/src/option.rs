//! A value that may be absent at the end of its source.
use crate::{DecodeOn, staged::AttachIo};
use nitori_call::ReceiverAccess;
use nitori_io::{AtEnd, AtEndExt as _};
use snafu::{ResultExt as _, Snafu};

/// Decodes `None` where the source has ended, and otherwise a `T`, in
/// whose decoding the end of the source is an error of `T`'s.
///
/// The source answers whether it has ended without giving up a byte
/// ([`AtEnd`]). A `T` that keeps the source keeps it in `Some`; at the end,
/// a source given by value is dropped with the `None`. With
/// [`MaybeKeepsIo`](crate::staged::MaybeKeepsIo), the inner variant
/// determines whether `Some` retains that source.
impl<'x, S, T> DecodeOn<&'x mut S> for Option<T>
where
    S: ReceiverAccess<Family: AtEnd>,
    T: DecodeOn<&'x mut S>,
    Option<T::Decoded>: AttachIo<S, Option<T>>,
{
    type Error = DecodeOptionError<<S::Family as AtEnd>::RemainderError, T::Error>;
    type Decoded = Option<T::Decoded>;
    type DecodingOn = impl Future<Output = Result<Option<T::Decoded>, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            if io.at_end().await.context(decode_option_error::AtEndSnafu)? {
                return Ok(None);
            }
            T::decode_on(io)
                .await
                .map(Some)
                .context(decode_option_error::ValueSnafu)
        }
    }
}

/// Why a value that may be absent failed to decode, from a source whose
/// remainder queries fail with `E`, into a value that fails with `V`.
#[derive(Debug, Snafu)]
#[snafu(module(decode_option_error), visibility(pub(crate)))]
pub enum DecodeOptionError<E, V> {
    /// The source could not tell whether it had ended.
    #[snafu(display("the source could not tell whether it had ended"))]
    AtEnd {
        /// The error returned by the end-of-source query.
        source: E,
    },
    /// The source had not ended, and the value failed.
    #[snafu(display("the value failed"))]
    Value {
        /// The error decoding the present value.
        source: V,
    },
}
