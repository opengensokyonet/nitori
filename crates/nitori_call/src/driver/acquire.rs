//! Acquiring and composing one or several views for a poll.
use super::{LendsVisitor, ViewAcquisition, ViewOf};
use crate::{Lend, Lent, Receiver, ReceiverFamily, Receivers, ViewLoan};
use core::{marker::PhantomData, pin::Pin, task::Context};

mod lend {
    //! How `Drive` lends what its acquisitions delivered. Unnameable outside
    //! this crate: lending each view as it is, or composing it first.
    use crate::{Lend, Lent, ReceiverFamily, ViewLoan, compose::Compose};
    use core::pin::{Pin, pin};

    /// Continues with the lend of one slot.
    pub trait SlotVisitor<F: ReceiverFamily> {
        type Output;
        fn visit<'x>(self, lend: Option<Lend<ViewLoan<'x, F>>>) -> Self::Output
        where
            F: 'x;
    }

    /// Lends a delivered view to one slot, as it is or as a view derived
    /// from it for the duration of the lend.
    pub trait Lender<F: ReceiverFamily> {
        type Family: ReceiverFamily;
        fn lend<'p, V: SlotVisitor<Self::Family>>(
            self: Pin<&mut Self>,
            view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
            visitor: V,
        ) -> V::Output
        where
            F: 'p;
    }

    /// Lend the acquired view itself.
    #[derive(Debug, Default)]
    pub struct AsAcquired;
    impl<F: ReceiverFamily> Lender<F> for AsAcquired {
        type Family = F;
        #[inline(always)]
        fn lend<'p, V: SlotVisitor<F>>(
            self: Pin<&mut Self>,
            view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
            visitor: V,
        ) -> V::Output
        where
            F: 'p,
        {
            visitor.visit(view.map(|view| view.map(ViewLoan::new)))
        }
    }

    /// How one slot of a tuple driven by `drive_composed` lends its view:
    /// composed by a [`Compose`] state.
    pub trait SlotState<F: ReceiverFamily> {
        type Family: ReceiverFamily;
        fn lend_slot<'p, V: SlotVisitor<Self::Family>>(
            self: Pin<&mut Self>,
            view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
            visitor: V,
        ) -> V::Output
        where
            F: 'p;
    }
    impl<F: ReceiverFamily, C: Compose<Lent<F>>> SlotState<F> for C {
        type Family = C::Family;
        #[inline]
        fn lend_slot<'p, V: SlotVisitor<C::Family>>(
            self: Pin<&mut Self>,
            view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
            visitor: V,
        ) -> V::Output
        where
            F: 'p,
        {
            compose(self, view, visitor)
        }
    }
    /// Lend the view composed by `state` from the delivered one.
    #[inline]
    pub fn compose<'p, F, C, V>(
        state: Pin<&mut C>,
        view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
        visitor: V,
    ) -> V::Output
    where
        F: ReceiverFamily + 'p,
        C: Compose<Lent<F>>,
        V: SlotVisitor<C::Family>,
    {
        let Some(view) = view else {
            return visitor.visit(None);
        };
        let releasable = view.is_releasable();
        // The composed view borrows the delivered one for this lend only.
        let mut composed = pin!(state.compose(ViewLoan::new(view.into_inner())));
        let composed = ViewLoan::new(composed.as_mut());
        visitor.visit(Some(match releasable {
            true => Lend::Releasable(composed),
            false => Lend::Fixed(composed),
        }))
    }
}
pub(super) use lend::AsAcquired;
use lend::{Lender, SlotState, SlotVisitor};

/// Lends a projection of the acquired view, using one state per acquisition.
/// See [`crate::drive_composed`].
#[derive(Debug)]
// Public in a private module because lock executors use it in their execution type.
pub struct Composing<S> {
    pub(super) state: S,
}
impl<F: ReceiverFamily, S: crate::compose::Compose<Lent<F>>> Lender<F> for Composing<S> {
    type Family = S::Family;
    #[inline(always)]
    fn lend<'p, V: SlotVisitor<S::Family>>(
        self: Pin<&mut Self>,
        view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
        visitor: V,
    ) -> V::Output
    where
        F: 'p,
    {
        // SAFETY: the state is structurally pinned and never moved out.
        let state = unsafe { self.map_unchecked_mut(|this| &mut this.state) };
        lend::compose(state, view, visitor)
    }
}

