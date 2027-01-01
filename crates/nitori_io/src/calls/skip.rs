//! Skip operations and their operation-specific failures.
use crate::{ByteLength, Skip as SkipHost, SkipExt as _};
use core::fmt;
use nitori_call::{ReceiverAccess, call};
use snafu::{IntoError, Snafu};

/// Skip exactly `length` bytes, reporting premature EOF with what was left.
///
/// Each poll requests at most `usize::MAX` bytes and never more than the
/// remaining budget. A zero length completes without polling the source.
/// The remainder retains the caller's length type even on early EOF.
#[call(sync)]
pub async fn skip_exact<F, L: ByteLength>(
    io: &mut impl ReceiverAccess<Family = F>,
    length: L,
) -> Result<(), SkipExactError<F::Error, L>>
where
    F: SkipHost,
{
    let mut remaining = length;
    loop {
        let maximum = remaining.limit(usize::MAX);
        if maximum == 0 {
            return Ok(());
        }
        match io.skip(maximum).await {
            Ok(Some(count)) => {
                assert!(count > 0 && count <= maximum, "invalid skip count");
                remaining.deduct(count);
            }
            Ok(None) => {
                return Err(skip_exact_error::IncompleteSnafu {
                    remaining: SkipRemainder(remaining),
                }
                .build());
            }
            Err(source) => {
                return Err(skip_exact_error::ReceiverSnafu {
                    remaining: SkipRemainder(remaining),
                }
                .into_error(source));
            }
        }
    }
}

/// A positive count left to skip. Only a failed skip exposes this count.
///
/// ```compile_fail,E0423
/// use nitori_io::calls::SkipRemainder;
/// let _ = SkipRemainder(0u64);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkipRemainder<C>(C);

impl<C> SkipRemainder<C> {
    /// Borrow the remaining count in the caller's length type.
    pub const fn get(&self) -> &C {
        &self.0
    }
}

impl<C: fmt::Display> fmt::Display for SkipRemainder<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Failures that [`skip_exact`] can produce. Each carries the count that was
/// still to be skipped, which is never zero.
#[derive(Debug, Snafu)]
#[snafu(module(skip_exact_error), visibility(pub(crate)))]
pub enum SkipExactError<E, C> {
    /// The source reached EOF before the requested count was skipped.
    #[snafu(display("source ended with {remaining} bytes left to skip"))]
    Incomplete {
        /// Bytes still to skip at EOF.
        remaining: SkipRemainder<C>,
    },
    /// The host failed while skipping; `remaining` is the count still to be
    /// skipped when it did.
    #[snafu(display("skip failed with {remaining} bytes left"))]
    Receiver {
        /// The error returned by the source.
        source: E,
        /// Bytes still to skip when the source failed.
        remaining: SkipRemainder<C>,
    },
}

impl<E, C> SkipExactError<E, C> {
    /// The count that was still to be skipped when the operation failed.
    pub fn remaining(&self) -> &C {
        match self {
            Self::Incomplete { remaining } | Self::Receiver { remaining, .. } => remaining.get(),
        }
    }

    /// The original host error, if the failure came from the host.
    pub fn host_error(&self) -> Option<&E> {
        match self {
            Self::Receiver { source, .. } => Some(source),
            Self::Incomplete { .. } => None,
        }
    }
}

/// Skip until EOF in steps of up to `usize::MAX` bytes. The total may
/// exceed `usize`, so this operation does not accumulate it. Query
/// [`ExactLen`](crate::ExactLen) first to know the length.
/// The only failure is the source's own, which is returned as it is.
#[call(sync)]
pub async fn skip_to_end<F>(io: &mut impl ReceiverAccess<Family = F>) -> Result<(), F::Error>
where
    F: SkipHost,
{
    while let Some(count) = io.skip(usize::MAX).await? {
        assert!(count > 0, "skip made no progress");
    }
    Ok(())
}
