//! Values decoded or encoded in stages, which keep their IO: on an access,
//! or on a receiver held by value.
use crate::{
    DecodeFrom, DecodeOn, EncodeInto, EncodeOn,
    entry::Framework,
    host::{DecodeHostExt, EncodeHostExt},
};
use core::{
    future::Future,
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{OnReceiver, Receiver, ReceiverFamily, ReceiverSlot};

/// Derive [`MapIo`] for a struct or enum that holds IO.
pub use nitori_call_macros::MapIo;

/// A value that holds an IO object that can be replaced.
pub trait MapIo: Sized {
    /// The IO object held by this value.
    type Io;
    /// The same value keeping a `U` instead.
    type With<U>: MapIo<Io = U>;
    /// Replace the IO object, keeping the rest.
    ///
    /// Implementations must call `f` exactly once with the held IO and keep
    /// its result in the returned value. The [`MapIo`] derive follows this
    /// contract, delegating to `MapIo::map_io` for a nested IO field.
    fn map_io<U>(self, f: impl FnOnce(Self::Io) -> U) -> Self::With<U>;
}

/// The slot left by [`take_io`] or by a call returning a value that holds IO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Vacant(());

/// The parts returned by [`take_io`].
#[derive(Debug)]
pub struct IoParts<V, IO> {
    /// The value with a [`Vacant`] slot in place of its IO.
    pub value: V,
    /// The extracted IO.
    pub io: IO,
}

/// A value that keeps its IO, decoded or encoded with the IO's place
/// vacant: what [`DecodeOn`] or [`EncodeOn`] gives for such a value, which
/// the framework completes with the IO once the value is decoded or encoded.
///
/// ```
/// # #![feature(impl_trait_in_assoc_type)]
/// use nitori_call::ReceiverAccess;
/// use nitori_codec::{prelude::*, DecodeOn, staged::{KeepsIo, MapIo}};
/// use nitori_io::{Read, calls::ReadArrayError};
///
/// /// A tag, and the source the rest is read from.
/// #[derive(MapIo)]
/// #[map_io(I)]
/// struct Tagged<I> {
///     tag: u8,
///     io: I,
/// }
///
/// impl<'x, A: ReceiverAccess<Family: Read<Metadata = ()>>> DecodeOn<&'x mut A> for Tagged<A> {
///     type Error = ReadArrayError<<A::Family as Read>::Error>;
///     type Decoded = KeepsIo<Self>;
///     type DecodingOn = impl Future<Output = Result<KeepsIo<Self>, Self::Error>>;
///     fn decode_on(io: &'x mut A) -> Self::DecodingOn {
///         async move {
///             let [tag] = io.decode::<[u8; 1]>().await?;
///             Ok(KeepsIo::new(|io| Tagged { tag, io }))
///         }
///     }
/// }
/// ```
pub struct KeepsIo<V: MapIo>(V::With<Vacant>);

impl<V: MapIo> KeepsIo<V> {
    /// The value `build` makes around the vacant place of its IO.
    pub fn new(build: impl FnOnce(Vacant) -> V::With<Vacant>) -> Self {
        Self(build(Vacant(())))
    }
}

impl<V: MapIo<With<Vacant>: core::fmt::Debug>> core::fmt::Debug for KeepsIo<V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("KeepsIo").field(&self.0).finish()
    }
}

/// A value with either zero or one IO slot, depending on the variant.
///
/// Implement this for an enum whose variants differ in whether they keep
/// the IO. Values implementing [`MapIo`] already have this capability.
/// Only [`MapIo`] guarantees that [`take_io`] can extract an IO.
pub trait MaybeMapIo: Sized {
    /// The possible IO owner.
    type Io;
    /// The same variants with a different possible owner.
    type With<U>: MaybeMapIo<Io = U>;
    /// Call `f` once on a variant with IO, or leave an IO-free variant intact.
    fn maybe_map_io<U>(self, f: impl FnOnce(Self::Io) -> U) -> Self::With<U>;
}

impl<V: MapIo> MaybeMapIo for V {
    type Io = V::Io;
    type With<U> = V::With<U>;
    fn maybe_map_io<U>(self, f: impl FnOnce(Self::Io) -> U) -> Self::With<U> {
        self.map_io(f)
    }
}

impl<V: MaybeMapIo> MaybeMapIo for Option<V> {
    type Io = V::Io;
    type With<U> = Option<V::With<U>>;
    fn maybe_map_io<U>(self, f: impl FnOnce(Self::Io) -> U) -> Self::With<U> {
        self.map(|v| v.maybe_map_io(f))
    }
}

/// A decoded value or encoded output waiting for IO only in some variants.
pub struct MaybeKeepsIo<V: MaybeMapIo>(V::With<Vacant>);

