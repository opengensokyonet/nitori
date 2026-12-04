//! Values that must not stop midway once they moved bytes: [`Whole`], and
//! the poisoning of the resource when one does.
//!
//! A [`Whole<T>`] decodes or encodes its `T` on a [`TrackedAccess`] over the
//! access it borrowed. The capabilities of that access tell it whether they
//! moved bytes ([`TrackedView::progressed`]). When the value fails or is
//! dropped after bytes moved, the resource no longer lines up with values:
//! the value poisons it through the access ([`PoisonAccess`]), which passes
//! the verdict to the resource ([`Poison`]), so that later uses fail. A value
//! that moved nothing leaves the resource as it was.
//!
//! The record belongs to the one decoding or encoding of the value. Between
//! two `Whole` values the resource is in line, so a structure whose fields
//! are each `Whole` can stop between them; one that must not is itself
//! `Whole`.
use crate::{DecodeFrom, DecodeOn, EncodeInto, EncodeOn, EncodedLen, KnownLen};
use core::{
    future::Future,
    marker::PhantomData,
    pin::{Pin, pin},
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Direct, Lent, LentSlot, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily,
    ReceiverSlot, ViewOperation, ViewProjection, project_access,
};
use nitori_io::{
    AtEnd, ExactLen, LentOutcome, Min, Read, ReadChunk, Skip, Write, WriteLent,
    adapters::{
        Chunked, Limited, MappedOptions, MergedMetadata, Merging, OptionsMapping, ReadChunkSkip,
        ReadLimit, ReadSkip, Skippable, WriteLimit, WriteLimited,
    },
};

/// A family whose views reach a resource that can be poisoned: told that a
/// value on it stopped midway after it moved bytes, so that its bytes no
/// longer line up with values and later uses should fail.
///
/// A resource that keeps such a state implements it, usually as a flag its
/// capabilities check. A family whose views wrap another family's views
/// passes it on; this crate does so for the adapters of `nitori_io`.
pub trait Poison: ReceiverFamily {
    /// Poison the resource `view` reaches.
    fn poison<'v>(view: Pin<&mut Self::ReceiverView<'v>>)
    where
        Self: 'v;
}

/// An access that can poison the resource behind it: what [`Whole`] values
/// are decoded and encoded on.
///
/// A call's slot passes the verdict to its view at once, or, without one,
/// as when the value is dropped between polls, puts it off until the call is
/// next lent a view ([`ReceiverSlot::run_or_defer`]); the executors of
/// `nitori_call` deliver it when they are dropped. An access that holds a
/// state of its own, such as a reader of a frame's payload, may take the
/// verdict into that state instead; one that only wraps another access
/// passes it on.
///
/// It is not a subtrait of [`ReceiverAccess`], so that it can bound the
/// access of a `#[call]` operation beside the access trait: a bound that
/// implied `ReceiverAccess` would hide the family the framework gives a
/// call's slot.
pub trait PoisonAccess {
    /// Poison the resource behind this access.
    fn poison(&mut self);
}

impl<A: PoisonAccess + ?Sized> PoisonAccess for &mut A {
    fn poison(&mut self) {
        (**self).poison();
    }
}

/// Poisons the resource of the view it runs on.
#[derive(Default)]
struct PoisonView;
impl<F: Poison> ViewOperation<F> for PoisonView {
    type Output = ();
    fn run<'v>(self, view: Pin<&mut F::ReceiverView<'v>>)
    where
        F: 'v,
    {
        F::poison(view);
    }
}

impl<F: Poison> PoisonAccess for ReceiverSlot<'_, F> {
    fn poison(&mut self) {
        self.run_or_defer::<PoisonView>();
    }
}
impl<F: Poison> PoisonAccess for LentSlot<'_, F> {
    fn poison(&mut self) {
        self.run_or_defer::<PoisonView>();
    }
}

/// A view loan reaches the resource of the view it borrows.
impl<F: Poison> Poison for Lent<F> {
    fn poison<'v>(view: Pin<&mut Self::ReceiverView<'v>>)
    where
        Self: 'v,
    {
        view.get_mut().apply(PoisonView);
    }
}

