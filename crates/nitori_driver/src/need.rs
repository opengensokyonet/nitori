//! Inputs of a component, call, request handler or reaction.
//!
//! A [`Need`] describes the shape of a borrow. A composition selects
//! the fields for each view. [`Mut`] and [`Ref`] search upwards from the
//! lend point. [`Under`] selects the members of a subtree, and [`At`] changes
//! the lend point using a selector declared by the composition.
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
mod scope;
mod sequential;
mod view;
mod waker;

pub use cap::Cap;
pub use context::{Clock, LentClock, RequestBox, Requests, WakeBox, Wakes};
pub use locator::{AtTarget, Count, ExactlyOne};
#[doc(hidden)]
pub use scope::{ChildScopePosition, ScopeSource, ScopeState};
pub use scope::{EachChild, Scope};
#[doc(hidden)]
pub use sequential::{BranchList, BranchPosition, BranchSource, NonEmptyBranches};
pub use sequential::{Fire, Firing, Sequential, SequentialNeeds};
#[doc(hidden)]
pub use view::{Below, Here, MemberEdge, MemberKeys, MemberRoute, MemberStorage};
pub use view::{
    EmptyPos, Keyed, KeyedView, Members, Need, Optional, Pos, Shape, Single, SingleView, View,
};
pub(crate) use waker::ComponentTarget;
pub use waker::{ComponentWaker, WakerOf};

/// A structural position for an automatically selected node or collection.
#[doc(hidden)]
pub struct TreePosition<S, I>(PhantomData<fn() -> (S, I)>);

impl<S: Shape, I: Pos> Pos for TreePosition<S, I> {
    type Shape = S;
    type Inner = I;
}

/// The address type of a generated tree loan.
#[doc(hidden)]
pub struct AddressPosition<A>(PhantomData<fn() -> A>);

impl<A: 'static> Pos for AddressPosition<A> {
    type Address = A;
}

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
/// The composition finds the unique node on the current path carrying `A`,
/// then the one kind at or below it that carries the member components of
/// `T`. The route's storage determines the result: a [`SingleView`], an
/// [`Option`], or a [`KeyedView`]. Each result supports [`Members`].
/// An exclusive member need stays within that member's subtree.
///
/// A keyed loan collects member keys and views into heap storage on each
/// loan. [`KeyedView::split_own`] can allocate again for the two groups.
///
/// A single loan can have only one keyed `Under` per member kind, even
/// when different anchors reach that kind. To take several components at
/// each member, put their needs in one `Under<A, List![...]>`.
/// Two keyed loans also overlap if they traverse the same keyed edge and
/// either loans a component exclusively there or below it. Merge them into
/// one `Under`, anchoring a deeper `Under` at its member.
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
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<X: 'static> MemberNeed for Ref<X> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<B: AtTarget + 'static, T: Need> MemberNeed for At<B, T> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<A: 'static, T: MemberNeed> MemberNeed for Under<A, T> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}

/// `T` taken at the node the declared plan selects for the component `B`.
///
/// The composition supplies one selector per `B` in its `locators` block.
/// It must return a live node carrying `B`. The view follows [`AtTarget::Count`].
/// Inside an [`Under`], the plan runs the selector for each selected member.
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

impl<P: 'static, N: MemberNeed> MemberNeed for FromPart<P, N> {
    type Collected<'t, Posn: Pos> = <Posn::Shape as Shape>::Out<'t, Self::View<'t, Posn::Inner>>;
}

impl<K: 'static> MemberNeed for OwnKey<K> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<A: AddressForm> MemberNeed for OwnAddress<A> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<C: nitori_clock::MonotonicClock + 'static> MemberNeed for Clock<C> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<R: 'static> MemberNeed for Requests<R> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}
impl<Pr: 'static> MemberNeed for Wakes<Pr> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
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
