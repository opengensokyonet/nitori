//! Values that must not stop midway once they moved bytes: [`Whole`], and
//! the resources that refuse other uses while one has.
//!
//! A [`Whole<T>`] decodes or encodes its `T` on a [`TrackedAccess`] over the
//! access it borrowed. Each capability call on that access tells the
//! resource which value it belongs to, and the resource records the value
//! that moved bytes and has not completed: the value is midway. Until it
//! completes, the resource refuses every call that is not the value's own
//! ([`PoisonError::Midway`]): the next value would start inside this one. A
//! value that fails after it moved bytes leaves the resource out of line for
//! good, and it refuses every call from then on
//! ([`PoisonError::Interrupted`]). A call that unwinds also interrupts the
//! resource because it may already have moved bytes. A normal return without
//! progress leaves the resource as it was.
//!
//! # The resource
//!
//! A resource that keeps the record, such as the payload of a frame, does
//! three things:
//!
//! - it holds a [`PoisonState`], which its views reach mutably;
//! - its family implements [`Poison`], giving that state to the visitor;
//! - each of its capabilities calls [`PoisonState::check`] before it does
//!   anything and fails with the refusal. That includes queries such as
//!   `AtEnd` and `ExactLen`: while a value is midway, whether the resource
//!   ended and how much remains do not line up with values either.
//!
//! A family whose views wrap another family's views passes the visit on;
//! this crate does so for [`Lent`] and the adapters of `nitori_io`. A
//! resource that is itself an access over another one, such as a reader of
//! a frame's payload over a connection, gives its own state and does not
//! pass the visit on: the value marks only it.
//!
//! # Who a value is
//!
//! The resource hands out the identities: the outermost `Whole` value takes
//! a new one from the resource's state the first time one of its calls
//! reaches it, and a `Whole` value inside takes the one of the value around
//! it, through that value's [`Tracked`] family. An identity is compared only
//! within the resource that handed it out. While a `Whole` value is midway,
//! its access must keep reaching the same resource, and the resource must
//! keep its state: a state replaced, or another resource, can hand out the
//! value's identity again, and two values then interleave without a refusal.
//! A call that does not go through a `Whole` value belongs to none and is
//! refused while a value is midway.
//!
//! # How a value ends
//!
//! A value that moved bytes and completes waits for a view of the resource
//! and takes its layer off the record; the resource is in line again once
//! the outermost layer completes. A value that fails after it moved bytes
//! waits for a view in the same way and interrupts the resource. A value
//! that is dropped, at any point, including while it waits for that view,
//! does nothing: it stays midway, and the resource refuses everyone else
//! from then on. When a value completes while a `Whole` value inside it was
//! dropped midway, the layers do not match, and the resource is
//! interrupted as well.
//!
//! The record belongs to the one decoding or encoding of the value.
//! Between two `Whole` values the resource is in line, so a structure whose
//! fields are each `Whole` can stop between them; one that must not is
//! itself `Whole`.
use crate::{DecodeFrom, DecodeOn, EncodeInto, EncodeOn};
use core::{
    future::{Future, poll_fn},
    marker::PhantomData,
    pin::{Pin, pin},
    task::{Context, Poll},
};
use nitori_call::{
    AccessPlan, Direct, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily,
    ViewOperation, ViewProjection, project_access,
};
use nitori_io::{
    KnownLen, LentOutcome, Min, Skip,
    adapters::{
        Chunked, Limited, Merging, OptionsMapping, ReadChunkSkip, ReadSkip, Skippable, WriteLimited,
    },
};
use snafu::Snafu;

/// A family whose views reach a resource that keeps a [`PoisonState`]: the
/// record of the [`Whole`] values on it.
///
/// The resource gives its state to the visitor; a family whose views wrap
/// another family's views passes the visitor on to the inner view. This
/// crate passes it on for [`Lent`], [`Tracked`] and the adapters of
/// `nitori_io`.
pub trait Poison: ReceiverFamily {
    /// Give `visit` the state of the resource `view` reaches.
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v;
}

/// Who a [`Whole`] value belongs to: handed out by a resource's state and
/// compared only within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner(u64);

/// A value and a count of its layers.
#[derive(Clone, Copy, Debug)]
struct Layers {
    owner: Owner,
    depth: u32,
}

/// Whether a resource lines up with values.
#[derive(Clone, Copy, Debug, Default)]
enum Standing {
    /// No value is midway.
    #[default]
    InLine,
    /// A value moved bytes and has not completed: its owner, and how many
    /// of its layers moved bytes and have not completed.
    Midway(Layers),
    /// A value failed after it moved bytes: out of line for good.
    Interrupted,
}

