//! Each adapter forwards the capabilities it does not change: a read limit
//! writes, a write limit reads, a metadata merger writes, an options mapping
//! reads.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    Combine,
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
