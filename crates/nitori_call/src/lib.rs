#![doc = include_str!("../README.md")]
//!
//! ## Exclusive access
//!
//! A slot is borrowed mutably by each use, so steps run one after another:
//!
//! ```
//! # use nitori_call::{Direct, ReceiverAccess, ReceiverSlot};
//! # use std::{future::poll_fn, task::Poll};
//! async fn sequential(io: &mut ReceiverSlot<'_, Direct<Vec<u8>>>) {
//!     poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(()))).await;
//!     poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(()))).await;
//! }
//! ```
//!
//! Two concurrent uses of one slot are rejected; sharing must be explicit.
//!
//! ```compile_fail,E0524
//! # use nitori_call::{Direct, ReceiverAccess, ReceiverSlot};
//! # use std::{future::poll_fn, task::Poll};
//! async fn concurrent(io: &mut ReceiverSlot<'_, Direct<Vec<u8>>>) {
//!     let first = poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(())));
//!     let second = poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(())));
//!     let _ = (first, second);
//! }
//! ```
//!
//! ## The brand
//!
//! No operation returns its slot for every brand:
//!
//! ```compile_fail,E0521
//! # use nitori_call::{Emitter, Operation, ReceiverFamily, ReceiverSlot, Start};
//! # use std::future::{Ready, ready};
//! struct Leak;
//! impl<F: ReceiverFamily> Operation<F> for Leak {
//!     type Output = ReceiverSlot<'static, F>;
//!     type Yield = !;
//! }
//! impl<'s, F: ReceiverFamily> Start<'s, ReceiverSlot<'s, F>> for Leak {
//!     type Fut = Ready<ReceiverSlot<'static, F>>;
//!     fn start(self, io: ReceiverSlot<'s, F>, _: Emitter<'s, !>) -> Self::Fut {
//!         ready::<ReceiverSlot<'static, F>>(io)
//!     }
//! }
//! ```
//!
//! and a call rejects an operation that accepts only one brand, such as one
//! that stores its slot in outside state:
//!
//! ```compile_fail
//! # use nitori_call::{Call, Direct, Emitter, Operation, ReceiverSlot, Start};
//! # use std::future::{Ready, ready};
//! type F = Direct<Vec<u8>>;
//! struct Keep<'x>(&'x mut Option<ReceiverSlot<'x, F>>);
//! impl Operation<F> for Keep<'_> {
//!     type Output = ();
//!     type Yield = !;
//! }
//! impl<'x> Start<'x, ReceiverSlot<'x, F>> for Keep<'x> {
//!     type Fut = Ready<()>;
//!     fn start(self, io: ReceiverSlot<'x, F>, _: Emitter<'x, !>) -> Ready<()> {
//!         *self.0 = Some(io);
//!         ready(())
//!     }
//! }
//! fn store<'x>(kept: &'x mut Option<ReceiverSlot<'x, F>>) {
//!     let _ = Call::new(Keep(kept));
//! }
//! ```
//!
//! ## Threads
//!
//! A view is used only on the thread polling its call. A slot may move to a
//! scoped thread during a poll, but using the view there panics:
//!
//! ```should_panic
//! #![feature(impl_trait_in_assoc_type)]
//! # use nitori_call::{Call, Direct, DirectView, Emitter, Lend, Operation, ReceiverAccess, ReceiverFamily, Start};
//! # use std::{future::{Future, poll_fn}, pin::{Pin, pin}, task::{Context, Poll, Waker}};
//! struct Elsewhere;
//! impl<F: ReceiverFamily> Operation<F> for Elsewhere {
//!     type Output = ();
//!     type Yield = !;
//! }
//! impl<'s, A: ReceiverAccess + Send> Start<'s, A> for Elsewhere {
//!     type Fut = impl Future<Output = ()>;
//!     fn start(self, mut io: A, _: Emitter<'s, !>) -> Self::Fut {
//!         async move {
//!             poll_fn(|cx| {
//!                 let waker = cx.waker().clone();
//!                 std::thread::scope(|scope| {
//!                     scope.spawn(|| io.poll_access(&mut Context::from_waker(&waker), |_, _| Poll::Ready(())));
//!                 });
//!                 Poll::Ready(())
//!             })
//!             .await
//!         }
//!     }
//! }
//! let mut call = pin!(Call::<Direct<u8>, _>::new(Elsewhere));
//! let mut value = 0;
//! let _ = call.as_mut().poll_return_with(
//!     Some(Lend::Fixed(pin!(DirectView(Pin::new(&mut value))))),
//!     &mut Context::from_waker(Waker::noop()),
//! );
//! ```
//!
//! A slot is not `Sync`, so threads cannot share one:
//!
//! ```compile_fail,E0277
//! # use nitori_call::{Direct, ReceiverSlot};
//! fn shared(io: &ReceiverSlot<'_, Direct<Vec<u8>>>) {
//!     std::thread::scope(|scope| {
//!         scope.spawn(|| io);
//!     });
//! }
//! ```
//!
//! A call is `Send` when everything its operation keeps besides the slot is
//! `Send`. The resource and its views need not be: they are used only
//! during a poll, on the polling thread.
//!
//! ```
//! #![feature(impl_trait_in_assoc_type)]
//! # use nitori_call::{Call, Direct, Emitter, Operation, ReceiverAccess, ReceiverFamily, Start};
//! # use std::{future::{Future, poll_fn}, rc::Rc, task::Poll};
//! struct Touch;
//! impl<F: ReceiverFamily> Operation<F> for Touch {
//!     type Output = ();
//!     type Yield = !;
//! }
//! impl<'s, A: ReceiverAccess> Start<'s, A> for Touch {
//!     type Fut = impl Future<Output = ()>;
//!     fn start(self, mut io: A, _: Emitter<'s, !>) -> Self::Fut {
//!         async move { poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(()))).await }
//!     }
//! }
//! fn assert_send<T: Send>(_: T) {}
//! assert_send(Call::<Direct<Rc<u8>>, _>::new(Touch));
//! ```
//!
//! An operation that keeps something else that is not `Send` across a wait
//! makes its call not `Send`:
//!
//! ```compile_fail,E0599
//! #![feature(impl_trait_in_assoc_type)]
//! # use nitori_call::{Call, Direct, Emitter, Operation, ReceiverAccess, ReceiverFamily, Start};
//! # use std::{future::{Future, poll_fn}, rc::Rc, task::Poll};
//! struct Hold;
//! impl<F: ReceiverFamily> Operation<F> for Hold {
//!     type Output = ();
//!     type Yield = !;
//! }
//! impl<'s, A: ReceiverAccess> Start<'s, A> for Hold {
//!     type Fut = impl Future<Output = ()>;
//!     fn start(self, mut io: A, _: Emitter<'s, !>) -> Self::Fut {
//!         async move {
//!             let kept = Rc::new(());
//!             poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(()))).await;
//!             drop(kept);
//!         }
//!     }
//! }
//! trait SendCall: Send { fn require_send(&self) {} }
//! impl<T: Send> SendCall for T {}
//! Call::<Direct<Vec<u8>>, _>::new(Hold).require_send();
//! ```
#![no_std]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![feature(impl_trait_in_assoc_type)]
#![cfg_attr(feature = "fn-operation", feature(async_fn_traits, unboxed_closures))]