/// What a resource keeps for the [`Whole`] values on it: which value is
/// midway, and in how many layers; whether it is interrupted for good;
/// which value the capability call in progress belongs to; and the last
/// identity it handed out.
///
/// The resource calls [`check`](Self::check) before each of its
/// capabilities; this crate makes every change.
///
/// A resource keeps one state across the lifetime of the [`Whole`]
/// operations issued against it. It is safe to replace the state with
/// [`PoisonState::new`] only once every `Whole` operation whose identity came
/// from the old state has completed, failed, or been dropped and will no longer
/// invoke the resource with an old identity—for example, outside a capability
/// call when [`check`](Self::check) succeeds and no value is midway, or when
/// holding exclusive ownership of the resource while skipping remaining payload
/// bytes to start the next frame and all `Whole` futures borrowing the resource
/// have already been dropped.
#[derive(Debug, Default)]
pub struct PoisonState {
    standing: Standing,
    /// The owner of the capability call in progress, and how deep it nests.
    entered: Option<Layers>,
    /// The owner of the [`Tracked`] layers below the visitor now running,
    /// set by each of them around the visitor above it, so that a `Whole`
    /// value inside takes the identity of the one around it.
    scope: Option<Owner>,
    /// The last identity handed out.
    next: u64,
}

impl PoisonState {
    /// A resource in line, which has handed out no identity.
    pub const fn new() -> Self {
        Self {
            standing: Standing::InLine,
            entered: None,
            scope: None,
            next: 0,
        }
    }

    /// Whether the resource can serve the capability call about to run.
    /// The resource calls it before each of its capabilities.
    ///
    /// # Errors
    ///
    /// [`PoisonError::Interrupted`] once a value failed after it moved
    /// bytes or a tracked call unwound; [`PoisonError::Midway`] while a value
    /// is midway and the call is not that value's.
    pub fn check(&self) -> Result<(), PoisonError> {
        match self.standing {
            Standing::InLine => Ok(()),
            Standing::Interrupted => InterruptedSnafu.fail(),
            Standing::Midway(holder) => match self.entered {
                Some(entered) if entered.owner == holder.owner => Ok(()),
                _ => MidwaySnafu.fail(),
            },
        }
    }

    /// A new identity, unique within this resource.
    fn allocate(&mut self) -> Owner {
        // One per outermost `Whole` value: it does not reach `u64::MAX`.
        self.next += 1;
        Owner(self.next)
    }

    /// A capability call of `owner` begins; calls through nested layers
    /// count.
    fn enter(&mut self, owner: Owner) {
        self.entered = Some(match self.entered {
            None => Layers { owner, depth: 1 },
            Some(entered) => {
                // Nested `Tracked` layers take the identity of the outermost
                // one through `scope`, and `track` exits even when the call
                // unwinds, so nested calls have one owner.
                debug_assert_eq!(entered.owner, owner, "nested calls have one owner");
                Layers {
                    owner: entered.owner,
                    depth: entered.depth + 1,
                }
            }
        });
    }

    /// The capability call that entered last ended.
    fn exit(&mut self) {
        // `track` pairs each exit with an enter.
        debug_assert!(self.entered.is_some(), "exit without enter");
        self.entered = match self.entered {
            Some(Layers { owner, depth }) if depth > 1 => Some(Layers {
                owner,
                depth: depth - 1,
            }),
            _ => None,
        };
    }

    /// A layer of `owner` moved its first bytes: its level in the count of
    /// the value's layers.
    fn progressed(&mut self, owner: Owner) -> u32 {
        match self.standing {
            Standing::InLine => {
                self.standing = Standing::Midway(Layers { owner, depth: 1 });
                1
            }
            Standing::Midway(holder) if holder.owner == owner => {
                let depth = holder.depth + 1;
                self.standing = Standing::Midway(Layers { owner, depth });
                depth
            }
            // A resource that calls `check` refuses the calls of other owners
            // while one is midway, so they move no bytes. One that does not
            // call it lets them: the resource is out of line for good, and
            // level 0 matches no layer.
            Standing::Midway(_) => {
                self.standing = Standing::Interrupted;
                0
            }
            Standing::Interrupted => 0,
        }
    }

