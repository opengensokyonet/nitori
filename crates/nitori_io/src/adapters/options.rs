//! Writing and sending with the options mapped into those of the sink, for
//! writing bytes or sending items with options a sink does not take, such as
//! the metadata they were read with.
use crate::{Filled, LentBuffer, SendItem, Value, Write, WriteLent, WriteLentResult};
use core::{
    fmt,
    marker::PhantomData,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};

/// The options of a sink for those a segment is written with or an item is
/// sent with.
///
/// The options are lent, so a mapping chooses among options it keeps, such
/// as one set for bytes that arrived in 0-RTT and one for the rest, or lends
/// a part of the options it is given; one that computes them keeps the
/// result and lends it. It is called on every write of a segment, a write
/// that waits included, and once for each fill of a lending sink that
/// returns [`Filled`], not for one that gives up. It is called on every poll
/// that offers an item, a poll that waits included, and not for a poll
/// without one.
pub trait MapOptions<M> {
    /// The sink's options.
    type Options;
    /// The sink's options for a segment written or an item sent with
    /// `options`.
    fn map_options<'a>(&'a mut self, options: &'a M) -> &'a Self::Options;
}

impl<M, P: MapOptions<M> + ?Sized> MapOptions<M> for &mut P {
    type Options = P::Options;

    fn map_options<'a>(&'a mut self, options: &'a M) -> &'a Self::Options {
        P::map_options(*self, options)
    }
}

/// Every segment and item gets these options, whatever it is written or sent
/// with.
///
/// Used with [`MappedOptions`] on a sink of [`Write<O>`](Write), it makes a
/// sink of [`Write<M>`](Write) for every `M`, `()` included, and likewise for
/// [`SendItem<Item, O>`](SendItem).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixedOptions<O>(pub O);
impl<M, O> MapOptions<M> for FixedOptions<O> {
    type Options = O;
    fn map_options<'a>(&'a mut self, _: &'a M) -> &'a O {
        &self.0
    }
}

/// The inner IO and the options mapping returned by [`MappedOptions::into_parts`].
#[derive(Debug)]
pub struct MappedOptionsParts<IO, P> {
    /// The wrapped IO.
    pub io: IO,
    /// The stored value or borrow of the options mapping.
    pub map: P,
}

pin_project_lite::pin_project! {
    /// A sink that writes with the options selected by its mapping.
    ///
    /// A `P: MapOptions<M, Options = O>` adapts a sink of [`Write<O>`](Write)
    /// to one of [`Write<M>`](Write). Use [`FixedOptions`] to give every segment
    /// the same options. On a lending sink the mapping runs when the fill succeeds.
    ///
    /// A sink of [`SendItem<Item, O>`](SendItem) becomes one of
    /// [`SendItem<Item, M>`](SendItem) in the same way. The options are lent,
    /// not cloned. An item the sink leaves in the slot it was given is back in
    /// the caller's slot with its own options when the poll ends, also when the
    /// mapping or the sink panics; one the sink took before it panicked is lost.
    pub struct MappedOptions<IO, P> {
        #[pin]
        io: IO,
        map: P,
    }
}

impl<IO, P> MappedOptions<IO, P> {
    /// Wrap `io` with the given options mapping.
    pub const fn new(io: IO, map: P) -> Self {
        Self { io, map }
    }
    /// Borrow the inner IO.
    pub const fn get_ref(&self) -> &IO {
        &self.io
    }

    /// Borrow the inner IO mutably.
    pub fn get_mut(&mut self) -> &mut IO {
        &mut self.io
    }

    /// Borrow the pinned inner IO.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut IO> {
        self.project().io
    }

    /// Borrow the options mapping.
    pub const fn map(&self) -> &P {
        &self.map
    }

    /// Return the inner IO and the options mapping.
    pub fn into_parts(self) -> MappedOptionsParts<IO, P> {
        MappedOptionsParts {
            io: self.io,
            map: self.map,
        }
    }
}

impl<IO, P> fmt::Debug for MappedOptions<IO, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedOptions").finish_non_exhaustive()
    }
}

impl<IO, P> MappedOptions<IO, &mut P> {
    fn poll_write_with<I: ?Sized, M, R>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: &mut I,
        options: &M,
        write: impl FnOnce(Pin<&mut IO>, &mut Context<'_>, &mut I, &P::Options) -> R,
    ) -> R
    where
        P: MapOptions<M>,
    {
        let this = self.project();
        let options = this.map.map_options(options);
        write(this.io, cx, input, options)
    }
}

