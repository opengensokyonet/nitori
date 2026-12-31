//! Run access-side operations on an existing access or a receiver.
use crate::{CallExecutor, Emitter, Operation, Receiver, ReceiverFamily, ReceiverSlot, Start};
use core::{future::Future, pin::Pin};

mod sealed {
    pub trait Sealed {}
}

/// How an operation obtains access: [`OnAccess`] or [`OnReceiver`].
pub trait AccessMode: sealed::Sealed {}

/// The operation runs on the access it is given.
pub struct OnAccess;
/// The operation runs as a call on the receiver it is given.
pub struct OnReceiver;
impl sealed::Sealed for OnAccess {}
impl sealed::Sealed for OnReceiver {}
impl AccessMode for OnAccess {}
impl AccessMode for OnReceiver {}

type Slot<'a, R> = ReceiverSlot<'a, <R as Receiver>::Family>;

/// An operation written once on an access `S`: run as it is on an access
/// ([`OnAccess`]), or as one call on a receiver ([`OnReceiver`]), which the
/// framework provides for every operation on the call's slot.
///
/// The access `S` is given by value: the caller passes `&mut a` to borrow
/// an access it keeps, and a call gives its slot by value. The implementor
/// therefore writes it for every access, `impl<A: ReceiverAccess<…>>
/// AccessOperation<A> for Op`, which covers both. A caller that keeps its
/// access bounds `Op: AccessOperation<&'a mut I, …>`, and one that runs it
/// on a local borrow bounds it `for<'x> Op: AccessOperation<&'x mut I, …>`.
/// The framework requires `for<'s> Output = T` on the call's slot, so
/// [`Output`](Self::Output) does not depend on a borrow's lifetime. Inside
/// the operation, wrap the access given by value instead of borrowing it
/// again under a higher-ranked bound, which can run into
/// [rust#100013](https://github.com/rust-lang/rust/issues/100013).
///
/// To open a call on a receiver that is pinned, pass its pinned pointer.
/// A receiver passed directly must be `Unpin`.
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use core::{future::Future, marker::PhantomPinned};
/// use nitori_call::{AccessOperation, ReceiverAccess, direct_receiver};
///
/// struct Fixed(PhantomPinned);
/// direct_receiver!(impl [] for Fixed);
///
/// struct Observe;
/// impl<A: ReceiverAccess> AccessOperation<A> for Observe {
///     type Output = ();
///     type RunningOn = impl Future<Output = ()>;
///     fn run_on(self, _io: A) -> Self::RunningOn {
///         async move {}
///     }
/// }
///
/// let mut receiver = Fixed(PhantomPinned);
/// Observe.run_on(&mut receiver);
/// ```
#[must_use = "access operations do nothing until run_on is called and its future is polled"]
pub trait AccessOperation<S, How: AccessMode = OnAccess> {
    /// What the operation gives.
    type Output;
    /// The future of [`run_on`](Self::run_on): it holds the access `io`. It
    /// has no lifetime parameter of its own: a borrow's lifetime is in `S`.
    /// Implement it as `impl Future<…>` (`impl_trait_in_assoc_type`).
    type RunningOn: Future<Output = Self::Output>;
    /// Run the operation on `io`: the access by value, usually a borrow
    /// (`&mut a`) of one the caller keeps.
    fn run_on(self, io: S) -> Self::RunningOn;
}

/// The call that runs an [`AccessOperation`] on a receiver's slot.
struct OnSlot<Op>(Op);

impl<F, Op, T> Operation<F> for OnSlot<Op>
where
    F: ReceiverFamily,
    for<'s> Op: AccessOperation<ReceiverSlot<'s, F>, Output = T>,
{
    type Output = T;
    type Yield = !;
}

impl<'s, F, Op, T> Start<'s, ReceiverSlot<'s, F>> for OnSlot<Op>
where
    F: ReceiverFamily,
    for<'t> Op: AccessOperation<ReceiverSlot<'t, F>, Output = T>,
{
    type Fut = <Op as AccessOperation<ReceiverSlot<'s, F>>>::RunningOn;
    fn start(self, slot: ReceiverSlot<'s, F>, _: Emitter<'s, !>) -> Self::Fut {
        self.0.run_on(slot)
    }
}

impl<'r, R, Op, T> AccessOperation<&'r mut R, OnReceiver> for Op
where
    R: Receiver + Unpin,
    for<'s> Op: AccessOperation<Slot<'s, R>, Output = T>,
{
    type Output = T;
    type RunningOn = impl Future<Output = T>;
    fn run_on(self, io: &'r mut R) -> Self::RunningOn {
        async move { Pin::new(io).execute(OnSlot(self)).await }
    }
}