/// Builds a view of a receiver on each lend, for a slot of a tuple driven
/// by [`crate::drive`] whose other slots acquire their views: it is lent fixed
/// whenever the call is polled, without waiting to be asked.
#[derive(Debug)]
pub struct Constructed<'h, R: ?Sized> {
    host: Pin<&'h mut R>,
}
impl<'h, R: Receiver + ?Sized> Constructed<'h, R> {
    /// Use the pinned receiver to construct a fixed view on each lend.
    pub fn new(host: Pin<&'h mut R>) -> Self {
        Self { host }
    }
}

mod source {
    //! Where the views of one slot of a `Drive` come from. Unnameable
    //! outside this crate.
    use super::{Constructed, ViewAcquisition, ViewOf};
    use crate::{Lend, Receiver, ReceiverFamily};
    use core::{
        pin::{Pin, pin},
        task::{Context, Poll},
    };

    /// The views of one slot: acquired on request and held for the rest of
    /// the poll, or constructed on each lend.
    pub trait Source<'view> {
        type Family: ReceiverFamily;
        /// What the slot holds during a poll.
        type Held;
        fn released() -> Self::Held;
        fn holds(held: &Self::Held) -> bool;
        /// Acquire a view for a request; whether one is now held.
        fn fill(self: Pin<&mut Self>, held: Pin<&mut Self::Held>, cx: &mut Context<'_>) -> bool;
        /// Answer an offer at a release point.
        fn answer(self: Pin<&mut Self>, held: Pin<&mut Self::Held>);
        /// End a poll in which the slot was not asked for a view.
        fn idle(self: Pin<&mut Self>, held: &Self::Held, cx: &mut Context<'_>);
        /// Give the delivered view, if any, to `visitor`.
        fn deliver<V: Deliver<Self::Family>>(
            self: Pin<&mut Self>,
            held: Pin<&mut Self::Held>,
            visitor: V,
        ) -> V::Output;
    }

    /// Receives the view delivered to one slot.
    pub trait Deliver<F: ReceiverFamily> {
        type Output;
        fn visit<'p>(self, view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>) -> Self::Output
        where
            F: 'p;
    }

    impl<'view, S: ViewAcquisition<'view>> Source<'view> for S {
        type Family = S::Family;
        type Held = Option<Lend<ViewOf<'view, S::Family>>>;
        #[inline(always)]
        fn released() -> Self::Held {
            None
        }
        #[inline(always)]
        fn holds(held: &Self::Held) -> bool {
            held.is_some()
        }
        #[inline(always)]
        fn fill(
            self: Pin<&mut Self>,
            mut held: Pin<&mut Self::Held>,
            cx: &mut Context<'_>,
        ) -> bool {
            match ViewAcquisition::poll_acquire(self, cx) {
                Poll::Ready(view) => {
                    held.set(Some(view));
                    true
                }
                Poll::Pending => false,
            }
        }
        #[inline(always)]
        fn answer(self: Pin<&mut Self>, mut held: Pin<&mut Self::Held>) {
            let Some(Lend::Releasable(view)) = held.as_mut().as_pin_mut().map(Lend::as_pin_mut)
            else {
                unreachable!("a call offered back a view that is not releasable")
            };
            if self.should_release(view) {
                held.set(None);
            }
        }
        #[inline(always)]
        fn idle(self: Pin<&mut Self>, held: &Self::Held, cx: &mut Context<'_>) {
            if held.is_none() {
                self.advance_unrequested(cx);
            }
        }
        #[inline(always)]
        fn deliver<V: Deliver<S::Family>>(
            self: Pin<&mut Self>,
            held: Pin<&mut Self::Held>,
            visitor: V,
        ) -> V::Output {
            visitor.visit(held.as_pin_mut().map(Lend::as_pin_mut))
        }
    }

    impl<'view, R: Receiver + ?Sized> Source<'view> for Constructed<'_, R> {
        type Family = R::Family;
        type Held = ();
        fn released() {}
        fn holds(_: &()) -> bool {
            true
        }
        fn fill(self: Pin<&mut Self>, _: Pin<&mut ()>, _: &mut Context<'_>) -> bool {
            true
        }
        fn answer(self: Pin<&mut Self>, _: Pin<&mut ()>) {
            unreachable!("a call offered back a fixed view")
        }
        fn idle(self: Pin<&mut Self>, _: &(), _: &mut Context<'_>) {}
        #[inline(always)]
        fn deliver<V: Deliver<R::Family>>(
            self: Pin<&mut Self>,
            _: Pin<&mut ()>,
            visitor: V,
        ) -> V::Output {
            let view = pin!(self.get_mut().host.as_mut().view());
            visitor.visit(Some(Lend::Fixed(view)))
        }
    }
}
use source::{Deliver, Source};

