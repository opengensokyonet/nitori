//! A payload taken through one entry, as a protocol writer that frames it
//! does: the length from the access the payload provides, then the payload
//! encoded into the sink. A byte value in memory is wrapped as its own access
//! ([`DirectAccess`]); a source is wrapped first ([`Chunks`]).
#![feature(impl_trait_in_assoc_type)]
use bytes::{Bytes, BytesMut};
use core::num::NonZeroUsize;
use nitori_call::{DirectAccess, ProvideAccess, ReceiverAccess, call};
use nitori_codec::{EncodeInto, payload::Chunks};
use nitori_io::{
    AtEnd, AtEndExt as _, ExactLen, ExactLenExt as _, ReadChunk, Write, calls::ReadArrayExt as _,
};
use std::io::Cursor;

/// Checks that `future` is `Send`, then runs it.
fn send<T: Future + Send>(future: T) -> T::Output {
    nitori_call::__private::run_sync(future)
}

/// The one entry: ask the payload's exact remaining length through the
/// access it provides, then encode it into `sink`.
async fn single_entry<P, S>(mut payload: P, sink: S) -> usize
where
    P: ProvideAccess<AccessFamily: ExactLen<Length = usize>> + EncodeInto<S>,
{
    let Ok(length) = payload.remaining_len().await else {
        panic!("the payload cannot tell its length");
    };
    let Ok(_) = payload.encode_into(sink).await else {
        panic!("the payload was not written");
    };
    length
}

#[call]
async fn each_value<F: Write<(), Report = (), Error = !>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Vec<usize> {
    let mut slice = *b"mut";
    let mut cursor = Cursor::new(&b"xcursor"[..]);
    cursor.set_position(1);
    vec![
        single_entry(DirectAccess(Bytes::from_static(b"bytes")), &mut *io).await,
        single_entry(DirectAccess(&b"slice"[..]), &mut *io).await,
        single_entry(DirectAccess(*b"array"), &mut *io).await,
        single_entry(DirectAccess(BytesMut::from(&b"bytesmut"[..])), &mut *io).await,
        single_entry(DirectAccess(b"vec".to_vec()), &mut *io).await,
        single_entry(DirectAccess(&mut slice[..]), &mut *io).await,
        single_entry(DirectAccess(cursor), &mut *io).await,
    ]
}

#[test]
fn each_byte_value_tells_the_length_it_writes() {
    let mut output = Vec::new();
    let lengths = send(output.each_value_unpin());
    assert_eq!(lengths, [5, 5, 5, 8, 3, 3, 6]);
    assert_eq!(output, b"bytesslicearraybytesmutvecmutcursor");
}

#[call]
async fn through_chunks<F, G>(
    source: &mut impl ReceiverAccess<Family = F>,
    sink: &mut impl ReceiverAccess<Family = G>,
) -> usize
where
    F: ReadChunk<Metadata = ()> + ExactLen<Length = usize>,
    G: Write<(), Report = (), Error = !>,
{
    let payload = Chunks {
        source,
        chunk_maximum: NonZeroUsize::MIN,
    };
    single_entry(payload, sink).await
}

#[test]
fn a_wrapped_source_tells_the_length_it_writes() {
    let mut source = Bytes::from_static(b"chunks");
    let mut output = Vec::new();
    assert_eq!(send((&mut source, &mut output).through_chunks_unpin()), 6);
    assert_eq!(output, b"chunks");
    assert!(source.is_empty());
}

/// A wrapped source's length fails as the source's does.
fn remainder_error<P, E>(_: &P)
where
    P: ProvideAccess<AccessFamily: AtEnd<RemainderError = E>>,
{
}

#[test]
fn the_remainder_error_is_the_values_or_the_sources() {
    remainder_error::<_, !>(&DirectAccess(Bytes::new()));
    remainder_error::<_, !>(&DirectAccess([0u8; 2]));
    let mut source = DirectAccess(&b""[..]);
    remainder_error::<_, !>(&Chunks {
        source: &mut source,
        chunk_maximum: NonZeroUsize::MIN,
    });
}

#[test]
fn a_value_read_through_its_access_writes_the_rest() {
    let mut payload = DirectAccess(Bytes::from_static(b"abc"));
    let first = nitori_call::__private::run_sync(payload.read_array::<1>()).unwrap();
    assert_eq!(first.value, *b"a");
    let mut output = DirectAccess(Vec::new());
    assert_eq!(
        nitori_call::__private::run_sync(single_entry(payload, &mut output)),
        2
    );
    assert_eq!(output.into_inner(), b"bc");
}

#[test]
fn an_empty_array_is_at_its_end() {
    let mut empty = DirectAccess([0u8; 0]);
    assert_eq!(nitori_call::__private::run_sync(empty.at_end()), Ok(true));
    let mut full = DirectAccess([0u8; 1]);
    assert_eq!(nitori_call::__private::run_sync(full.at_end()), Ok(false));
}

#[test]
fn the_wrapper_has_the_known_length_of_its_value() {
    use nitori_codec::KnownLen as _;
    assert_eq!(DirectAccess(*b"ab").known_len(), 2);
    assert_eq!(DirectAccess(Bytes::from_static(b"abc")).known_len(), 3);
}
