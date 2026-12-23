//! What the driver does with every component of a node: its operations.
//!
//! A component is the `Self` of [`Component<O, L, K>`](Component): `O` is
//! the part whose share it is in, `L` the whole list of parts, `K` the
//! node kind. A component may be generic over the list, and act
//! differently by which parts are in it. The part `O` comes before `L`,
//! so the crate that defines a part can write the operations of a generic
//! type of another crate (`impl<X, L, K> Component<MyPart, L, K> for
//! TheirType<X>`). A bare type parameter the host chooses cannot be `Self`
//! of a foreign trait (E0210); such a component is kept in [`Held<X>`].
//!
//! The operations are associated functions, synchronous, which the driver
//! calls: [`build`](Build::build) when the node is added,
//! [`wake`](Component::wake) when the component's waker is woken,
//! [`end`](Component::end) when the node ends. Each is lent a view, as a
//! call is: `wake` and `end` their declared [`Needs`](Component::Needs) at
//! the component's node, and [`build`](Build::build) its
//! [`BuildNeeds`](Build::BuildNeeds) from the tree before insertion.
//! The composition proves these needs as it does for a call.
//!
//! A part lists the kinds of nodes it extends, one
//! [`Share`](crate::structure::Share) each, in [`Part::Shares`]: the
//! components there, the calls and the reactions. In a kind it does not
//! list, it keeps nothing. Its contributions to the families of contributed
//! capabilities are listed in [`Part::Contributions`], one
//! [`Contribution`](crate::capability::Contribution) each
//! ([`capability`](crate::capability)).
//!
//! Every part has construction arguments, whose type may depend on the
//! whole list ([`Part<L>`](Part)); the driver puts them in one list
//! ([`ArgsOf<L>`](ArgsOf)). Every `build` is handed the arguments of its
//! own part, and all of the list, in which [`part_args`] finds another
//! part's by its number, or nothing when the list does not have it:
//!
//! ```
//! use nitori_driver::{
//!     component::{ArgsOf, Build, FindArgs, Part, PartList, part_args},
//!     nitori_hetero::{List, list::List0, list},
//!     id::Numbered,
//!     need::{EmptyPos, Pos, View},
//!     structure::NodeKind,
//! };
//!
//! struct Root;
//! impl NodeKind for Root {
//!     type Children = List0;
//! }
//! /// Two parts and their arguments.
//! #[derive(Numbered)]
//! struct Base;
//! struct BaseArgs {
//!     window: u64,
//! }
//! impl<L> Part<L> for Base {
//!     type Args = BaseArgs;
//! }
//! #[derive(Numbered)]
//! struct Reset;
//! struct ResetArgs {
//!     after: u64,
//! }
//! impl<L> Part<L> for Reset {
//!     type Args = ResetArgs;
//! }
//!
//! /// A component of `Base`, generic over the list of parts: it resets
//! /// its streams only when the list has `Reset`.
//! struct Streams {
//!     window: u64,
//!     resets: Option<u64>,
//! }
//! impl<L, K: NodeKind> Build<Base, L, K> for Streams
//! where
//!     L: PartList<L> + FindArgs<Reset, L>,
//! {
//!     fn build<P: Pos>(
//!         _: &mut K::Start,
//!         own: &BaseArgs,
//!         args: &ArgsOf<L>,
//!         _: View<'_, nitori_hetero::list::List0, P>,
//!     ) -> Self {
//!         let resets = part_args::<Reset, L>(args).map(|r| r.after);
//!         Streams { window: own.window, resets }
//!     }
//! }
//!
//! type With = List![Base, Reset];
//! let s = <Streams as Build<Base, With, Root>>::build::<EmptyPos>(
//!     &mut (),
//!     &BaseArgs { window: 8 },
//!     &list![BaseArgs { window: 8 }, ResetArgs { after: 3 }],
//!     nitori_hetero::list::List0,
//! );
//! assert_eq!((s.window, s.resets), (8, Some(3)));
//! type Without = List![Base];
//! let s = <Streams as Build<Base, Without, Root>>::build::<EmptyPos>(
//!     &mut (),
//!     &BaseArgs { window: 8 },
//!     &list![BaseArgs { window: 8 }],
//!     nitori_hetero::list::List0,
//! );
//! assert_eq!((s.window, s.resets), (8, None));
//! ```
//!
//! A host's bare type is not a component of another crate's part:
//!
//! ```compile_fail,E0210
//! use nitori_driver::{
//!     component::{ArgsOf, Build, Part, PartList},
//!     nitori_hetero::list::List0,
//!     id::Numbered,
//!     need::{Pos, View},
//!     structure::NodeKind,
//! };
//! trait Estimator {
//!     fn new() -> Self;
//! }
//! #[derive(Numbered)]
//! struct Base;
//! impl<L> Part<L> for Base {
//!     type Args = ();
//! }
//! impl<X: Estimator + 'static, L: PartList<L>, K: NodeKind> Build<Base, L, K> for X {
//!     fn build<P: Pos>(_: &mut K::Start, _: &(), _: &ArgsOf<L>, _: View<'_, nitori_hetero::list::List0, P>) -> Self {
//!         X::new()
//!     }
//! }
//! ```
//!
//! it is kept in [`Held`]:
//!
//! ```
//! use nitori_driver::{
//!     component::{ArgsOf, Build, Held, Part, PartList},
//!     nitori_hetero::list::List0,
//!     id::Numbered,
//!     need::{Pos, View},
//!     structure::NodeKind,
//! };
//! trait Estimator {
//!     fn new() -> Self;
//! }
//! #[derive(Numbered)]
//! struct Base;
//! impl<L> Part<L> for Base {
//!     type Args = ();
//! }
//! impl<X, L, K> Build<Base, L, K> for Held<X>
//! where
//!     X: Estimator + Numbered + 'static,
//!     L: PartList<L>,
//!     K: NodeKind,
//! {
//!     fn build<P: Pos>(_: &mut K::Start, _: &(), _: &ArgsOf<L>, _: View<'_, nitori_hetero::list::List0, P>) -> Self {
//!         Held(X::new())
//!     }
//! }
//! ```
//!
//! A component declares its state and other inputs together in
//! [`Component::Needs`]. Use [`Mut<Self>`](crate::need::Mut) to change its
//! state and [`Ref<Self>`](crate::need::Ref) to read it. Use
//! [`SequentialNeeds`](crate::need::SequentialNeeds) to take overlapping
//! loans in successive steps.
use core::marker::PhantomData;