/// Lends a delivered view through a lender to a slot visitor.
struct Through<'r, L, V> {
    lender: Pin<&'r mut L>,
    visitor: V,
}
impl<F: ReceiverFamily, L: Lender<F>, V: SlotVisitor<L::Family>> Deliver<F> for Through<'_, L, V> {
    type Output = V::Output;
    #[inline(always)]
    fn visit<'p>(self, view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>) -> V::Output
    where
        F: 'p,
    {
        self.lender.lend(view, self.visitor)
    }
}

mod acquisitions {
    pub trait Sealed {}
}

/// Original fill order for the at most twelve slots in `for_tuples!`.
/// Only acquired guards are recorded. Constructed views need no retry.
#[derive(Default, Copy, Clone)]
pub struct Order {
    slots: [u8; 12],
    len: u8,
}
impl Order {
    fn push(&mut self, slot: u8) {
        self.slots[usize::from(self.len)] = slot;
        self.len += 1;
    }
    fn remove(&mut self, slot: u8) {
        let Some(pos) = self.slots().iter().position(|&i| i == slot) else {
            return;
        };
        self.slots.copy_within(pos + 1..usize::from(self.len), pos);
        self.len -= 1;
    }
    pub(super) fn slots(&self) -> &[u8] {
        &self.slots[..usize::from(self.len)]
    }
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Ordinary requests may make progress on several slots at once.
/// After branch dispatch, retry one slot at a time in recorded order.
#[derive(Clone, Copy)]
pub enum Request<F> {
    Needed(F),
    Retry(u8),
}

/// The acquisitions a [`crate::Drive`] takes views from, lent through `L`: one
/// [`ViewAcquisition`] or [`Constructed`] receiver, or a tuple of them, one
/// for each receiver of the operation.
pub trait Acquisitions<'view, L = AsAcquired>: acquisitions::Sealed {
    /// The families lent to the operation: one, or a tuple.
    type Receivers: Receivers;
    #[doc(hidden)]
    type Held;
    #[doc(hidden)]
    fn released() -> Self::Held;
    /// Acquire a view for each slot that needs one and holds none; whether
    /// any was acquired. When no ordinary request completes, the poll
    /// ends waiting, so the slots that do not need a view are advanced as by
    /// [`advance_unrequested`](Self::advance_unrequested).
    #[doc(hidden)]
    fn acquire(
        self: Pin<&mut Self>,
        held: Pin<&mut Self::Held>,
        request: Request<<Self::Receivers as Receivers>::Flags>,
        order: &mut Order,
        pending: &mut Order,
        cx: &mut Context<'_>,
    ) -> bool;
    #[doc(hidden)]
    fn release(
        self: Pin<&mut Self>,
        held: Pin<&mut Self::Held>,
        offered: <Self::Receivers as Receivers>::Flags,
        order: &mut Order,
    );
    /// Restore guards after dispatch. Never advance an unrelated pending
    /// acquisition in the middle of rebuilding the set.
    #[doc(hidden)]
    fn reacquire(
        mut self: Pin<&mut Self>,
        mut held: Pin<&mut Self::Held>,
        order: &mut Order,
        pending: &mut Order,
        cx: &mut Context<'_>,
    ) -> bool {
        let mut complete = true;
        let requested = core::mem::take(order);
        for &slot in requested.slots() {
            if !self
                .as_mut()
                .acquire(held.as_mut(), Request::Retry(slot), order, pending, cx)
            {
                pending.push(slot);
                complete = false;
            }
        }
        complete
    }
    #[doc(hidden)]
    fn advance_unrequested(self: Pin<&mut Self>, held: Pin<&mut Self::Held>, cx: &mut Context<'_>);
    #[doc(hidden)]
    fn lend<V: LendsVisitor<Self::Receivers>>(
        self: Pin<&mut Self>,
        lender: Pin<&mut L>,
        held: Pin<&mut Self::Held>,
        visitor: V,
    ) -> V::Output;
}

/// The lends of a single family, received one slot at a time.
struct Single<V>(V);
impl<F: ReceiverFamily, V: LendsVisitor<F>> SlotVisitor<F> for Single<V> {
    type Output = V::Output;
    #[inline(always)]
    fn visit<'x>(self, lend: Option<Lend<ViewLoan<'x, F>>>) -> V::Output
    where
        F: 'x,
    {
        self.0.visit(lend)
    }
}

