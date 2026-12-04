//! Each adapter forwards the capabilities it does not change: a read limit
//! writes, a write limit reads, a metadata merger writes, an options mapping
//! reads.
#![feature(impl_trait_in_assoc_type)]
use bytes::{BufMut as _, BytesMut};
use core::{
    fmt::Debug,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll, Waker},
};
use nitori_call::{Receiver, ReceiverAccess, call};
use nitori_io::{
    Combine, Filled, LentOutcome,
    adapters::{FixedOptions, MappedOptions, MergedMetadata, ReadLimit, WriteLimit},
    calls::{ReadArrayError, WriteAllError},
    prelude::*,
};

#[call(sync)]
async fn read_two<F: Read<Metadata: Combine>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    io.read_array::<2>().await.map(|read| read.value)
}

#[call(sync)]
async fn write_two<F: Write<(), Report: Combine>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<(), WriteAllError<<F as Write<()>>::Error>> {
    io.write_all(&b"ab"[..], ()).await.map(|_| ())
}

#[test]
fn a_read_limit_writes_without_counting() {
    let mut limited = ReadLimit::new(Vec::new(), 1usize);
    limited.sync_write_two_unpin().unwrap();
    assert_eq!(limited.quota(), &1);
    assert_eq!(limited.get_ref(), b"ab");
}

#[test]
fn a_write_limit_reads_without_counting() {
    let mut limited = WriteLimit::new(&b"abc"[..], 1);
    assert_eq!(limited.sync_read_two_unpin().unwrap(), *b"ab");
    assert_eq!(limited.get_ref(), &&b"c"[..]);
}

#[test]
fn a_metadata_merger_writes() {
    let mut merged = MergedMetadata::new(Vec::new(), ());
    merged.sync_write_two_unpin().unwrap();
    assert_eq!(merged.get_ref(), b"ab");
}

#[test]
fn an_options_mapping_reads() {
    let mut mapped = MappedOptions::new(&b"abc"[..], FixedOptions(()));
    assert_eq!(mapped.sync_read_two_unpin().unwrap(), *b"ab");
}

/// Lend `sink` for at most `wanted` bytes and put `bytes` in the grant:
/// the count the sink kept, if it kept any.
fn lend_bytes<S>(sink: &mut S, wanted: usize, bytes: &[u8]) -> Option<usize>
where
    S: Receiver + Unpin,
    S::Family: WriteLent<(), Report = ()>,
    <S::Family as Write<()>>::Error: Debug,
{
    let Poll::Ready(polled) = Pin::new(sink).poll_write_lent(
        &mut Context::from_waker(Waker::noop()),
        NonZeroUsize::new(wanted).unwrap(),
        |lent| {
            let granted = lent.granted().get();
            lent.buffer().put_slice(&bytes[..bytes.len().min(granted)]);
            Ok::<_, !>(Filled {
                value: (),
                options: (),
            })
        },
    ) else {
        panic!("a growable sink does not wait");
    };
    match polled.unwrap() {
        Some(LentOutcome::Kept(segment)) => Some(segment.count.get()),
        Some(_) => panic!("expected a kept segment"),
        None => None,
    }
}

#[test]
fn a_read_limit_lends_its_sink_without_counting() {
    let mut limited = ReadLimit::new(BytesMut::from(&b"xy"[..]), 1usize);
    assert_eq!(lend_bytes(&mut limited, 8, b"abc"), Some(3));
    assert_eq!(limited.quota(), &1);
    assert_eq!(&limited.get_ref()[..], b"xyabc");
}

#[test]
fn a_metadata_merger_lends_its_sink() {
    let mut merged = MergedMetadata::new(BytesMut::from(&b"xy"[..]), ());
    assert_eq!(lend_bytes(&mut merged, 8, b"abc"), Some(3));
    assert_eq!(&merged.get_ref()[..], b"xyabc");
}

#[call(sync)]
async fn query_end<F: AtEnd>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<bool, F::RemainderError> {
    io.at_end().await
}

#[call(sync)]
async fn query_len<F: ExactLen>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<F::Length, <F as AtEnd>::RemainderError> {
    io.remaining_len().await
}

#[test]
fn an_options_mapping_skips_and_answers_queries_on_its_source() {
    let mut mapped = MappedOptions::new(&b"abcd"[..], FixedOptions(()));
    assert_eq!(mapped.sync_query_len_unpin(), Ok(4));
    assert_eq!(mapped.sync_query_end_unpin(), Ok(false));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(Some(3)));
    assert_eq!(mapped.get_ref(), &&b"d"[..]);
    assert_eq!(mapped.sync_query_len_unpin(), Ok(1));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(Some(1)));
    assert_eq!(mapped.sync_query_end_unpin(), Ok(true));
    assert_eq!(mapped.sync_query_len_unpin(), Ok(0));
    assert_eq!(mapped.sync_skip_unpin(3usize), Ok(None));
}

#[test]
fn a_write_limit_skips_and_answers_queries_on_its_source() {
    let mut limited = WriteLimit::new(&b"abcd"[..], 1);
    assert_eq!(limited.sync_query_len_unpin(), Ok(4));
    assert_eq!(limited.sync_query_end_unpin(), Ok(false));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(Some(3)));
    assert_eq!(limited.get_ref(), &&b"d"[..]);
    assert_eq!(limited.sync_query_len_unpin(), Ok(1));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(Some(1)));
    assert_eq!(limited.sync_query_end_unpin(), Ok(true));
    assert_eq!(limited.sync_query_len_unpin(), Ok(0));
    assert_eq!(limited.sync_skip_unpin(3usize), Ok(None));
}
