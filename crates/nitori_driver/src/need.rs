//! Inputs of a component, call, request handler or reaction.
//!
//! A [`Need`] describes the shape of a borrow. A composition selects
//! the fields for each view in its declared plans. Local loans can use the
//! selected node and its ancestors. Parts declare plans that visit other
//! branches.
//!
//! Lists of inputs and their views have the same canonical segment shape.
//! An input can also be a single field or a named structure. Plans must
//! supply a view at a live node. Represent an optional field or member
//! inside that view, so its absence does not drop the operation.

//! A local loan can name only fields supplied by its view.
//!
//! ```compile_fail,E0609
//! use nitori_driver::driver::compile_loans;
//! struct RootView<'a> { own: &'a mut u8 }
//! compile_loans! {
//!     Loan [RootView<'a>] { read Fields { ref child: u8 } }
//! }
//! ```
//!
//! A declared field's type is checked against the structure's field type.
//!
//! ```compile_fail,E0308
//! use nitori_driver::driver::compile_loans;
//! struct RootView<'a> { own: &'a mut u8 }
//! compile_loans! {
//!     Loan [RootView<'a>] { read Fields { ref own: u16 } }
//! }
//! ```
//!
//! A loan's branches reborrow in sequence. A branch must be released
//! before the same field can be lent to a second branch.
//!
//! ```compile_fail,E0499
//! use nitori_driver::driver::compile_loans;
//! struct Row { own: u8 }
//! compile_loans! {
//!     Loan [storage Row] {
//!         first First { mut own: u8 }
//!         second Second { mut own: u8 }
//!     }
//! }
//! let mut row = Row { own: 0 };
//! let mut loan = Loan::from_storage(&mut row);
//! let first = loan.first();
//! let second = loan.second();
//! *first.own += *second.own;
//! ```
use core::marker::PhantomData;

mod cap;
mod context;
mod locator;
mod view;
mod waker;

pub use cap::Cap;
pub use context::{Clock, LentClock, RequestBox, Requests, WakeBox, Wakes};
pub use locator::{AtTarget, Count, ExactlyOne};
#[cfg(test)]
pub(crate) use view::KeyedView;
pub use view::{EmptyPos, Members, Need, Optional, Pos, Shape, Single, SingleView, View};
pub use waker::{ComponentWaker, WakerOf};

/// An exclusive borrow of a component of type `X`.
pub struct Mut<X>(PhantomData<fn() -> X>);
impl<X: 'static> Need for Mut<X> {
    type View<'t, P: Pos> = &'t mut X;
}

/// A shared borrow of a component of type `X`.
pub struct Ref<X>(PhantomData<fn() -> X>);
impl<X: 'static> Need for Ref<X> {
    type View<'t, P: Pos> = &'t X;
}

/// The view of `T` at the members selected under an anchor `A`.
///
/// The position supplies the shape of the result. The plan determines the
/// anchor and selects its members.
pub struct Under<A, T>(PhantomData<fn() -> (A, T)>);
impl<A: 'static, T: MemberNeed> Need for Under<A, T> {
    type View<'t, P: Pos> = T::Collected<'t, P>;
}

/// A need taken at each member of an [`Under`], and what the members'
/// views are gathered into.
pub trait MemberNeed: Need {
    /// The result of the `Under`, lent for `'t` at its position `P`.
    type Collected<'t, P: Pos>;
}
impl<X: 'static> MemberNeed for Mut<X> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<Self::View<'t, P::Inner>>;
}
impl<X: 'static> MemberNeed for Ref<X> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<Self::View<'t, P::Inner>>;
}
impl<B: AtTarget + 'static, T: Need> MemberNeed for At<B, T> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<Self::View<'t, P::Inner>>;
}
/// `T` taken at the node the declared plan selects for the component `B`.
///
/// Inside an [`Under`], the plan lends it separately for each selected member.
pub struct At<B, T>(PhantomData<fn() -> (B, T)>);
impl<B: AtTarget + 'static, T: Need> Need for At<B, T> {
    type View<'t, P: Pos> = <B::Count as Count>::Out<T::View<'t, P::Inner>>;
}

/// A cloned key of the selected node.
pub struct OwnKey<K>(PhantomData<fn() -> K>);
impl<K: 'static> Need for OwnKey<K> {
    type View<'t, P: Pos> = K;
}

/// The address by keys of the selected node, from the root.
///
/// A concrete address is a [`KeyAddress`](crate::structure::KeyAddress).
/// When the need uses [`PosAddress`], the position supplies the address type.
pub struct OwnAddress<A = PosAddress>(PhantomData<fn() -> A>);
impl<A: AddressForm> Need for OwnAddress<A> {
    type View<'t, P: Pos> = A::View<P>;
}
/// [`OwnAddress`] lent as the position gives it ([`Pos::Address`]).
pub struct PosAddress;
/// What [`OwnAddress`]`<Self>` is lent as, at a position.
pub trait AddressForm: 'static {
    /// The view at the position `P`.
    type View<P: Pos>;
}
impl AddressForm for PosAddress {
    type View<P: Pos> = P::Address;
}
impl<R: crate::structure::NodeKind, T: 'static> AddressForm for crate::structure::KeyAddress<R, T> {
    type View<P: Pos> = crate::structure::KeyAddress<R, T>;
}

/// Takes `N` from the components contributed by the part `P`.
///
/// The selected part must provide a unique matching component on the visible
/// chain. This selector leaves the view of `N` unchanged.
pub struct FromPart<P, N>(PhantomData<fn() -> (P, N)>);

impl<P: 'static, N: Need> Need for FromPart<P, N> {
    type View<'t, Posn: Pos> = N::View<'t, Posn>;
}

/// Shapes the fields of a plan into the view its needs expect.
#[doc(hidden)]
pub trait LoanValues<V> {
    /// Returns the fields as a list or unwraps the only field.
    fn into_view(self) -> V;
}

impl<L: nitori_hetero::list::List> LoanValues<L> for L {
    fn into_view(self) -> L {
        self
    }
}

impl<T> LoanValues<T> for nitori_hetero::list::List1<T> {
    fn into_view(self) -> T {
        let nitori_hetero::list_pat![value] = self;
        value
    }
}