impl<'view, S: Source<'view>> acquisitions::Sealed for S {}
impl<'view, S: Source<'view>, L: Lender<S::Family>> Acquisitions<'view, L> for S {
    type Receivers = L::Family;
    type Held = S::Held;
    #[inline(always)]
    fn released() -> S::Held {
        S::released()
    }
    #[inline(always)]
    fn acquire(
        self: Pin<&mut Self>,
        held: Pin<&mut S::Held>,
        _: Request<bool>,
        order: &mut Order,
        pending: &mut Order,
        cx: &mut Context<'_>,
    ) -> bool {
        // The only slot is the one that needs a view.
        if !pending.is_empty() {
            return false;
        }
        let ready = self.fill(held, cx);
        if ready {
            order.push(0);
        }
        ready
    }
    #[inline(always)]
    fn release(
        self: Pin<&mut Self>,
        mut held: Pin<&mut S::Held>,
        offered: bool,
        order: &mut Order,
    ) {
        if offered {
            self.answer(held.as_mut());
            if !S::holds(&held) {
                order.remove(0);
            }
        }
    }
    #[inline(always)]
    fn advance_unrequested(self: Pin<&mut Self>, held: Pin<&mut S::Held>, cx: &mut Context<'_>) {
        self.idle(&held, cx);
    }
    #[inline(always)]
    fn lend<V: LendsVisitor<L::Family>>(
        self: Pin<&mut Self>,
        lender: Pin<&mut L>,
        held: Pin<&mut S::Held>,
        visitor: V,
    ) -> V::Output {
        self.deliver(
            held,
            Through {
                lender,
                visitor: Single(visitor),
            },
        )
    }
}

/// One slot of a tuple, pinned for one lend.
struct Part<'r, 'view, S: Source<'view>, L> {
    source: Pin<&'r mut S>,
    held: Pin<&'r mut S::Held>,
    lender: Pin<&'r mut L>,
    view: PhantomData<&'view ()>,
}
impl<'view, S: Source<'view>, L: Lender<S::Family>> Part<'_, 'view, S, L> {
    #[inline(always)]
    fn lend<V: SlotVisitor<L::Family>>(self, visitor: V) -> V::Output {
        self.source.deliver(
            self.held,
            Through {
                lender: self.lender,
                visitor,
            },
        )
    }
}

/// Lends the view of one slot of a tuple with its state.
struct WithState<'r, C>(Pin<&'r mut C>);
impl<F: ReceiverFamily, C: SlotState<F>> Lender<F> for WithState<'_, C> {
    type Family = C::Family;
    #[inline]
    fn lend<'p, V: SlotVisitor<C::Family>>(
        self: Pin<&mut Self>,
        view: Option<Lend<Pin<&mut F::ReceiverView<'p>>>>,
        visitor: V,
    ) -> V::Output
    where
        F: 'p,
    {
        self.get_mut().0.as_mut().lend_slot(view, visitor)
    }
}