/// The family of a sink of `F` adapted by an options mapping `P`.
pub struct OptionsMapping<F, P>(PhantomData<fn(F) -> F>, PhantomData<P>);

impl<F: ReceiverFamily, P> ReceiverFamily for OptionsMapping<F, P> {
    type ReceiverView<'v>
        = MappedOptions<F::ReceiverView<'v>, &'v mut P>
    where
        Self: 'v;
}

struct MapView<P>(PhantomData<P>);

impl<F: ReceiverFamily, P> ViewProjection<F> for MapView<P> {
    type State = P;
    type Family = OptionsMapping<F, P>;
    fn project<'v>(
        view: F::ReceiverView<'v>,
        state: &'v mut P,
    ) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        F: 'v,
        Self::Family: 'v,
    {
        MappedOptions::new(view, state)
    }
}

impl<R: Receiver, P> Receiver for MappedOptions<R, P> {
    type Family = OptionsMapping<R::Family, P>;
    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        <MapView<P> as ViewProjection<R::Family>>::project(this.io.view(), this.map)
    }
}

impl<A: ReceiverAccess, P> ProvideAccess for MappedOptions<A, P> {
    type AccessFamily = OptionsMapping<Lent<A::Family>, P>;
    type Lentness = <A as ProvideAccess>::Lentness;
    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, MapView<P>>(&mut self.io, &mut self.map)
    }
}

forward!(Write<M> for [F, P, M] OptionsMapping<F, P>, inner F, options <P as MapOptions<M>>::Options, with poll_write_with,
    where [P: MapOptions<M>, F: Write<<P as MapOptions<M>>::Options>]);
// Only writes and sends take options; reads and receives pass through.
crate::declare_capabilities!(for [F, P] OptionsMapping<F, P>, inner F {
    // Writes map their options: below and above.
    Write: own,
    WriteLent: own,
    // A flush takes no options.
    Flush: pass,
    Read: pass,
    ReadChunk: pass,
    Skip: pass,
    AtEnd: pass,
    ExactLen: pass,
    ReceiveItem: pass,
    // An item's options are mapped: below.
    SendItem: own,
});

/// An item offered to the sink with the mapped options. Dropping it puts an
/// item the sink left behind back into the caller's slot, on unwinding too.
struct Offered<'s, 'm, 'o, Item, M, O> {
    slot: &'s mut Option<Value<Item, &'m M>>,
    options: &'m M,
    mapped: Option<Value<Item, &'o O>>,
}

impl<Item, M, O> Drop for Offered<'_, '_, '_, Item, M, O> {
    fn drop(&mut self) {
        if let Some(Value { value, .. }) = self.mapped.take() {
            *self.slot = Some(Value {
                value,
                metadata: self.options,
            });
        }
    }
}

/// Sends each item with the options the mapping lends for its own. An empty
/// slot reaches the sink without calling the mapping.
impl<F, P, Item, M> SendItem<Item, M> for OptionsMapping<F, P>
where
    P: MapOptions<M>,
    F: SendItem<Item, P::Options>,
{
    type Report = F::Report;
    type Error = F::Error;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        value: &mut Option<Value<Item, &M>>,
    ) -> Poll<Result<Option<Self::Report>, Self::Error>>
    where
        Self: 'v,
    {
        let this = host.project();
        let Some(&Value {
            metadata: options, ..
        }) = value.as_ref()
        else {
            return F::poll_send_item(this.io, cx, &mut None);
        };
        // The mapping is the caller's code: the item leaves the slot only
        // once it has returned.
        let metadata = this.map.map_options(options);
        let mut offered = Offered {
            mapped: value
                .take()
                .map(|Value { value, .. }| Value { value, metadata }),
            slot: value,
            options,
        };
        F::poll_send_item(this.io, cx, &mut offered.mapped)
    }
}

impl<F, P, M> WriteLent<M> for OptionsMapping<F, P>
where
    P: MapOptions<M, Options: Clone>,
    F: WriteLent<P::Options>,
{
    type Buffer<'l> = F::Buffer<'l>;
    fn poll_write_lent<'v, T, A, Fill>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        wanted: NonZeroUsize,
        fill: Fill,
    ) -> Poll<WriteLentResult<Self, M, T, A>>
    where
        Self: 'v,
        Fill: for<'l> FnOnce(&mut LentBuffer<Self::Buffer<'l>>) -> Result<Filled<T, M>, A>,
    {
        let this = host.project();
        let map = this.map;
        F::poll_write_lent(this.io, cx, wanted, |lent| {
            let Filled { value, options } = fill(lent)?;
            Ok(Filled {
                value,
                options: map.map_options(&options).clone(),
            })
        })
    }
}