    /// The layer of `owner` at `level` completed. A layer inside that did
    /// not complete leaves the levels unmatched: out of line for good.
    fn completed(&mut self, owner: Owner, level: u32) {
        self.standing = match self.standing {
            Standing::Midway(holder) if holder.owner == owner && holder.depth == level => {
                match holder.depth {
                    1 => Standing::InLine,
                    depth => Standing::Midway(Layers {
                        owner,
                        depth: depth - 1,
                    }),
                }
            }
            _ => Standing::Interrupted,
        };
    }

    /// A value failed after it moved bytes or a call unwound.
    fn failed(&mut self) {
        self.standing = Standing::Interrupted;
    }
}

/// Why a resource refused a capability call for the [`Whole`] values on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snafu)]
pub enum PoisonError {
    /// A `Whole` value failed after it moved bytes or a tracked call unwound.
    /// The resource can no longer be assumed to line up with values.
    #[snafu(display("a whole value failed midway, the resource is out of line"))]
    Interrupted,
    /// Another `Whole` value stopped midway: it may still go on, or it may
    /// have been dropped.
    #[snafu(display("another whole value is midway"))]
    Midway,
}

/// A visit carried through a view loan.
struct VisitState<V>(V);
impl<F: Poison, V, R> ViewOperation<F> for VisitState<V>
where
    V: FnOnce(&mut PoisonState) -> R,
{
    type Output = R;
    fn run<'v>(self, view: Pin<&mut F::ReceiverView<'v>>) -> R
    where
        F: 'v,
    {
        F::visit_poison_state(view, self.0)
    }
}

/// A view loan reaches the resource of the view it borrows.
impl<F: Poison> Poison for Lent<F> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        view.get_mut().apply(VisitState(visit))
    }
}

/// Families whose views give the wrapped view through `get_pin_mut`.
macro_rules! visit_through {
    ($([$($generics:tt)*] $family:ty;)+) => {$(
        impl<$($generics)*> Poison for $family {
            fn visit_poison_state<'v, R>(
                view: Pin<&mut Self::ReceiverView<'v>>,
                visit: impl FnOnce(&mut PoisonState) -> R,
            ) -> R
            where
                Self: 'v,
            {
                F::visit_poison_state(view.get_pin_mut(), visit)
            }
        }
    )+};
}
visit_through! {
    [F: Poison, L] Limited<F, L>;
    [F: Poison, L] WriteLimited<F, L>;
    [F: Poison, M] Merging<F, M>;
    [F: Poison, P] OptionsMapping<F, P>;
    [F: Poison] Skippable<F, ReadSkip<()>>;
    [F: Poison] Skippable<F, ReadChunkSkip<()>>;
}

/// A chunking adapter reaches the resource of the receiver it wraps.
impl<T: Receiver<Family: Poison>> Poison for Direct<Chunked<T>> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        let inner = view.get_mut().0.as_mut().get_pin_mut();
        T::Family::visit_poison_state(pin!(inner.view()).as_mut(), visit)
    }
}

/// What one `Whole` layer knows of itself.
#[derive(Clone, Copy, Debug, Default)]
enum Record {
    /// No call reached the resource yet.
    #[default]
    Unknown,
    /// Its owner, taken from the layer around it or handed out.
    Known(Owner),
    /// It moved bytes: its owner, and its level in the count of the
    /// owner's layers.
    Progressed { owner: Owner, level: u32 },
}

impl Record {
    /// This layer's owner: the one recorded; else the one of the layer
    /// around it, which its `Tracked` view put in `scope`; else a new one.
    fn identify(&mut self, state: &mut PoisonState) -> Owner {
        match *self {
            Record::Known(owner) | Record::Progressed { owner, .. } => owner,
            Record::Unknown => {
                let owner = match state.scope {
                    Some(owner) => owner,
                    None => state.allocate(),
                };
                *self = Record::Known(owner);
                owner
            }
        }
    }
}

/// The access a [`Whole`] value is decoded or encoded on: the access it
/// borrowed, whose capability calls carry the value's identity to the
/// resource.
///
/// Dropping it does nothing: a value dropped midway stays midway.
pub struct TrackedAccess<'a, A: ReceiverAccess> {
    io: &'a mut A,
    record: Record,
}

impl<'a, A: ReceiverAccess> TrackedAccess<'a, A> {
    fn new(io: &'a mut A) -> Self {
        Self {
            io,
            record: Record::Unknown,
        }
    }
}

impl<A: ReceiverAccess> ProvideAccess for TrackedAccess<'_, A> {
    type AccessFamily = Tracked<Lent<A::Family>>;
    type Lentness = A::Lentness;

    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, TrackedProjection>(&mut *self.io, &mut self.record)
    }
}

