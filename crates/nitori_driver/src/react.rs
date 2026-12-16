//! Reaction points and handlers supplied by the parts of a composition.
//!
//! The part that defines a [`ReactionPoint`] names its payload. Each
//! responding part names a [`Reaction`] in a node kind's
//! [`Share`](crate::structure::Share). For a firing, the composition
//! reads the parts in order and the eligible kinds from the root to the
//! selected node. It lends each reaction its declared inputs.
//! Two successive reactions can reborrow the same field.
//!
//! The driver fires [`NodeStarted`] after addition and [`NodeEnding`]
//! before removal. Both points collect reactions from the node's own
//! kind and from its ancestors' kinds.
//!
//! A point whose reactions only recompute from the current state can be
//! [`Deferred`]: a [`Defer`](crate::need::Defer) need records the point at
//! a node, and the driver runs the reactions once at the end of the step,
//! for each point and node recorded.

use core::marker::PhantomData;

use crate::{
    id::Numbered,
    need::{Need, Pos, View},
    structure::NodeKind,
};

pub(crate) mod choice;
pub(crate) mod selection;

pub use choice::ReactionChoice;

/// A point an action has, that other parts react to: its type-level
/// number tells it apart, and the payload is what the action tells them.
///
/// A [`Fire`](crate::need::Fire) need fires an [`Immediate`] point. A
/// [`Defer`](crate::need::Defer) need records a [`Deferred`] point, whose
/// payload is `()`. The driver fires its own points [`NodeStarted<K>`] and
/// [`NodeEnding<K>`].
pub trait ReactionPoint: Numbered + 'static {
    /// What a firing carries to every reaction, borrowed for `'a`.
    type Payload<'a>: Copy;
    /// When the reactions run: [`Immediate`], the default, or [`Deferred`].
    type Timing: ReactionTiming<Self::Payload<'static>> = Immediate;
}

/// When the reactions to a [`ReactionPoint`] with the payload `T` run:
/// [`Immediate`] or [`Deferred`].
#[diagnostic::on_unimplemented(
    message = "a deferred reaction point carries no payload, not `{T}`",
    note = "a point whose `Timing` is `Deferred` has `type Payload<'a> = ();` its reactions read what they need from components"
)]
pub trait ReactionTiming<T>: timing::Sealed {}

/// The reactions run where the point is fired, by a
/// [`Fire`](crate::need::Fire) need, with the firing's payload.
pub struct Immediate;
impl<T> ReactionTiming<T> for Immediate {}

/// The reactions run at the end of the driver's step: a
/// [`Defer`](crate::need::Defer) need records the point at a node, and the
/// driver runs the reactions once for each point and node recorded.
///
/// For reactions that only recompute from the current state, so that
/// running them once at the end gives what running them at each record
/// would. The point carries no payload.
pub struct Deferred;
impl ReactionTiming<()> for Deferred {}

mod timing {
    /// Only this crate says when reactions run.
    pub trait Sealed {}
    impl Sealed for super::Immediate {}
    impl Sealed for super::Deferred {}
}

/// A point reactions can be listed for: every [`ReactionPoint`], and the
/// driver's own two. Not written by a part: what [`Reaction`] and the
/// lending of reactions need of a point.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a reaction point",
    note = "a part defines a reaction point by implementing `ReactionPoint`"
)]
pub trait Point: sealed::Sealed + Numbered + 'static {
    /// What a firing carries to every reaction, borrowed for `'a`.
    type Payload<'a>: Copy;
}
impl<R: ReactionPoint> Point for R {
    type Payload<'a> = R::Payload<'a>;
}
mod sealed {
    /// Only this crate says what a [`Point`](super::Point) is.
    pub trait Sealed {}
    impl<R: super::ReactionPoint> Sealed for R {}
    impl<K> Sealed for super::NodeStarted<K> {}
    impl<K> Sealed for super::NodeEnding<K> {}
}

/// A part's reaction to the point `P`: its needs, taken around the lend
/// point the point is fired at, and what it does.
pub trait Reaction<P: Point>: 'static {
    /// The needs.
    type Needs: Need;
    /// The point was fired with `payload`; the view of the needs is at the
    /// position `Q`.
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, payload: P::Payload<'_>);
}

/// An item of the `Reacts` of a [`Share`](crate::structure::Share): the
/// reaction `R` to the point `P`.
pub struct ReactsTo<P, R>(PhantomData<fn() -> (P, R)>);

/// The kinds of the lend point and every kind above it.
#[doc(hidden)]
pub struct WithLendPoint;

/// A node of the kind `K` was added: the driver fires it at the node, with
/// the reactions of `K` and of the kinds above it. Only the driver fires
/// it: it is not a capability.
#[derive(Numbered)]
pub struct NodeStarted<K>(PhantomData<fn() -> K>);
impl<K: NodeKind> Point for NodeStarted<K>
where
    Self: Numbered,
{
    type Payload<'a> = ();
}

/// A node of the kind `K` is to end: the driver fires it at the node,
/// with the reactions of `K` and of the kinds above it. The reactions
/// run while the node is still in the tree, before its calls are dropped
/// and its components end. Only the driver fires this point.
#[derive(Numbered)]
pub struct NodeEnding<K>(PhantomData<fn() -> K>);
impl<K: NodeKind> Point for NodeEnding<K>
where
    Self: Numbered,
{
    type Payload<'a> = ();
}
