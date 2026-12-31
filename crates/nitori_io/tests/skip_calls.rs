//! The skip operations: an exact count, reporting what was left at EOF or on
//! failure, and skipping to EOF.
#![feature(impl_trait_in_assoc_type)]
use bytes::{BufMut, Bytes};
use core::{
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    ByteLength, Infinite,
    adapters::{ReadLimit, ReadSkip},
    calls::{SkipExactError, SkipRemainder},
    prelude::*,
};

#[test]
fn the_remainder_preserves_the_counts_value_traits() {
    fn value<T: Copy + core::fmt::Debug + Ord + core::hash::Hash>() {}
    value::<SkipRemainder<u64>>();
}

#[test]
fn skips_an_exact_count() {
    let mut input = &b"abcdef"[..];
    assert!(input.sync_skip_exact_unpin(4usize).is_ok());
    assert_eq!(input, b"ef");
    let mut input = Bytes::from_static(b"abc");
    assert!(input.sync_skip_exact_unpin(3u8).is_ok());
    assert!(input.is_empty());
}

/// A run of zeroes that can be longer than the address space.
struct Zeroes {
    remaining: u128,
    requests: Vec<usize>,
}
nitori_call::family_receiver!(impl [] for Zeroes);

impl Read for Zeroes {
    type Metadata = ();
    type Error = !;
    fn poll_read<'v, B: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        out: &mut B,
    ) -> Poll<Result<Option<nitori_io::ReadSegment<()>>, !>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        let count = this.remaining.limit(out.remaining_mut().min(1));
        out.put_bytes(0, count);
        this.remaining.deduct(count);
        Poll::Ready(Ok(segment(count)))
    }
}

impl Skip for Zeroes {
    fn poll_skip<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        maximum: usize,
    ) -> Poll<Result<Option<usize>, !>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        this.requests.push(maximum);
        if this.remaining == 0 {
            return Poll::Ready(Ok(None));
        }
        let count = this.remaining.limit(maximum);
        this.remaining.deduct(count);
        Poll::Ready(Ok(Some(count)))
    }
}

#[test]
fn wide_skips_use_native_steps_and_keep_the_full_remainder() {
    let step = usize::MAX as u128;
    let mut source = Zeroes {
        remaining: 2 * step + 7,
        requests: Vec::new(),
    };
    source.sync_skip_exact_unpin(step + 3).unwrap();
    assert_eq!(source.requests, [usize::MAX, 3]);
    assert_eq!(source.remaining, step + 4);

    source.requests.clear();
    source.sync_skip_to_end_unpin().unwrap();
    assert_eq!(source.requests, [usize::MAX; 3]);
    assert_eq!(source.remaining, 0);

    let mut input = &b"abc"[..];
    let error = input.sync_skip_exact_unpin(u128::MAX).unwrap_err();
    assert_eq!(error.remaining(), &(u128::MAX - 3));
}

#[test]
fn eof_reports_what_was_left_to_skip() {
    let mut input = &b"abc"[..];
    let error = input.sync_skip_exact_unpin(5usize).unwrap_err();
    assert!(matches!(error, SkipExactError::Incomplete { ref remaining } if *remaining.get() == 2));
    assert_eq!(*error.remaining(), 2);
    assert!(error.host_error().is_none());
    assert_eq!(error.to_string(), "source ended with 2 bytes left to skip");
    assert!(input.is_empty());
}

#[test]
fn a_host_failure_reports_what_was_left_and_the_host_error() {
    let mut input = ReadSkip::new(ThenFail(b"ab"));
    let error = input.sync_skip_exact_unpin(u128::MAX).unwrap_err();
    assert_eq!(*error.remaining(), u128::MAX - 2);
    assert_eq!(error.host_error(), Some(&Broken));
    assert!(matches!(
        error,
        SkipExactError::Receiver {
            source: Broken,
            remaining
        } if *remaining.get() == u128::MAX - 2
    ));
}

#[test]
fn a_zero_count_completes_without_polling_the_source() {
    let mut input = ReadSkip::new(ThenFail(b""));
    assert!(input.sync_skip_exact_unpin(0usize).is_ok());
}

#[test]
fn skips_many_polls_through_scratch_reads() {
    let bytes = [1; 20_000];
    let mut input = ReadSkip::new(&bytes[..]);
    assert!(input.sync_skip_exact_unpin(19_999usize).is_ok());
    assert_eq!(input.into_inner(), [1]);
}

#[test]
fn skips_to_the_end() {
    let mut input = &b"abcdef"[..];
    assert!(input.sync_skip_to_end_unpin().is_ok());
    assert!(input.is_empty());
    let mut framed = ReadLimit::new(&b"abcdef"[..], 4u8);
    assert!(framed.sync_skip_to_end_unpin().is_ok());
    assert_eq!(framed.get_ref(), &&b"ef"[..]);
    assert_eq!(framed.quota(), &0);
}

#[test]
fn skipping_to_the_end_returns_the_host_error() {
    let mut input = ReadSkip::new(ThenFail(b"abc"));
    assert_eq!(input.sync_skip_to_end_unpin(), Err(Broken));
}

/// Skips `length` bytes within a budget of `budget` on the access, then the
/// rest of the budget, and returns both results.
#[call(sync)]
async fn skip_in_frame<F: Skip>(
    io: &mut impl ReceiverAccess<Family = F>,
    budget: u16,
    length: usize,
) -> (
    Result<(), SkipExactError<F::Error, usize>>,
    Result<(), F::Error>,
) {
    let mut frame = ReadLimit::new(&mut *io, budget);
    let exact = frame.skip_exact(length).await;
    let rest = frame.skip_to_end().await;
    (exact, rest)
}

#[test]
fn both_operations_run_inside_an_operation() {
    let mut input = &b"abcdefgh"[..];
    let (exact, rest) = input.sync_skip_in_frame_unpin(5, 2);
    assert!(exact.is_ok() && rest.is_ok());
    assert_eq!(input, b"fgh");
    let (exact, rest) = input.sync_skip_in_frame_unpin(2, 3);
    assert_eq!(*exact.unwrap_err().remaining(), 1);
    assert!(rest.is_ok());
    assert_eq!(input, b"h");
}

#[test]
fn skipping_to_the_end_accepts_an_infinite_quota() {
    let mut input = ReadLimit::new(&b"abc"[..], Infinite);
    assert!(input.sync_skip_to_end_unpin().is_ok());
    assert!(input.get_ref().is_empty());
}

/// Reads its bytes, then fails.
struct ThenFail(&'static [u8]);
#[derive(Debug, PartialEq)]
struct Broken;
nitori_call::family_receiver!(impl [] for ThenFail);
impl Read for ThenFail {
    type Error = Broken;
    type Metadata = ();
    fn poll_read<'v, B: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        out: &mut B,
    ) -> Poll<Result<Option<nitori_io::ReadSegment<Self::Metadata>>, Broken>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if this.0.is_empty() {
            return Poll::Ready(Err(Broken));
        }
        let count = Ord::min(out.remaining_mut(), this.0.len());
        out.put_slice(&this.0[..count]);
        this.0 = &this.0[count..];
        Poll::Ready(Ok(segment(count)))
    }
}

fn segment(count: usize) -> Option<nitori_io::ReadSegment<()>> {
    core::num::NonZeroUsize::new(count).map(|count| nitori_io::ReadSegment {
        count,
        metadata: (),
    })
}