/// The family of a [`TrackedAccess`]: the capabilities of `F`, each called
/// as the value's own and recording whether it moved bytes.
///
/// This crate implements the byte capabilities of `nitori_io` for it: a read, a
/// read of a chunk or a write that gives something moved bytes, as does a
/// skip that gives a nonzero count and a loan whose bytes the sink kept;
/// `AtEnd` and `ExactLen` move none. [`Skip`] needs `F`'s count to compare
/// with `usize`, as the integer counts do, so that the `Some(0)` a zero
/// maximum gets is not taken for moved bytes. It does not receive or send
/// items: a value is decoded from and encoded to bytes, and an item moves none
/// of them. A crate that defines another
/// capability implements it for `Tracked<F>` with [`TrackedView::track`].
pub struct Tracked<F>(PhantomData<fn(F) -> F>);

impl<F: ReceiverFamily> ReceiverFamily for Tracked<F> {
    type ReceiverView<'v>
        = TrackedView<'v, F>
    where
        Self: 'v;
}

pin_project_lite::pin_project! {
    /// The view of [`Tracked<F>`]: the view of `F`, and the record of the
    /// value.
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

/// An unfinished call may already have moved bytes. Interrupt the resource
/// on unwind without blocking the call's own `PoisonState::check` on entry.
struct Entered<'a, 'v, F: Poison + 'v> {
    inner: Pin<&'a mut F::ReceiverView<'v>>,
    exited: bool,
}

impl<'v, F: Poison + 'v> Drop for Entered<'_, 'v, F> {
    fn drop(&mut self) {
        if !self.exited {
            F::visit_poison_state(self.inner.as_mut(), |state| {
                state.failed();
                state.exit();
            });
        }
    }
}

/// Restores the scope a [`Tracked`] layer replaced when dropped, as when
/// the visitor unwinds.
struct Scoped<'s> {
    state: &'s mut PoisonState,
    below: Option<Owner>,
}

impl Drop for Scoped<'_> {
    fn drop(&mut self) {
        self.state.scope = self.below;
    }
}

impl<'v, F: Poison> TrackedView<'v, F> {
    /// Make `call` on the view of `F` as a call of the value, and record
    /// that the value moved bytes when `moved` says the call's result did.
    /// If either closure unwinds, the resource is interrupted.
    ///
    /// A crate that defines a capability implements it for [`Tracked<F>`]
    /// through this, with the result that means bytes moved.
    pub fn track<P>(
        self: Pin<&mut Self>,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>) -> P,
        moved: impl FnOnce(&P) -> bool,
    ) -> P {
        let this = self.project();
        let record = &mut **this.record;
        let mut inner = this.inner;
        F::visit_poison_state(inner.as_mut(), |state| {
            let owner = record.identify(state);
            state.enter(owner);
        });
        let mut entered = Entered::<F> {
            inner,
            exited: false,
        };
        let output = call(entered.inner.as_mut());
        let moved = moved(&output);
        F::visit_poison_state(entered.inner.as_mut(), |state| {
            if moved && let Record::Known(owner) = *record {
                *record = Record::Progressed {
                    owner,
                    level: state.progressed(owner),
                };
            }
            state.exit();
        });
        entered.exited = true;
        output
    }

    /// Make a call on the view of `F`, recording that it moved bytes when
    /// it gave something.
    fn track_with<A, T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        argument: A,
        call: impl FnOnce(
            Pin<&mut F::ReceiverView<'v>>,
            &mut Context<'_>,
            A,
        ) -> Poll<Result<Option<T>, E>>,
    ) -> Poll<Result<Option<T>, E>> {
        self.track(
            |inner| call(inner, cx, argument),
            |poll| matches!(poll, Poll::Ready(Ok(Some(_)))),
        )
    }

    /// [`track_with`](Self::track_with) for a skip, where `Some(0)` (the
    /// answer to a zero maximum) moved nothing.
    fn track_skip_with<M, E>(
        self: Pin<&mut Self>,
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
        self.track(
            |inner| call(inner, cx, maximum),
            |poll| matches!(poll, Poll::Ready(Ok(Some(count))) if count.clone().min(1) != 0),
        )
    }

    /// [`track_with`](Self::track_with) for a call with two arguments.
    fn track_write_with<I, O, T, E>(
        self: Pin<&mut Self>,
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
        self.track(
            |inner| call(inner, cx, input, options),
            |poll| matches!(poll, Poll::Ready(Ok(Some(_)))),
        )
    }

    /// Make a loan on the view of `F`, recording that it moved bytes when
    /// the sink kept some.
    fn track_lent_with<W, R, T, A, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wanted: W,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>, W) -> LentPoll<R, T, A, E>,
    ) -> LentPoll<R, T, A, E> {
        self.track(
            |inner| call(inner, cx, wanted),
            |poll| matches!(poll, Poll::Ready(Ok(Some(LentOutcome::Kept(_))))),
        )
    }

    /// Make a query on the view of `F`, which moves no bytes.
    fn track_query_with<T>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        call: impl FnOnce(Pin<&mut F::ReceiverView<'v>>, &mut Context<'_>) -> T,
    ) -> T {
        self.track(|inner| call(inner, cx), |_| false)
    }
}

