//! A payload taken through one entry, as a protocol writer that frames it
//! does: the length from the access the payload provides, then the payload
//! encoded into the sink. The entry converts byte values to [`DirectAccess`]
//! and uses accesses such as [`Chunks`] unchanged.
#![feature(impl_trait_in_assoc_type)]
use bytes::{Bytes, BytesMut};
use core::num::NonZeroUsize;
use nitori_call::{DirectAccess, IntoReceiverAccess, ProvideAccess, ReceiverAccess, call};
use nitori_codec::{EncodeInto, payload::Chunks};
use nitori_io::{
    AtEnd, AtEndExt as _, ExactLen, ExactLenExt as _, ReadChunk, Write, calls::ReadArrayExt as _,
};

// Calls hold receiver slots, which are Send only with the std feature.
#[cfg(feature = "std")]
fn run<T: Future + Send>(future: T) -> T::Output {
    nitori_call::__private::run_sync(future)
}

#[cfg(not(feature = "std"))]
use nitori_call::__private::run_sync as run;

/// The one entry: ask the payload's exact remaining length through the
/// access it provides, then encode it into `sink`.
async fn single_entry<P, S>(payload: P, sink: S) -> usize
where
    P: IntoReceiverAccess,
    P::Access: ReceiverAccess<Family: ExactLen<Length = usize>> + EncodeInto<S>,
{
    let mut payload = payload.into_receiver_access();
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
    vec![
        single_entry(Bytes::from_static(b"bytes"), &mut *io).await,
        single_entry(&b"slice"[..], &mut *io).await,
        single_entry(*b"array", &mut *io).await,
        single_entry(BytesMut::from(&b"bytesmut"[..]), &mut *io).await,
        single_entry(b"vec".to_vec(), &mut *io).await,
        single_entry(&mut slice[..], &mut *io).await,
    ]
}

#[test]
fn each_byte_value_tells_the_length_it_writes() {
    let mut output = Vec::new();
    let lengths = run(output.each_value_unpin());
    assert_eq!(lengths, [5, 5, 5, 8, 3, 3]);
    assert_eq!(output, b"bytesslicearraybytesmutvecmut");
}

#[cfg(feature = "std")]
#[test]
fn a_cursor_writes_only_the_bytes_after_its_position() {
    let mut cursor = std::io::Cursor::new(&b"xcursor"[..]);
    cursor.set_position(1);
    let mut output = DirectAccess(Vec::new());
    assert_eq!(run(single_entry(cursor, &mut output)), 6);
    assert_eq!(output.into_inner(), b"cursor");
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
    assert_eq!(run((&mut source, &mut output).through_chunks_unpin()), 6);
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
    let first = run(payload.read_array::<1>()).unwrap();
    assert_eq!(first.value, *b"a");
    let mut output = DirectAccess(Vec::new());
    assert_eq!(run(single_entry(payload, &mut output)), 2);
    assert_eq!(output.into_inner(), b"bc");
}

#[test]
fn an_empty_array_is_at_its_end() {
    let mut empty = DirectAccess([0u8; 0]);
    assert_eq!(run(empty.at_end()), Ok(true));
    let mut full = DirectAccess([0u8; 1]);
    assert_eq!(run(full.at_end()), Ok(false));
}

#[test]
fn the_wrapper_has_the_known_length_of_its_value() {
    use nitori_io::KnownLen as _;
    assert_eq!(DirectAccess(*b"ab").known_len(), 2);
    assert_eq!(DirectAccess(Bytes::from_static(b"abc")).known_len(), 3);
}

#[test]
fn direct_access_is_empty_iff_the_encoding_is_empty() {
    let mut empty = DirectAccess(&b""[..]);
    assert_eq!(run(empty.at_end()), Ok(true));
    assert_eq!(run(empty.remaining_len()), Ok(0));
    let mut output = DirectAccess(Vec::new());
    let mut full = DirectAccess(*b"xyz");
    assert_eq!(run(full.at_end()), Ok(false));
    assert_eq!(run(full.remaining_len()), Ok(3));
    assert_eq!(run(single_entry(full, &mut output)), 3);
    assert_eq!(output.into_inner(), b"xyz");
}