use nitori_hetero::list::{List, List0};

use crate::{
    id::Numbered,
    need::{Need, Pos, View},
    structure::NodeKind,
};

pub(crate) mod construction;

/// The construction arguments of the part `Self` in a composition of the
/// parts `L`; their type may depend on the whole list.
///
/// Every part of a composition is `#[derive(Numbered)]` ([`Numbered`]),
/// checked where the composition is written: its contributions and its
/// arguments ([`part_args`]) are found by its number. A part without one
/// does not compile:
///
/// ```compile_fail,E0277
/// use nitori_driver::{component::{Part, PartsNumbered}, nitori_hetero::List};
/// struct Counter;
/// impl<L> Part<L> for Counter {
///     type Args = ();
/// }
/// fn require_numbered<P: PartsNumbered>() {}
/// require_numbered::<List![Counter]>();
/// ```
pub trait Part<L> {
    /// The arguments.
    type Args;
    /// The shares of this part in the kinds of nodes it extends, one
    /// [`Share`](crate::structure::Share) per kind; none by default. On a
    /// kind it does not list, the part keeps nothing: no components, no
    /// calls and no reactions. A kind of the structure listed twice does
    /// not compile; the shares at a kind the structure it is composed in
    /// does not have are left out, not refused, and not checked for being
    /// listed twice.
    type Shares = List0;
    /// The part's contributions to the families of contributed
    /// capabilities, one [`Contribution`](crate::capability::Contribution)
    /// per family; none by default. To a family it does not list, and the
    /// composition's [`Contributions`](crate::call::Composition::Contributions)
    /// does not list for it either, it contributes `()`. See
    /// [`capability`](crate::capability).
    type Contributions = List0;
}
/// The arguments of a list of parts `Self` in a composition of the parts
/// `L`: one per part, in order.
pub trait PartList<L> {
    /// The canonical part sequence without its storage layout.
    type Sequence: List;
    /// The list of arguments.
    type Args;
}
impl<Actual, Parts: PartList<Actual>, Layout> PartList<Actual>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    type Sequence = Parts::Sequence;
    type Args = Parts::Args;
}