/// What a loan of [`WriteLent`](nitori_io::WriteLent) came to.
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

nitori_io::declare_capabilities!(for [F: Poison] Tracked<F>, inner F {
    Read: with(track_with),
    ReadChunk: with(track_with),
    Skip: with(track_skip_with) where [F: Skip<Count: Clone + Min<usize, Output = usize>>],
    AtEnd: with(track_query_with),
    ExactLen: with(track_query_with),
    Write: with(track_write_with),
    WriteLent: with(track_lent_with),
    Flush: with(track_query_with),
    ReceiveItem: none,
    SendItem: none,
});

/// A tracked view passes the visit on; around the visitor, `scope` holds
/// this layer's owner, so that a `Whole` value inside takes it. The scope
/// is restored even when the visitor unwinds.
impl<F: Poison> Poison for Tracked<F> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        let this = view.project();
        let record = &mut **this.record;
        F::visit_poison_state(this.inner, |state| {
            let owner = record.identify(state);
            let below = state.scope.replace(owner);
            let scoped = Scoped { state, below };
            visit(&mut *scoped.state)
        })
    }
}

/// End a value that moved bytes: wait for a view of the resource, then
/// take the value's layer off its record if it finished, or interrupt the
/// resource if it failed. Dropped while it waits, it does nothing.
async fn settle<S: ReceiverAccess<Family: Poison>>(io: &mut S, record: Record, finished: bool) {
    let Record::Progressed { owner, level } = record else {
        return;
    };
    poll_fn(|cx| {
        io.poll_access(cx, |access, _| {
            S::Family::visit_poison_state(access.into_pin(), |state| match finished {
                true => state.completed(owner, level),
                false => state.failed(),
            });
            Poll::Ready(())
        })
    })
    .await;
}

/// A value that must not stop midway once it moved bytes.
///
/// It decodes or encodes `T` on a [`TrackedAccess`] over its access, whose
/// resource refuses other calls while the value is midway (see the
/// [module](self)). When it ends after a capability moved bytes, it waits
/// for a view of the resource: if it finished, it takes its layer off the
/// resource's record, and if it failed, it interrupts the resource. A value
/// that fails before moving a byte, such as at the end of the source,
/// leaves the resource as it was; one that is dropped stays midway.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Whole<T>(pub T);

impl<'x, S, T, E> DecodeOn<&'x mut S> for Whole<T>
where
    S: ReceiverAccess<Family: Poison>,
    for<'t, 'a> T: DecodeFrom<&'t mut TrackedAccess<'a, S>, Error = E>,
{
    type Error = E;

    type DecodingOn = impl Future<Output = Result<Self, E>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let mut tracked = TrackedAccess::new(io);
            let value = T::decode_from(&mut tracked).await;
            settle(tracked.io, tracked.record, value.is_ok()).await;
            value.map(Whole)
        }
    }
}

impl<'x, S, T, O, E> EncodeOn<&'x mut S> for Whole<T>
where
    S: ReceiverAccess<Family: Poison>,
    for<'t, 'a> T: EncodeInto<&'t mut TrackedAccess<'a, S>, Output = O, Error = E>,
{
    type Output = O;
    type Error = E;

    type EncodingOn = impl Future<Output = Result<O, E>>;
    fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
        async move {
            let mut tracked = TrackedAccess::new(io);
            let output = self.0.encode_into(&mut tracked).await;
            settle(tracked.io, tracked.record, output.is_ok()).await;
            output
        }
    }
}

/// As long as the value.
impl<T: KnownLen> KnownLen for Whole<T> {
    type Length = T::Length;
    fn known_len(&self) -> T::Length {
        self.0.known_len()
    }
}