/// Lends the slots of a tuple one after another: each lend stays alive while
/// the later slots are lent and the call is polled. A chain lends its first
/// slot, then the rest through the next shorter chain, and prepends the
/// first lend to theirs.
trait Chain {
    type Receivers: Receivers;
    fn lend<V: LendsVisitor<Self::Receivers>>(self, visitor: V) -> V::Output;
}
impl<'view, S: Source<'view>, L: Lender<S::Family>> Chain for (Part<'_, 'view, S, L>,) {
    type Receivers = L::Family;
    #[inline]
    fn lend<V: LendsVisitor<L::Family>>(self, visitor: V) -> V::Output {
        self.0.lend(Single(visitor))
    }
}
macro_rules! chain {
    (
        ($first_source:ident $first_lender:ident $first_family:ident $_lend:ident $_index:tt $_borrow:lifetime $_inner:lifetime)
        $(($source:ident $lender:ident $family:ident $lend:ident $_rest_index:tt $_rest_borrow:lifetime $_rest_inner:lifetime))+
    ) => {
        const _: () = {
            struct Head<'r, 'view, $($source: Source<'view>, $lender,)+ V> {
                rest: ($(Part<'r, 'view, $source, $lender>,)+),
                visitor: V,
            }
            impl<'view, $first_family: ReceiverFamily, $($source: Source<'view>, $lender: Lender<$source::Family>,)+ V>
                SlotVisitor<$first_family> for Head<'_, 'view, $($source, $lender,)+ V>
            where
                V: LendsVisitor<($first_family, $($lender::Family,)+)>,
            {
                type Output = V::Output;
                #[inline]
                fn visit<'x>(self, first: Option<Lend<ViewLoan<'x, $first_family>>>) -> V::Output
                where
                    $first_family: 'x,
                {
                    Chain::lend(self.rest, Prepend { first, visitor: self.visitor })
                }
            }
            struct Prepend<'x, $first_family: ReceiverFamily, V> {
                first: Option<Lend<ViewLoan<'x, $first_family>>>,
                visitor: V,
            }
            impl<$first_family: ReceiverFamily, $($family: ReceiverFamily,)+ V>
                LendsVisitor<chain!(@rest $($family),+)> for Prepend<'_, $first_family, V>
            where
                V: LendsVisitor<($first_family, $($family,)+)>,
            {
                type Output = V::Output;
                #[inline]
                fn visit<'y>(self, rest: <chain!(@rest $($family),+) as Receivers>::Lends<'y>) -> V::Output
                where
                    chain!(@rest $($family),+): 'y,
                {
                    let chain!(@rest $($lend),+) = rest;
                    self.visitor.visit((self.first, $($lend,)+))
                }
            }
            impl<
                'r,
                'view,
                $first_source: Source<'view>,
                $first_lender: Lender<$first_source::Family>,
                $($source: Source<'view>, $lender: Lender<$source::Family>,)+
            > Chain
                for (
                    Part<'r, 'view, $first_source, $first_lender>,
                    $(Part<'r, 'view, $source, $lender>,)+
                )
            {
                type Receivers = ($first_lender::Family, $($lender::Family,)+);
                #[inline]
                fn lend<V: LendsVisitor<Self::Receivers>>(self, visitor: V) -> V::Output {
                    let (first, $($lend,)+) = self;
                    first.lend(Head { rest: ($($lend,)+), visitor })
                }
            }
        };
    };
    (@rest $name:ident) => { $name };
    (@rest $($name:ident),+) => { ($($name,)+) };
}
for_tuples!(chain);