/// Families whose views give the wrapped view through `get_pin_mut`.
macro_rules! poison_through {
    ($([$($generics:tt)*] $family:ty;)+) => {$(
        impl<$($generics)*> Poison for $family {
            fn poison<'v>(view: Pin<&mut Self::ReceiverView<'v>>)
            where
                Self: 'v,
            {
                F::poison(view.get_pin_mut());
            }
        }
    )+};
}
poison_through! {
    [F: Poison, L] Limited<F, L>;
    [F: Poison] WriteLimited<F>;
    [F: Poison, M] Merging<F, M>;
    [F: Poison, P] OptionsMapping<F, P>;
    [F: Poison] Skippable<F, ReadSkip<()>>;
    [F: Poison] Skippable<F, ReadChunkSkip<()>>;
}

/// A chunking adapter reaches the resource of the receiver it wraps.
impl<T: Receiver<Family: Poison>> Poison for Direct<Chunked<T>> {
    fn poison<'v>(view: Pin<&mut Self::ReceiverView<'v>>)
    where
        Self: 'v,
    {
        let inner = view.get_mut().0.as_mut().get_pin_mut();
        T::Family::poison(pin!(inner.view()).as_mut());
    }
}

/// Accesses that wrap another access, reached through `get_mut`.
macro_rules! poison_access_through {
    ($([$($generics:tt)*] $access:ty;)+) => {$(
        impl<$($generics)*> PoisonAccess for $access {
            fn poison(&mut self) {
                self.get_mut().poison();
            }
        }
    )+};
}
poison_access_through! {
    [A: PoisonAccess, L, B: core::borrow::BorrowMut<L>] ReadLimit<A, L, B>;
    [A: PoisonAccess, B: core::borrow::BorrowMut<usize>] WriteLimit<A, B>;
    [A: PoisonAccess, M, B: core::borrow::BorrowMut<M>] MergedMetadata<A, M, B>;
    [A: PoisonAccess, P] MappedOptions<A, P>;
    [A: PoisonAccess] ReadSkip<A>;
    [A: PoisonAccess] ReadChunkSkip<A>;
}

/// What the decoding or encoding of one [`Whole`] value knows.
#[derive(Debug, Default)]
struct Record {
    /// A capability moved bytes.
    progressed: bool,
    /// A `Whole` value inside this one was poisoned.
    poisoned: bool,
}

/// The access a [`Whole`] value is decoded or encoded on: the access it
/// borrowed, whose capabilities record whether they moved bytes.
///
/// Dropped before its value ended, as when the value's future is dropped,
/// it poisons the borrowed access if bytes moved. A `Whole` value inside
/// poisons this one, which makes the enclosing value poison its own access
/// when it ends.
pub struct TrackedAccess<'a, A: ReceiverAccess + PoisonAccess> {
    io: &'a mut A,
    record: Record,
    ended: bool,
}

impl<'a, A: ReceiverAccess + PoisonAccess> TrackedAccess<'a, A> {
    fn new(io: &'a mut A) -> Self {
        Self {
            io,
            record: Record::default(),
            ended: false,
        }
    }

    /// End the value: poison the borrowed access if a value inside was
    /// poisoned, or if this one did not finish after bytes moved.
    fn end(mut self, finished: bool) {
        self.ended = true;
        if self.record.poisoned || (!finished && self.record.progressed) {
            self.io.poison();
        }
    }
}

impl<A: ReceiverAccess + PoisonAccess> Drop for TrackedAccess<'_, A> {
    fn drop(&mut self) {
        if !self.ended && (self.record.progressed || self.record.poisoned) {
            self.io.poison();
        }
    }
}

impl<A: ReceiverAccess + PoisonAccess> ProvideAccess for TrackedAccess<'_, A> {
    type AccessFamily = Tracked<Lent<A::Family>>;
    type Lentness = A::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, TrackedProjection>(&mut *self.io, &mut self.record)
    }
}