impl<V: MaybeMapIo> MaybeKeepsIo<V> {
    /// Build the chosen variant, placing `vacant` in its IO field if present.
    pub fn new(build: impl FnOnce(Vacant) -> V::With<Vacant>) -> Self {
        Self(build(Vacant(())))
    }
}

impl<V: MaybeMapIo<With<Vacant>: core::fmt::Debug>> core::fmt::Debug for MaybeKeepsIo<V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("MaybeKeepsIo").field(&self.0).finish()
    }
}

impl<V: MapIo> From<KeepsIo<V>> for MaybeKeepsIo<V> {
    fn from(value: KeepsIo<V>) -> Self {
        Self(value.0)
    }
}

mod attach_sealed {
    pub trait Sealed<S, V> {}
}

/// Complete a decoded value or encoded output with its IO owner.
///
/// Ordinary values discard the owner. [`KeepsIo`] always fills one slot.
/// [`MaybeKeepsIo`] and optional staged values fill a slot only when present.
pub trait AttachIo<S, V>: attach_sealed::Sealed<S, V> {
    /// The framework's decoding strategy, independent of the IO lifetime.
    #[doc(hidden)]
    type __Detached;
    /// Make the value with `io`.
    fn attach_io(self, io: S) -> V;
}

impl<S, V> attach_sealed::Sealed<S, V> for V {}
/// A value that keeps nothing of the IO.
impl<S, V> AttachIo<S, V> for V {
    type __Detached = crate::entry::Unkept<V>;
    fn attach_io(self, _: S) -> V {
        self
    }
}

macro_rules! attach {
    ($wrapper:ident, $mapping:ident, $map:ident) => {
        impl<S, V: $mapping<Io = S>> attach_sealed::Sealed<S, V> for $wrapper<V> {}
        impl<S, V> AttachIo<S, V> for $wrapper<V>
        where
            V: $mapping<Io = S>,
            V::With<Vacant>: $mapping<With<S> = V>,
        {
            type __Detached = crate::entry::Kept<V::With<Vacant>>;
            fn attach_io(self, io: S) -> V {
                self.0.$map(|_| io)
            }
        }

        impl<S, V: $mapping<Io = S>> attach_sealed::Sealed<S, Option<V>> for Option<$wrapper<V>> {}
        impl<S, V> AttachIo<S, Option<V>> for Option<$wrapper<V>>
        where
            V: $mapping<Io = S>,
            V::With<Vacant>: $mapping<With<S> = V>,
        {
            type __Detached = crate::entry::Kept<Option<V::With<Vacant>>>;
            fn attach_io(self, io: S) -> Option<V> {
                self.map(|v| v.attach_io(io))
            }
        }

        impl<V: $mapping> From<Option<$wrapper<V>>> for MaybeKeepsIo<Option<V>> {
            fn from(value: Option<$wrapper<V>>) -> Self {
                Self(value.map(|v| v.0))
            }
        }
    };
}
attach!(KeepsIo, MapIo, map_io);
attach!(MaybeKeepsIo, MaybeMapIo, maybe_map_io);

/// `V` with its source taken out.
struct Detached<V: MaybeMapIo>(V::With<Vacant>);