/// The arguments of every part of the list `L`.
pub type ArgsOf<L> = <L as PartList<L>>::Args;

/// The canonical part sequence without a composition's storage layout.
pub type PartSequenceOf<L> = <L as PartList<L>>::Sequence;

/// The arguments of the part `O` in `args`, those of every part of the
/// list `L`, found by the part's number; `None` when `L` does not have
/// `O`. What a constructor's [`build`](Build::build) reads another
/// part's arguments with; its own it is handed. Every part of `L`, and
/// `O`, is `#[derive(Numbered)]` ([`Numbered`]), whichever part is
/// looked for and wherever it is in the list.
pub fn part_args<O, L>(args: &ArgsOf<L>) -> Option<&<O as Part<L>>::Args>
where
    O: Part<L>,
    L: FindArgs<O, L>,
{
    <L as FindArgs<O, L>>::find(args)
}

/// Every part of the list `Self` has a number ([`Numbered`]): what the
/// proof of a composition asks of its parts.
#[doc(hidden)]
pub trait PartsNumbered {}
impl<Parts: PartsNumbered, Layout> PartsNumbered
    for crate::structure::PartsWithRows<Parts, Layout>
{
}

/// The arguments of the part `O` in those of a list `Self` of parts, in a
/// composition of the parts `L`, by the parts' numbers: the first part of
/// the list with the number of `O`, or none. What [`part_args`] finds
/// with; every part of the list, and `O`, has a number
/// ([`Numbered`]).
#[diagnostic::on_unimplemented(
    message = "the arguments of `{O}` are not looked for in those of the parts `{Self}`",
    label = "a list of parts with a number each",
    note = "`part_args` finds a part's arguments by the parts' numbers: every part of the list, and `{O}`, is `#[derive(Numbered)]`; a component generic over the list of parts bounds it by `FindArgs<{O}, L>`"
)]
pub trait FindArgs<O: Part<L>, L>: PartList<L> {
    /// The arguments of `O` in `args`, if the list has it.
    fn find(args: &Self::Args) -> Option<&O::Args>;
}
impl<O: Part<L>, L, Parts: FindArgs<O, L>, Layout> FindArgs<O, L>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    fn find(args: &Self::Args) -> Option<&O::Args> {
        Parts::find(args)
    }
}
/// Why a node ends, as its components' [`end`](Component::end) is told;
/// `R` is its kind's reason ([`NodeKind::EndReason`]).
#[derive(Debug, PartialEq, Eq)]
pub enum EndCause<'a, R> {
    /// Ended for this reason, which the request to end it gave.
    Reason(&'a R),
    /// A node above it ended, and it ends with it.
    Above,
    /// The driver was dropped, or told to [`end`](crate::driver::Driver::end),
    /// before the node ended.
    Dropped,
}
impl<R> Clone for EndCause<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R> Copy for EndCause<'_, R> {}