macro_rules! tuple_acquisitions {
    ($(($source:ident $_b:ident $state:ident $lender:ident $index:tt $_borrow:lifetime $_inner:lifetime))+) => {
        impl<'view, $($source: Source<'view>),+> acquisitions::Sealed for ($($source,)+) {}

        impl<'view, $($source: Source<'view>),+> Acquisitions<'view, AsAcquired> for ($($source,)+) {
            type Receivers = ($($source::Family,)+);
            type Held = ($($source::Held,)+);
            fn released() -> Self::Held {
                ($($source::released(),)+)
            }
            fn acquire(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                request: Request<<Self::Receivers as Receivers>::Flags>,
                order: &mut Order,
                pending: &mut Order,
                cx: &mut Context<'_>,
            ) -> bool {
                // SAFETY: tuples have no destructor and are `Unpin` only when
                // every field is; their fields are pinned structurally.
                let (this, held) = unsafe { (self.get_unchecked_mut(), held.get_unchecked_mut()) };
                let mut acquired = false;
                $(
                    let requested = match request {
                        Request::Needed(needed) => needed.$index,
                        Request::Retry(index) => index == $index,
                    };
                    if requested && !$source::holds(&held.$index)
                        && !pending.slots().contains(&$index)
                        // SAFETY: both fields stay pinned in their respective tuples.
                        && unsafe {
                            Pin::new_unchecked(&mut this.$index)
                                .fill(Pin::new_unchecked(&mut held.$index), cx)
                        } {
                        order.push($index);
                        acquired = true;
                    }
                )+
                if !acquired && let Request::Needed(needed) = request {
                    // A slot asked for earlier may have an acquisition still
                    // pending; left unpolled, it could be granted the
                    // resource and hold it while the operation waits here.
                    $(
                        if !needed.$index {
                            pending.remove($index);
                            // SAFETY: the source stays in its pinned tuple slot.
                            unsafe { Pin::new_unchecked(&mut this.$index) }.idle(&held.$index, cx);
                        }
                    )+
                }
                acquired
            }
            fn release(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                offered: <Self::Receivers as Receivers>::Flags,
                order: &mut Order,
            ) {
                // SAFETY: as in `acquire`.
                let (this, held) = unsafe { (self.get_unchecked_mut(), held.get_unchecked_mut()) };
                $(
                    if offered.$index {
                        // SAFETY: both fields stay in their pinned tuples.
                        unsafe {
                            Pin::new_unchecked(&mut this.$index)
                                .answer(Pin::new_unchecked(&mut held.$index))
                        };
                        if !$source::holds(&held.$index) {
                            order.remove($index);
                        }
                    }
                )+
            }
            fn advance_unrequested(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                cx: &mut Context<'_>,
            ) {
                // SAFETY: as in `acquire`.
                let (this, held) = unsafe { (self.get_unchecked_mut(), held.get_unchecked_mut()) };
                // SAFETY: each source stays pinned in its own slot.
                $(unsafe { Pin::new_unchecked(&mut this.$index) }.idle(&held.$index, cx);)+
            }
            fn lend<V: LendsVisitor<Self::Receivers>>(
                self: Pin<&mut Self>,
                _: Pin<&mut AsAcquired>,
                held: Pin<&mut Self::Held>,
                visitor: V,
            ) -> V::Output {
                // SAFETY: as in `acquire`.
                let (this, held) = unsafe { (self.get_unchecked_mut(), held.get_unchecked_mut()) };
                $(let mut $lender = AsAcquired;)+
                Chain::lend(
                    ($(Part {
                        // SAFETY: the source tuple pins this field.
                        source: unsafe { Pin::new_unchecked(&mut this.$index) },
                        // SAFETY: the held tuple pins this field.
                        held: unsafe { Pin::new_unchecked(&mut held.$index) },
                        lender: Pin::new(&mut $lender),
                        view: PhantomData,
                    },)+),
                    visitor,
                )
            }
        }

        impl<'view, $($source: Source<'view>, $state: SlotState<$source::Family>),+>
            Acquisitions<'view, Composing<($($state,)+)>> for ($($source,)+)
        {
            type Receivers = ($(<$state as SlotState<$source::Family>>::Family,)+);
            type Held = ($($source::Held,)+);
            fn released() -> Self::Held {
                ($($source::released(),)+)
            }
            fn acquire(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                request: Request<<Self::Receivers as Receivers>::Flags>,
                order: &mut Order,
                pending: &mut Order,
                cx: &mut Context<'_>,
            ) -> bool {
                <Self as Acquisitions<'view, AsAcquired>>::acquire(self, held, request, order, pending, cx)
            }
            fn release(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                offered: <Self::Receivers as Receivers>::Flags,
                order: &mut Order,
            ) {
                <Self as Acquisitions<'view, AsAcquired>>::release(self, held, offered, order)
            }
            fn advance_unrequested(
                self: Pin<&mut Self>,
                held: Pin<&mut Self::Held>,
                cx: &mut Context<'_>,
            ) {
                <Self as Acquisitions<'view, AsAcquired>>::advance_unrequested(self, held, cx)
            }
            fn lend<V: LendsVisitor<Self::Receivers>>(
                self: Pin<&mut Self>,
                lender: Pin<&mut Composing<($($state,)+)>>,
                held: Pin<&mut Self::Held>,
                visitor: V,
            ) -> V::Output {
                // SAFETY: as in `acquire`; the states are pinned structurally
                // in their `Composing`.
                let (this, held, states) = unsafe {
                    (
                        self.get_unchecked_mut(),
                        held.get_unchecked_mut(),
                        &mut lender.get_unchecked_mut().state,
                    )
                };
                // SAFETY: each state stays pinned in its own tuple slot.
                $(let mut $lender = WithState(unsafe { Pin::new_unchecked(&mut states.$index) });)+
                Chain::lend(
                    ($(Part {
                        // SAFETY: the source tuple pins this field.
                        source: unsafe { Pin::new_unchecked(&mut this.$index) },
                        // SAFETY: the held tuple pins this field.
                        held: unsafe { Pin::new_unchecked(&mut held.$index) },
                        lender: Pin::new(&mut $lender),
                        view: PhantomData,
                    },)+),
                    visitor,
                )
            }
        }
    };
}
for_tuples!(tuple_acquisitions);