pin_project_lite::pin_project! {
    /// Map a future's successful output once and pass its error through.
    ///
    /// This stores the input future directly, including one returned through
    /// a generic associated type.
    ///
    /// # Panics
    ///
    /// Polling after the future returns [`Poll::Ready`] may panic.
    pub struct MapOk<Fut, M> { #[pin] fut: Fut, map: Option<M> }
}
impl<Fut, M> MapOk<Fut, M> {
    /// Map the success of `fut` with `map`.
    pub fn new(fut: Fut, map: M) -> Self {
        Self {
            fut,
            map: Some(map),
        }
    }
}
impl<Fut: Future<Output = Result<T, E>>, T, U, E, M: FnOnce(T) -> U> Future for MapOk<Fut, M> {
    type Output = Result<U, E>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<U, E>> {
        let this = self.project();
        let value = ready!(this.fut.poll(cx))?;
        Poll::Ready(Ok((this.map.take().expect("polled after completion"))(
            value,
        )))
    }
}

/// A value that keeps the slot it is decoded on, with the slot taken out.
impl<'x, 'a, F, V, E> DecodeOn<&'x mut ReceiverSlot<'a, F>> for Detached<V>
where
    F: ReceiverFamily,
    V: MaybeMapIo,
    V::With<ReceiverSlot<'a, F>>: DecodeOn<&'x mut ReceiverSlot<'a, F>, Error = E>
        + MaybeMapIo<With<Vacant> = V::With<Vacant>>,
    <V::With<ReceiverSlot<'a, F>> as DecodeOn<&'x mut ReceiverSlot<'a, F>>>::Decoded:
        Into<MaybeKeepsIo<V::With<ReceiverSlot<'a, F>>>>,
{
    type Error = E;
    type DecodingOn = impl Future<Output = Result<Self, E>>;
    fn decode_on(slot: &'x mut ReceiverSlot<'a, F>) -> Self::DecodingOn {
        MapOk::new(
            <V::With<ReceiverSlot<'a, F>> as DecodeOn<_>>::decode_on(slot),
            |decoded: <V::With<ReceiverSlot<'a, F>> as DecodeOn<
                &'x mut ReceiverSlot<'a, F>,
            >>::Decoded| {
                let MaybeKeepsIo(value) = decoded.into();
                Detached::<V>(value)
            },
        )
    }
}

type Slot<'a, R> = ReceiverSlot<'a, <R as Receiver>::Family>;

/// A value that keeps the receiver it is decoded from, decoded by a call on
/// the receiver held by value.
#[diagnostic::do_not_recommend]
impl<R, V, E> DecodeFrom<R, OnReceiver> for V
where
    R: Receiver + Unpin,
    V: MaybeMapIo<Io = R>,
    V::With<Vacant>: MaybeMapIo<With<R> = V>,
    for<'a, 'x> V::With<Slot<'a, R>>:
        DecodeOn<&'x mut Slot<'a, R>, Error = E> + MaybeMapIo<With<Vacant> = V::With<Vacant>>,
    for<'a, 'x> <V::With<Slot<'a, R>> as DecodeOn<&'x mut Slot<'a, R>>>::Decoded:
        Into<MaybeKeepsIo<V::With<Slot<'a, R>>>>,
{
    type Error = E;
    type Decoding = impl Future<Output = Result<V, E>>;
    fn decode_from(mut receiver: R) -> Self::Decoding {
        async move {
            let Detached(value) = receiver.decode_unpin::<Detached<V>>().await?;
            Ok(value.maybe_map_io(|_| receiver))
        }
    }
    fn __framework(_: Framework) {}
}

/// A value written in stages whose output keeps the sink, with the sink
/// taken out of it.
struct Detaching<V, D>(V, PhantomData<fn() -> D>);

impl<'x, 'a, F, V, D, E> EncodeOn<&'x mut ReceiverSlot<'a, F>> for Detaching<V, D>
where
    F: ReceiverFamily,
    V: EncodeOn<&'x mut ReceiverSlot<'a, F>, Error = E>,
    V::Output: MapIo<With<Vacant> = D>,
    V::Encoded: Into<KeepsIo<V::Output>>,
{
    type Output = D;
    type Error = E;
    type EncodingOn = impl Future<Output = Result<D, E>>;
    fn encode_on(self, slot: &'x mut ReceiverSlot<'a, F>) -> Self::EncodingOn {
        MapOk::new(self.0.encode_on(slot), |encoded: V::Encoded| {
            let KeepsIo(output) = encoded.into();
            output
        })
    }
}

/// A value whose output keeps the sink it is encoded into, encoded by a
/// call on the receiver held by value.
#[diagnostic::do_not_recommend]
impl<R, V, D, O, E> EncodeInto<R, OnReceiver> for V
where
    R: Receiver + Unpin,
    for<'a, 'x> V: EncodeOn<&'x mut Slot<'a, R>, Error = E>,
    for<'a, 'x> <V as EncodeOn<&'x mut Slot<'a, R>>>::Output: MapIo<With<Vacant> = D>,
    for<'a, 'x> <V as EncodeOn<&'x mut Slot<'a, R>>>::Encoded:
        Into<KeepsIo<<V as EncodeOn<&'x mut Slot<'a, R>>>::Output>>,
    D: MapIo<With<R> = O>,
{
    type Output = O;
    type Error = E;
    type Encoding = impl Future<Output = Result<O, E>>;
    fn encode_into(self, mut receiver: R) -> Self::Encoding {
        async move {
            let output = receiver
                .encode_unpin(Detaching::<V, D>(self, PhantomData))
                .await?;
            Ok(output.map_io(|_| receiver))
        }
    }
    fn __framework(_: Framework) {}
}

/// Extract the IO and leave a [`Vacant`] slot in the value.
/// Use [`MapIo::map_io`] to fill the slot again.
///
/// # Panics
///
/// Panics if the [`MapIo::map_io`] implementation returns without calling
/// its mapping function.
pub fn take_io<T: MapIo>(value: T) -> IoParts<T::With<Vacant>, T::Io> {
    let mut io = None;
    let value = value.map_io(|extracted| {
        io = Some(extracted);
        Vacant(())
    });
    IoParts {
        value,
        io: io.expect("MapIo::map_io must call its mapping function"),
    }
}