extern crate alloc;
#[cfg(any(feature = "std", test))]
extern crate std;

#[macro_use]
mod tuples;
mod receiver;
pub use receiver::{BorrowedReceiver, Direct, DirectView, Receiver, ReceiverFamily};
#[allow(unsafe_code)]
mod loan;
pub use loan::{Lent, ViewLoan, ViewOperation};
#[allow(unsafe_code)]
mod access;
pub use access::{
    Access, AccessPlan, AtHand, DirectAccess, Lentness, OnPoll, ProvideAccess, ReceiverAccess,
    ReceiverSlot, ReleaseView,
};
mod into_access;
pub use into_access::IntoReceiverAccess;
mod access_operation;
pub use access_operation::{AccessMode, AccessOperation, OnAccess, OnReceiver};
#[allow(unsafe_code)]
mod lent;
pub use lent::{LentAccess, LentAccesses, LentCall, LentSlot};
mod compose;
pub use compose::{ProjectionState, ViewProjection, project_access};
#[allow(unsafe_code)]
mod receivers;
pub use receivers::{Accesses, Receivers};
#[allow(unsafe_code)]
mod call;
pub use call::{Call, CallPoll, DynCall, Emitter, Lend, Operation, RootOperation, Start};
mod call_slot;
pub use call_slot::CallSlot;
mod segmented;
pub use segmented::Segmented;
#[allow(unsafe_code)]
mod child;
pub use child::Child;
#[cfg(feature = "fn-operation")]
mod fn_operation;
#[cfg(feature = "fn-operation")]
pub use fn_operation::{FnOperation, fn_operation};
#[allow(unsafe_code)]
mod driver;
pub use driver::{
    AcquiredScope, AcquisitionState, Acquisitions, BoundCall, CallExecutor, Constructed, Drive,
    ReceiverScope, ViewAcquisition, drive, drive_composed,
};
#[allow(unsafe_code)]
mod lock;
#[cfg(feature = "std")]
pub use lock::StdMutexAcquire;
pub use lock::{Guarded, Lock, LockAcquisition, Locked};