/// The runtime operations of a component in the share of the part `O`, in a
/// composition of the parts `L`, in a node of the kind `K`.
///
/// [`wake`](Component::wake) and [`end`](Component::end) do nothing by
/// default. Each operation is generic over the position `P` of its needs,
/// as a call is over the structure: the driver gives the position it
/// inferred where the structure is known.
///
/// To use the component's own state, declare `Mut<Self>` or `Ref<Self>` in
/// `Needs`. If more than one part provides the type, qualify the need with
/// [`FromPart`](crate::need::FromPart). To notify other components after
/// changing state, put [`Fire`](crate::need::Fire) in a later branch of
/// [`SequentialNeeds`](crate::need::SequentialNeeds), passing the result
/// from the first branch as a local value.
///
/// If one part registers the same component type on a node and on an
/// ancestor, `Mut<Self>`, `Ref<Self>`, and `WakerOf<Self>` are ambiguous
/// at the child. Both registrations match the same `FromPart` qualifier.
/// Use distinct component types for the two nodes to borrow either one.
///
/// Destructure the view according to the declared need:
///
/// ```
/// use nitori_driver::{
///     need::{Members, Mut, Pos, Ref, Under, View},
///     nitori_hetero::{List, list_pat},
/// };
///
/// struct Total(u32);
/// struct Limit(u32);
/// struct Budget;
///
/// fn scalar<P: Pos>(total: View<'_, Mut<Total>, P>) {
///     total.0 += 1;
/// }
///
/// fn capped<P: Pos>(list_pat![total, limit]: View<'_, List![Mut<Total>, Ref<Limit>], P>) {
///     total.0 = (total.0 + 1).min(limit.0);
/// }
///
/// fn drain<P: Pos>(
///     list_pat![total, mut members]: View<'_, List![Mut<Total>, Under<Budget, Mut<u32>>], P>,
/// ) {
///     for (_, remaining) in members.iter_mut() {
///         total.0 += **remaining;
///         **remaining = 0;
///     }
/// }
/// ```
///
/// With empty needs the view has no component state:
///
/// ```compile_fail,E0609
/// use nitori_driver::{
///     component::{Component, Part, PartList},
///     need::{Pos, View},
///     structure::NodeKind,
/// };
///
/// struct Counter(u32);
///
/// impl<O: Part<L>, L: PartList<L>, K: NodeKind> Component<O, L, K> for Counter {
///     fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
///         view.0 += 1;
///     }
/// }
/// ```
pub trait Component<O: Part<L>, L: PartList<L>, K: NodeKind>: Sized + 'static {
    /// What [`wake`](Component::wake) and [`end`](Component::end) take
    /// at the node. Defaults to an empty list.
    type Needs: Need = List0;
    /// The component's waker was woken.
    fn wake<P: Pos>(_view: View<'_, Self::Needs, P>) {}
    /// The node ends for `cause`, after every descendant has ended.
    /// Its [`NodeEnding`](crate::react::NodeEnding) reactions have run and
    /// its calls are not polled again. The driver ends the node's components
    /// in the composition's part order. Once they have all ended, it removes
    /// the node from the tree.
    ///
    /// The components and the calls are dropped later: by the caller of
    /// [`Driver::take_ended`](crate::driver::Driver::take_ended), or as the
    /// next entry into the driver begins. What must not wait for that, such
    /// as leaving a queue that others read, is done here. A component built
    /// in place of this one is built before this one is dropped.
    fn end<P: Pos>(_view: View<'_, Self::Needs, P>, _cause: EndCause<'_, K::EndReason>) {}
}

/// Construct one component or a list of components in the share of part
/// `O` at the new node of kind `K`.
///
/// A component listed directly in a [`Share`](crate::structure::Share)
/// or as [`One`] builds itself. A [`Group`] builds a list whose members enter
/// the share as independent components.
pub trait Build<O: Part<L>, L: PartList<L>, K: NodeKind>: Sized + 'static {
    /// A child constructor borrows at its parent. [`OwnKey`](crate::need::OwnKey)
    /// gives the new child's key. [`Ref`](crate::need::Ref) and
    /// [`Mut`](crate::need::Mut) search the parent and its ancestors.
    ///
    /// [`Under`](crate::need::Under) can borrow components on another branch
    /// below an anchor on that chain. Every edge from the anchor to the
    /// member must be [`AtMostOne`](crate::structure::AtMostOne). Request
    /// a shared or exclusive component, or a list of them. If any edge is
    /// absent, that view is empty and the constructor still runs. Code
    /// generic over the position can use [`Members`](crate::need::Members).
    ///
    /// Simultaneous borrows must be compatible. Each constructor releases
    /// its borrows before the next one runs. Even components built earlier
    /// on the new node are invisible until insertion. A root constructor
    /// has no build needs.
    type BuildNeeds: Need = List0;
    /// The component for a single build, or the component list for a group.
    type Output: 'static = Self;

    /// Use what the caller gave the new node to start from, the arguments
    /// of its own part and of all parts, and the view of its build needs.
    /// The constructors run in the order of the parts, then their order
    /// in each share, with the same mutable `start`.
    fn build<P: Pos>(
        start: &mut K::Start,
        own: &O::Args,
        args: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output;
}

/// A list of [`One`] and [`Group`] entries in a
/// [`Share`](crate::structure::Share), in construction order.
pub struct Constructors<List>(PhantomData<fn() -> List>);

/// Construct the component `C` using its [`Build`] implementation.
pub struct One<C>(PhantomData<fn() -> C>);

/// Construct a canonical list of components with one call to `G`'s [`Build`].
pub struct Group<G>(PhantomData<fn() -> G>);

/// A component whose type is a type parameter the host chooses, kept so
/// that a part can write its operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Numbered)]
pub struct Held<X>(pub X);

#[cfg(test)]
mod tests;