/// A `Whole` value inside poisons the enclosing one.
impl<A: ReceiverAccess + PoisonAccess> PoisonAccess for TrackedAccess<'_, A> {
    fn poison(&mut self) {
        self.record.poisoned = true;
    }
}

/// The family of a [`TrackedAccess`]: the capabilities of `F`, each
/// recording whether a call moved bytes.
///
/// This crate implements the capabilities of `nitori_io` for it; [`Skip`]
/// when `F`'s count compares with `usize`, as the integer counts do, so that
/// the `Some(0)` a zero maximum gets is not taken for moved bytes. A crate
/// that defines another capability implements it for `Tracked<F>` as well:
/// it calls the capability of `F` on [`TrackedView::get_pin_mut`] and, when
/// the call moved bytes, calls [`TrackedView::progressed`].
pub struct Tracked<F>(PhantomData<fn(F) -> F>);

impl<F: ReceiverFamily> ReceiverFamily for Tracked<F> {
    type ReceiverView<'v>
        = TrackedView<'v, F>
    where
        Self: 'v;
}

pin_project_lite::pin_project! {
    /// The view of [`Tracked<F>`]: the view of `F`, and where the value
    /// records that bytes moved.
    pub struct TrackedView<'v, F>
    where
        F: ReceiverFamily,
        F: 'v,
    {
        #[pin]
        inner: F::ReceiverView<'v>,
        record: &'v mut Record,
    }
}

impl<'v, F: ReceiverFamily> TrackedView<'v, F> {
    /// The view of `F`.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut F::ReceiverView<'v>> {
        self.project().inner
    }

    /// Record that a call moved bytes: from now on the value cannot stop
    /// without poisoning the resource.
    pub fn progressed(self: Pin<&mut Self>) {
        self.project().record.progressed = true;
    }

    /// Make a call on the view of `F`, recording that it moved bytes when
    /// it gave something.
    fn track_with<A, T, E>(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        argument: A,
        call: impl FnOnce(
            Pin<&mut F::ReceiverView<'v>>,
            &mut Context<'_>,
            A,
        ) -> Poll<Result<Option<T>, E>>,
    ) -> Poll<Result<Option<T>, E>> {
        let poll = call(self.as_mut().get_pin_mut(), cx, argument);
        if let Poll::Ready(Ok(Some(_))) = &poll {
            self.progressed();
        }
        poll
    }

    /// [`track_with`](Self::track_with) for a skip, where `Some(0)` (the
    /// answer to a zero maximum) moved nothing.
    fn track_skip_with<M, E>(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        maximum: M,
        call: impl FnOnce(
            Pin<&mut F::ReceiverView<'v>>,
            &mut Context<'_>,
            M,
        ) -> Poll<Result<Option<F::Count>, E>>,
    ) -> Poll<Result<Option<F::Count>, E>>
    where
        F: Skip<Count: Clone + Min<usize, Output = usize>>,
    {
        let poll = call(self.as_mut().get_pin_mut(), cx, maximum);
        if let Poll::Ready(Ok(Some(count))) = &poll
            && count.clone().min(1) != 0
        {
            self.progressed();
        }
        poll
    }

    /// [`track_with`](Self::track_with) for a call with two arguments.
    fn track_write_with<I, O, T, E>(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        input: I,
        options: O,
        call: impl FnOnce(
            Pin<&mut F::ReceiverView<'v>>,
            &mut Context<'_>,
            I,
            O,
        ) -> Poll<Result<Option<T>, E>>,
    ) -> Poll<Result<Option<T>, E>> {
        let poll = call(self.as_mut().get_pin_mut(), cx, input, options);
        if let Poll::Ready(Ok(Some(_))) = &poll {
            self.progressed();
        }
        poll
    }

    /// Make a loan on the view of `F`, recording that it moved bytes when
    /// the sink kept some.
    fn track_lent_with<W, R, T, A, E>(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wanted: W,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>, W) -> LentPoll<R, T, A, E>,
    ) -> LentPoll<R, T, A, E> {
        let poll = call(self.as_mut().get_pin_mut(), cx, wanted);
        if let Poll::Ready(Ok(Some(LentOutcome::Kept(_)))) = &poll {
            self.progressed();
        }
        poll
    }
}

