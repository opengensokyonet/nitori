//! Values that keep a borrowed source or sink, decoded or encoded through
//! [`DecodeFrom`] and [`EncodeInto`] on an access, are `Send` in a call
//! generic over the access.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{OnAccess, ReceiverAccess, call};
use nitori_codec::{
    DecodeFrom, DecodeOn, EncodeInto, EncodeOn,
    prelude::*,
    staged::{KeepsIo, MapIo},
};
use nitori_io::{
    AtEnd, Read, Write,
    calls::{ReadArrayError, WriteArrayError},
};

/// A tag, and the IO the rest is read from or written into.
#[derive(MapIo)]
#[map_io(I)]
struct Held<I> {
    tag: u8,
    io: I,
}

impl<'x, A> DecodeOn<&'x mut A> for Held<A>
where
    A: ReceiverAccess<Family: Read<Metadata = ()>>,
{
    type Error = ReadArrayError<<A::Family as Read>::Error>;
    type Decoded = KeepsIo<Self>;

    type DecodingOn = impl Future<Output = Result<KeepsIo<Self>, Self::Error>>;
    fn decode_on(io: &'x mut A) -> Self::DecodingOn {
        async move {
            let [tag] = io.decode::<[u8; 1]>().await?;
            Ok(KeepsIo::new(|io| Held { tag, io }))
        }
    }
}

struct Tag(u8);

impl<'x, A> EncodeOn<&'x mut A> for Tag
where
    A: ReceiverAccess<Family: Write<(), Report = ()>>,
{
    type Output = Held<A>;
    type Error = WriteArrayError<<A::Family as Write<()>>::Error>;
    type Encoded = KeepsIo<Held<A>>;

    type EncodingOn = impl Future<Output = Result<KeepsIo<Held<A>>, Self::Error>>;
    fn encode_on(self, io: &'x mut A) -> Self::EncodingOn {
        async move {
            io.encode([self.0]).await?;
            Ok(KeepsIo::new(|io| Held { tag: self.0, io }))
        }
    }
}

/// Checks that `future` is `Send`, then runs it.
fn send<T: Future + Send>(future: T) -> T::Output {
    nitori_call::__private::run_sync(future)
}

#[call]
async fn held_then_rest<A: ReceiverAccess<Family: Read<Metadata = (), Error = !>>>(
    io: &mut A,
) -> [u8; 2] {
    let held = <Held<_> as DecodeFrom<_, OnAccess>>::decode_from(&mut *io)
        .await
        .unwrap();
    let [rest] = held.io.decode::<[u8; 1]>().await.unwrap();
    [held.tag, rest]
}

#[test]
fn a_value_that_keeps_a_borrowed_source_is_send() {
    let mut io = &b"xyz"[..];
    assert_eq!(send(io.held_then_rest_unpin()), *b"xy");
    assert_eq!(io, b"z");
}

#[call]
async fn optional_held<A>(io: &mut A) -> Option<u8>
where
    A: ReceiverAccess<Family: Read<Metadata = (), Error = !> + AtEnd<RemainderError = !>>,
{
    <Option<Held<_>> as DecodeFrom<_, OnAccess>>::decode_from(&mut *io)
        .await
        .unwrap()
        .map(|held| held.tag)
}

#[test]
fn an_optional_value_that_keeps_a_borrowed_source_is_send() {
    let mut io = &b"x"[..];
    assert_eq!(send(io.optional_held_unpin()), Some(b'x'));
    assert_eq!(send(io.optional_held_unpin()), None);
}

#[call]
async fn tag_then_rest<A: ReceiverAccess<Family: Write<(), Report = (), Error = !>>>(io: &mut A) {
    let written = <Tag as EncodeInto<_, OnAccess>>::encode_into(Tag(b'x'), &mut *io)
        .await
        .unwrap();
    written.io.encode(*b"y").await.unwrap();
}

#[test]
fn an_output_that_keeps_a_borrowed_sink_is_send() {
    let mut io = Vec::new();
    send(io.tag_then_rest_unpin());
    assert_eq!(io, b"xy");
}

/// `io.decode` for a value that keeps the borrowed source.
#[call]
async fn held_by_method<A: ReceiverAccess<Family: Read<Metadata = (), Error = !>>>(
    io: &mut A,
) -> [u8; 2] {
    let held = io.decode::<Held<_>>().await.unwrap();
    let [rest] = held.io.decode::<[u8; 1]>().await.unwrap();
    [held.tag, rest]
}

#[test]
fn decoding_by_method_is_send() {
    let mut io = &b"xyz"[..];
    assert_eq!(send(io.held_by_method_unpin()), *b"xy");
}

/// `io.encode` for an output that keeps the borrowed sink.
#[call]
async fn tag_by_method<A: ReceiverAccess<Family: Write<(), Report = (), Error = !>>>(io: &mut A) {
    let written = io.encode(Tag(b'x')).await.unwrap();
    written.io.encode(*b"y").await.unwrap();
}

#[test]
fn encoding_by_method_is_send() {
    let mut io = Vec::new();
    send(io.tag_by_method_unpin());
    assert_eq!(io, b"xy");
}
