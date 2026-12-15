//! The byte values: arrays, slices and `Bytes`.
use crate::{DecodeOn, EncodeOn, KnownLen};
use alloc::vec::Vec;
use bytes::{Bytes, BytesMut};
use nitori_call::{DirectAccess, ReceiverAccess};
use nitori_io::{
    Combine, Read, Write,
    calls::{
        ReadArrayError, ReadArrayExt as _, WriteAllError, WriteAllExt as _, WriteArrayError,
        WriteArrayExt as _,
    },
};

/// Reads as many bytes as the array holds, from a source without metadata.
impl<'x, S, const N: usize> DecodeOn<&'x mut S> for [u8; N]
where
    S: ReceiverAccess<Family: Read<Metadata = ()>>,
{
    type Error = ReadArrayError<<S::Family as Read>::Error>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(source: &'x mut S) -> Self::DecodingOn {
        async move { Ok(source.read_array::<N>().await?.value) }
    }
}

/// Writes the array whole with the write options `()` and
/// returns the merged report.
impl<'x, S, const N: usize> EncodeOn<&'x mut S> for [u8; N]
where
    S: ReceiverAccess<Family: Write<(), Report: Combine>>,
{
    type Output = <S::Family as Write<()>>::Report;
    type Error = WriteArrayError<<S::Family as Write<()>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(self, sink: &'x mut S) -> Self::EncodingOn {
        async move { sink.write_array(self, ()).await }
    }
}

/// Writes the slice whole with the write options `()` and
/// returns the merged report.
impl<'x, S> EncodeOn<&'x mut S> for &[u8]
where
    S: ReceiverAccess<Family: Write<(), Report: Combine>>,
{
    type Output = <S::Family as Write<()>>::Report;
    type Error = WriteAllError<<S::Family as Write<()>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(self, sink: &'x mut S) -> Self::EncodingOn {
        async move { sink.write_all(self, ()).await }
    }
}

/// Writes the bytes whole with the write options `()` and
/// returns the merged report.
impl<'x, S> EncodeOn<&'x mut S> for Bytes
where
    S: ReceiverAccess<Family: Write<(), Report: Combine>>,
{
    type Output = <S::Family as Write<()>>::Report;
    type Error = WriteAllError<<S::Family as Write<()>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(self, sink: &'x mut S) -> Self::EncodingOn {
        async move { sink.write_all(self, ()).await }
    }
}

/// Writes the bytes a value in memory holds, whole, with the write options
/// `()` and returns the merged report: the same bytes its access counts as
/// its exact remaining length.
macro_rules! encode_bytes {
    ($([$($g:tt)*] $ty:ty => |$this:ident| $buf:expr;)+) => {$(
        impl<'x, S, $($g)*> EncodeOn<&'x mut S> for $ty
        where
            S: ReceiverAccess<Family: Write<(), Report: Combine>>,
        {
            type Output = <S::Family as Write<()>>::Report;
            type Error = WriteAllError<<S::Family as Write<()>>::Error>;
            type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
            fn encode_on(self, sink: &'x mut S) -> Self::EncodingOn {
                let $this = self;
                async move { sink.write_all($buf, ()).await }
            }
        }
    )+};
}
encode_bytes! {
    [] BytesMut => |this| this;
    [] Vec<u8> => |this| Bytes::from(this);
    [] &mut [u8] => |this| &*this;
}
// Writes the bytes from the cursor's position on.
#[cfg(feature = "std")]
encode_bytes! {
    [T: AsRef<[u8]>] std::io::Cursor<T> => |this| this;
}

/// A value in memory wrapped as its own access encodes as the value does.
impl<'x, S, V> EncodeOn<&'x mut S> for DirectAccess<V>
where
    V: EncodeOn<&'x mut S>,
{
    type Output = V::Output;
    type Error = V::Error;
    type Encoded = V::Encoded;
    type EncodingOn = V::EncodingOn;
    fn encode_on(self, sink: &'x mut S) -> Self::EncodingOn {
        self.0.encode_on(sink)
    }
}

/// A value in memory wrapped as its own access has the length the value has.
impl<V: KnownLen> KnownLen for DirectAccess<V> {
    type Length = V::Length;
    fn known_len(&self) -> V::Length {
        self.0.known_len()
    }
}

/// Byte values in memory know their length at once.
macro_rules! known_len {
    ($([$($g:tt)*] $ty:ty => |$this:ident| $len:expr;)+) => {$(
        impl<$($g)*> KnownLen for $ty {
            type Length = usize;
            fn known_len(&self) -> usize {
                let $this = self;
                $len
            }
        }
    )+};
}
known_len! {
    [const N: usize] [u8; N] => |_this| N;
    [] &[u8] => |this| this.len();
    [] Bytes => |this| this.len();
}