/// What a loan of [`WriteLent`] came to.
type LentPoll<R, T, A, E> = Poll<Result<Option<LentOutcome<R, T, A>>, E>>;

/// Builds the view of [`Tracked<F>`] from the view of `F`.
struct TrackedProjection;
impl<F: ReceiverFamily> ViewProjection<F> for TrackedProjection {
    type State = Record;
    type Family = Tracked<F>;
    fn project<'v>(view: F::ReceiverView<'v>, record: &'v mut Record) -> TrackedView<'v, F>
    where
        F: 'v,
        Self::Family: 'v,
    {
        TrackedView {
            inner: view,
            record,
        }
    }
}

nitori_io::forward!(Read for [F: Read] Tracked<F>, inner F, Metadata = <F as Read>::Metadata, with track_with);
nitori_io::forward!(ReadChunk for [F: ReadChunk] Tracked<F>, inner F, with track_with);
nitori_io::forward!(Skip for [F: Skip<Count: Clone + Min<usize, Output = usize>>] Tracked<F>, inner F, with track_skip_with);
nitori_io::forward!(AtEnd for [F: AtEnd] Tracked<F>, inner F, pass);
nitori_io::forward!(ExactLen for [F: ExactLen] Tracked<F>, inner F, pass);
nitori_io::forward!(Write<O> for [F: Write<O>, O] Tracked<F>, inner F, options O, with track_write_with);
nitori_io::forward!(WriteLent<O> for [F: WriteLent<O>, O] Tracked<F>, inner F, with track_lent_with);

/// A view of a tracked access poisons the value being decoded or encoded,
/// as the access does.
impl<F: ReceiverFamily> Poison for Tracked<F> {
    fn poison<'v>(view: Pin<&mut Self::ReceiverView<'v>>)
    where
        Self: 'v,
    {
        view.project().record.poisoned = true;
    }
}

/// A value that must not stop midway once it moved bytes.
///
/// It decodes or encodes `T` on a [`TrackedAccess`] over its access. If the
/// value fails, or its future is dropped, after a capability moved bytes,
/// or if a `Whole` value inside was poisoned, the access is poisoned
/// ([`PoisonAccess`]). A value that fails before moving a byte, such as at
/// the end of the source, leaves the access as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Whole<T>(pub T);

impl<S, T, E> DecodeOn<S> for Whole<T>
where
    S: ReceiverAccess + PoisonAccess,
    for<'t, 'a> T: DecodeFrom<&'t mut TrackedAccess<'a, S>, Error = E>,
{
    type Error = E;

    async fn decode_on(io: &mut S) -> Result<Self, E> {
        let mut tracked = TrackedAccess::new(io);
        let value = T::decode_from(&mut tracked).await;
        tracked.end(value.is_ok());
        value.map(Whole)
    }
}

impl<S, T, O, E> EncodeOn<S> for Whole<T>
where
    S: ReceiverAccess + PoisonAccess,
    for<'t, 'a> T: EncodeInto<&'t mut TrackedAccess<'a, S>, Output = O, Error = E>,
{
    type Output = O;
    type Error = E;

    async fn encode_on(self, io: &mut S) -> Result<O, E> {
        let mut tracked = TrackedAccess::new(io);
        let output = self.0.encode_into(&mut tracked).await;
        tracked.end(output.is_ok());
        output
    }
}

/// As long as the value.
impl<T: EncodedLen> EncodedLen for Whole<T> {
    type Length = T::Length;
    type LengthError = T::LengthError;
    fn encoded_len(&mut self) -> impl Future<Output = Result<T::Length, T::LengthError>> {
        self.0.encoded_len()
    }
}
impl<T: KnownLen> KnownLen for Whole<T> {
    fn known_len(&self) -> T::Length {
        self.0.known_len()
    }
}
