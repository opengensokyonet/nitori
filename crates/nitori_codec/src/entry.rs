//! The entry points the framework gives for each value.
use crate::{
    DecodeFrom, DecodeOn, EncodeInto, EncodeOn,
    staged::{AttachIo, KeepsIo, MapIo, Vacant},
};
use core::{future::Future, marker::PhantomData};
use nitori_call::ReceiverAccess;

/// Only the framework implements [`DecodeFrom`] and [`EncodeInto`].
#[derive(Debug)]
pub struct Framework(());

/// A value decoded on the access it is given: a value that keeps the source
/// gets it once it is decoded.
///
/// The future is the one `DecodeDetached` gives for the value named
/// without the source, so that a value that keeps a borrowed source is
/// decoded in a `Send` future in a generic call (rust#100013).
impl<S, V> DecodeFrom<S> for V
where
    S: ReceiverAccess,
    V: DecodeOn<S>,
    <V::Decoded as AttachIo<S, V>>::__Detached: DecodeDetached<S, Value = V>,
{
    type Error = V::Error;
    #[allow(refining_impl_trait)]
    fn decode_from(
        source: S,
    ) -> <<V::Decoded as AttachIo<S, V>>::__Detached as DecodeDetached<S>>::Decoding {
        <<V::Decoded as AttachIo<S, V>>::__Detached as DecodeDetached<S>>::decode_detached(source)
    }
    fn __framework(_: Framework) {}
}

/// A value named without the source it is decoded from, which decodes it
/// on `S` and gives it the source.
///
/// Every type in the future is named from `Self` and `S`, so that the
/// lifetimes of a borrowed source appear once in it.
pub trait DecodeDetached<S>: Sized {
    /// The value with the source.
    type Value: DecodeOn<S>;
    /// The decoding.
    type Decoding: Future<Output = Result<Self::Value, <Self::Value as DecodeOn<S>>::Error>>;
    /// Decode the value on `source`, giving it the source if it keeps it.
    fn decode_detached(source: S) -> Self::Decoding;
}

/// A value that keeps nothing of the source.
pub struct Unkept<V>(PhantomData<fn() -> V>);

impl<S: ReceiverAccess, V: DecodeOn<S, Decoded = V>> DecodeDetached<S> for Unkept<V> {
    type Value = V;
    type Decoding = impl Future<Output = Result<V, V::Error>>;
    fn decode_detached(mut source: S) -> Self::Decoding {
        async move { V::decode_on(&mut source).await }
    }
}

/// A value that keeps the source, as `D` with the source's place vacant.
pub struct Kept<D>(PhantomData<fn() -> D>);

impl<S, D> DecodeDetached<S> for Kept<D>
where
    S: ReceiverAccess,
    D: MapIo<Io = Vacant>,
    D::With<S>: DecodeOn<S, Decoded = KeepsIo<D::With<S>>> + MapIo<Io = S, With<Vacant> = D>,
{
    type Value = D::With<S>;
    type Decoding = impl Future<Output = Result<D::With<S>, <D::With<S> as DecodeOn<S>>::Error>>;
    fn decode_detached(mut source: S) -> Self::Decoding {
        async move {
            let decoded = D::With::<S>::decode_on(&mut source).await?;
            Ok(decoded.attach_io(source))
        }
    }
}

/// A value that may be absent and keeps the source when present, as `D`
/// with the source's place vacant.
pub struct KeptOption<D>(PhantomData<fn() -> D>);

impl<S, D> DecodeDetached<S> for KeptOption<D>
where
    S: ReceiverAccess,
    D: MapIo<Io = Vacant>,
    D::With<S>: MapIo<Io = S, With<Vacant> = D>,
    Option<D::With<S>>: DecodeOn<S, Decoded = Option<KeepsIo<D::With<S>>>>,
{
    type Value = Option<D::With<S>>;
    type Decoding = impl Future<
        Output = Result<Option<D::With<S>>, <Option<D::With<S>> as DecodeOn<S>>::Error>,
    >;
    fn decode_detached(mut source: S) -> Self::Decoding {
        async move {
            let decoded = <Option<D::With<S>>>::decode_on(&mut source).await?;
            Ok(decoded.attach_io(source))
        }
    }
}

/// A value encoded on the access it is given, as [`DecodeFrom`] decodes.
impl<S: ReceiverAccess, V: EncodeOn<S>> EncodeInto<S> for V {
    type Output = V::Output;
    type Error = V::Error;
    async fn encode_into(self, mut sink: S) -> Result<V::Output, V::Error> {
        let encoded = self.encode_on(&mut sink).await?;
        Ok(encoded.attach_io(sink))
    }
    fn __framework(_: Framework) {}
}