/// Generate an operation and its conveniences from an async function taking a
/// receiver access first.
///
/// The operation is a struct named after the function in CamelCase, with the
/// remaining arguments as fields. An argument written as a pattern, such as
/// `(start, end): (u8, u8)` or `_: u8`, is passed to the function whole and
/// named `argument_N` after its position in the parameter list, counting the
/// access as 0. Arguments may mention the access only as `A::Family`; when one
/// does, the struct takes the family as a last type parameter `Family`. Users
/// of the macro enable `impl_trait_in_assoc_type`.
///
/// The access may also name its family with a type parameter of the function,
/// as `A: ReceiverAccess<Family = F>` with `F: Write<()>`, which is how the
/// operations of `nitori_io` are written; the operation is still defined for
/// every family with those bounds. The output and the item type
/// can then write `F::Error`; arguments and where clauses name an associated
/// type with its trait, as `<F as Write<()>>::Error`. A struct that takes the
/// family as a parameter names it `F`.
///
/// ```
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{Direct, ReceiverAccess, ReceiverFamily, call};
/// # trait Counter: ReceiverFamily { type Error; }
/// # impl Counter for Direct<u8> { type Error = (); }
/// #[call(sync)]
/// async fn check<F: Counter, A: ReceiverAccess<Family = F>>(io: &mut A) -> Result<(), F::Error> {
///     Ok(())
/// }
/// # fn main() { assert_eq!(0u8.sync_check_unpin(), Ok(())); }
/// ```
///
/// An access bounded by [`LentAccess`] instead makes an operation that runs
/// only in a [`LentCall`]: it has access methods on lent accesses and no host
/// methods, so `sync` is an error. The access trait is recognized by the last
/// segment of its path, which a renamed import hides.
///
/// Several leading accesses make an operation over several receivers, and they
/// may share a family parameter, as `Operation<(F, F)>`. After the first, every
/// parameter bounded by an access trait is one of these accesses, never an
/// ordinary argument, so it must have the form the first has:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{Direct, ReceiverAccess, call};
/// #[call]
/// async fn concrete(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     second: &mut impl ReceiverAccess<Family = Direct<u32>>,
/// ) {
/// }
/// ```
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn shared(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     second: &impl ReceiverAccess<Family: Sized>,
/// ) {
/// }
/// ```
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn shared_named<A: ReceiverAccess<Family: Sized>>(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     second: &A,
/// ) {
/// }
/// ```
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn by_value(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     second: impl ReceiverAccess<Family: Sized>,
/// ) {
/// }
/// ```
///
/// The other arguments neither depend on the accesses nor name an access
/// trait in another form:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn wrapped(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     second: &mut impl ReceiverAccess<Family: Sized>,
///     third: Option<&mut impl ReceiverAccess<Family: Sized>>,
/// ) {
/// }
/// ```
///
/// Accesses come first:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn late<A: ReceiverAccess<Family: Sized>>(
///     first: &mut impl ReceiverAccess<Family: Sized>,
///     length: usize,
///     second: &mut A,
/// ) {
/// }
/// ```
///
/// With `yields = Item`, each `yield value` written directly in the function
/// body emits an item, and the return value is the final value. The crate
/// enables `yield_expr` as well. `yield` in closures (including coroutines),
/// async blocks, nested items and macro arguments is left as written. The
/// function gains a last parameter `&mut Emitter<'_, Item>`, and its access
/// method returns a [`Child`].
///
/// Arguments:
///
/// - `module = name` generates the operation in a new module `name`;
///   `module = self`, the default, in the current module.
/// - `sync` also generates `sync_*` host methods, which return the final value.
/// - `yields = Item` declares the type of the items.
///
/// A `yield` needs the item type declared:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type, yield_expr)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn undeclared(io: &mut impl ReceiverAccess<Family: Sized>) {
///     yield 1;
/// }
/// ```
///
/// The crate must enable `yield_expr`, since the compiler checks the syntax
/// before the macro runs:
///
/// ```compile_fail,E0658
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call(yields = u8)]
/// async fn ungated(io: &mut impl ReceiverAccess<Family: Sized>) {
///     yield 1;
/// }
/// ```
///
/// and a `yield` inside a closure is not an item:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type, yield_expr)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call(yields = u8)]
/// async fn nested(io: &mut impl ReceiverAccess<Family: Sized>) {
///     let emit = || yield 1;
/// }
/// ```
///
/// A parameter may not take the name of a destructured argument:
///
/// ```compile_fail
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn clash(io: &mut impl ReceiverAccess<Family: Sized>, (a, b): (u8, u8), argument_1: u8) {}
/// ```
///
/// Without `sync`, there are no synchronous host methods:
///
/// ```compile_fail,E0599
/// #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{ReceiverAccess, call};
/// #[call]
/// async fn nothing(io: &mut impl ReceiverAccess<Family: Sized>) {}
/// let mut host = 0_u8;
/// host.sync_nothing_unpin();
/// ```
pub use nitori_call_macros::call;
/// Generate operations and conveniences from a capability trait's poll methods.
///
/// Each `poll_name` method becomes an operation struct `Name`, which is also
/// the future it starts. Type and const parameters of the trait become
/// parameters of the structs and of the convenience traits. A method whose
/// arguments mention `Self` gives its struct a type parameter `Family`.
///
/// Every by-value parameter of a `poll_name` method (that is, any parameter
/// other than a top-level `&T` or `&mut T`) must implement `Clone` and is
/// cloned once on every poll of the generated future; pass non-`Clone` or
/// expensive-to-clone values as `&T` or `&mut T` (or `&mut Option<T>` when
/// handing over ownership).
///
/// Any other method whose first parameter is a view is synchronous. It becomes
/// a method of `{Trait}Ext` for each [`LentAccess`], which panics like
/// [`with`](LentAccess::with) outside a poll, and of `{Trait}ViewExt` for the
/// [`Access`] of the family. A method exists on the view alone when its
/// signature ties anything to the lifetimes of the view, or when it returns
/// `impl Trait`, which captures them. A trait may have only synchronous
/// methods, and then has no `{Trait}HostExt`. A synchronous method may not
/// share its name with the operation of a poll method:
///
/// ```compile_fail
/// # use nitori_call::{ReceiverFamily, capability};
/// # use std::{pin::Pin, task::{Context, Poll}};
/// #[capability]
/// pub trait Twice: ReceiverFamily {
///     fn poll_read<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>) -> Poll<u8>
///     where
///         Self: 'v;
///     fn read<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> u8
///     where
///         Self: 'v;
/// }
/// ```
///
/// Arguments:
///
/// - `module = name` generates the operations in module `name`; by default
///   the module is the trait's name in snake case. `module = self` generates
///   them in the current module.
/// - `sync` also generates `sync_*` host methods.
pub use nitori_call_macros::capability;

/// Support for generated code; not a stable interface.
#[doc(hidden)]
pub mod __private {
    use core::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    /// An emitter for operations that emit nothing.
    pub fn detached() -> crate::Emitter<'static, !> {
        crate::Emitter::detached()
    }

    /// Complete a future that must not wait.
    pub fn run_sync<T>(future: impl Future<Output = T>) -> T {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("synchronous operation returned Pending"),
        }
    }
}
