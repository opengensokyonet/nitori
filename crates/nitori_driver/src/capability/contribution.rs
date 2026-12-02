//! Find each part's contribution to a family in the part's list or in
//! the composition's list, by the numbers of the part and family. Collect
//! their needs in part order for the branches of a contributed capability.
mod segmented;

use core::marker::PhantomData;

use nitori_hetero::list::List;

use super::Contribute;
use crate::{
    call::Composition,
    component::Part,
    id::{False, True},
};

/// An item of a part's [`Contributions`](Part::Contributions): the
/// part's contribution `C` to the family `F`, `C` implementing
/// [`Contribute<F>`](Contribute).
///
/// The family is found by its number ([`Numbered`](crate::id::Numbered)).
pub struct Contribution<F, C>(PhantomData<fn() -> (F, C)>);

/// An item of a composition's
/// [`Contributions`](Composition::Contributions): the contribution `C`
/// of the part `O` to the family `F`, `C` implementing
/// [`Contribute<F>`](Contribute).
///
/// It is written for a part that does not know the family. An item of the
/// composition's list may also be a whole list of these, spliced in: what
/// the crate of a family exports for the parts it knows. The part and the
/// family are found by their numbers ([`Numbered`](crate::id::Numbered)); a part that is not
/// one of the composition's does not compile.
#[allow(clippy::type_complexity)]
pub struct PartContribution<O, F, C>(PhantomData<fn() -> (O, F, C)>);

/// The composition's parts and its own list of contributions.
#[doc(hidden)]
#[diagnostic::on_unimplemented(message = "`{Self}` is not a composition")]
pub trait ContributionLists: 'static {
    /// The parts.
    type Parts;
    /// The composition's own list of contributions.
    type Contributions;
}
impl<Q: Composition> ContributionLists for Q {
    type Parts = Q::Parts;
    type Contributions = Q::Contributions;
}

/// The resolved contributions to family `F`, in composition part order.
pub trait CompositionContributions<F> {
    /// A canonical list with one entry per part. A part without a
    /// contribution has the entry `()`.
    type Contributions: List;
}

impl<F, Q: ContributionLists> CompositionContributions<F> for Q
where
    Q::Parts: PartContributions<F, Q>,
{
    type Contributions = <Q::Parts as PartContributions<F, Q>>::Resolved;
}

/// Resolves a list of parts of composition `Q` in order.
#[doc(hidden)]
pub trait PartContributions<F, Q> {
    /// The contribution of each part.
    type Resolved: List;
}

impl<F, Q, Parts: PartContributions<F, Q>, Layout> PartContributions<F, Q>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    type Resolved = Parts::Resolved;
}

/// The contribution of the part `Self` of the composition `Q` to the
/// family `F`: the one written in its own list or in the composition's,
/// or `()`.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the contribution of the part `{Self}` for the family `{F}` is not found in `{Q}`",
    note = "a part's contribution is found by the numbers of the part and the family: the family is `#[derive(Numbered)]`, and so is every part of the composition"
)]
pub trait ContributionTo<F, Q> {
    /// The contribution.
    type Contribution: Contribute<F>;
}
impl<F, Q: ContributionLists, O: Part<Q::Parts>> ContributionTo<F, Q> for O
where
    O::Contributions: FindOwn<F>,
    Q::Contributions: FindListed<O, F>,
    <O::Contributions as FindOwn<F>>::Out:
        Settle<O, F, <Q::Contributions as FindListed<O, F>>::Out>,
{
    type Contribution = <<O::Contributions as FindOwn<F>>::Out as Settle<
        O,
        F,
        <Q::Contributions as FindListed<O, F>>::Out,
    >>::Out;
}

/// A search found nothing.
#[doc(hidden)]
pub struct Unlisted;
/// A search found the contribution `C`, once.
#[doc(hidden)]
pub struct Listed<C>(PhantomData<fn() -> C>);
/// A search found more than one.
#[doc(hidden)]
pub struct ListedTwice;

/// The item at the family `F` of a part's own list `Self`, by the
/// families' numbers.
#[doc(hidden)]
pub trait FindOwn<F> {
    /// [`Unlisted`], [`Listed`] or [`ListedTwice`].
    type Out;
}
/// The item at the part `O` and the family `F` of a composition's list
/// `Self`, by their numbers; an item that is a list is searched in turn.
#[doc(hidden)]
pub trait FindListed<O, F> {
    /// [`Unlisted`], [`Listed`] or [`ListedTwice`].
    type Out;
}
/// Both answers yes.
#[doc(hidden)]
pub trait Both<B> {
    /// [`True`] or [`False`].
    type Out;
}
impl<B> Both<B> for True {
    type Out = B;
}
impl<B> Both<B> for False {
    type Out = False;
}
/// An item that matched (`Self` is [`True`]) or did not, with what the
/// items after it found.
#[doc(hidden)]
pub trait Hit<C, Rest> {
    /// [`Unlisted`], [`Listed`] or [`ListedTwice`].
    type Out;
}
impl<C, Rest> Hit<C, Rest> for False {
    type Out = Rest;
}
impl<C> Hit<C, Unlisted> for True {
    type Out = Listed<C>;
}
impl<C, D> Hit<C, Listed<D>> for True {
    type Out = ListedTwice;
}
impl<C> Hit<C, ListedTwice> for True {
    type Out = ListedTwice;
}
/// What a list spliced in found, with what the items after it found.
#[doc(hidden)]
pub trait Join<B> {
    /// [`Unlisted`], [`Listed`] or [`ListedTwice`].
    type Out;
}
impl<B> Join<B> for Unlisted {
    type Out = B;
}
impl<C> Join<Unlisted> for Listed<C> {
    type Out = Listed<C>;
}
impl<C, D> Join<Listed<D>> for Listed<C> {
    type Out = ListedTwice;
}
impl<C> Join<ListedTwice> for Listed<C> {
    type Out = ListedTwice;
}
impl<B> Join<B> for ListedTwice {
    type Out = ListedTwice;
}

/// What the part's own list found (`Self`) and what the composition's
/// found (`G`), settled: the one contribution, or `()` when neither has
/// one.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the contribution of the part `{O}` for the family `{F}` is written in more than one place",
    note = "a part's contribution to a family is written once: in the part's own `Contributions` or in the composition's, not both, and once in each list, the lists spliced into the composition's counted"
)]
pub trait Settle<O, F, G> {
    /// The contribution.
    type Out: Contribute<F>;
}
impl<O, F> Settle<O, F, Unlisted> for Unlisted {
    type Out = ();
}
impl<O, F, C: Contribute<F>> Settle<O, F, Unlisted> for Listed<C> {
    type Out = C;
}
impl<O, F, C: Contribute<F>> Settle<O, F, Listed<C>> for Unlisted {
    type Out = C;
}

/// Every item of a composition's list `Self` names one of its parts
/// `Parts`, by number, and is the one place the contribution of that part for
/// that family is written: not in the part's own list as well, nor twice
/// in `All`, the composition's whole list; the lists spliced in too.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a list of contributions",
    note = "a composition's `Contributions` lists `PartContribution<O, F, C>`, or whole lists of them, spliced in",
    note = "the parts and the families are found by their numbers: every part of the composition, and every family it lists, is `#[derive(Numbered)]`"
)]
pub trait ListedKnown<Parts, All> {}
/// The contribution of the part `O` for the family `F`, listed in the
/// composition's whole list `All`, is written there once and not in the
/// part's own list: checked when `O` is one of the parts `Parts` (`Self`
/// is [`True`]); when it is not, [`PartOfComposition`] says so.
#[doc(hidden)]
pub trait ListedOnce<O, F, Parts, All> {}
impl<O, F, Parts, All> ListedOnce<O, F, Parts, All> for True
where
    O: Part<Parts>,
    O::Contributions: FindOwn<F>,
    All: FindListed<O, F>,
    <O::Contributions as FindOwn<F>>::Out: WrittenOnce<O, F, <All as FindListed<O, F>>::Out>,
{
}
impl<O, F, Parts, All> ListedOnce<O, F, Parts, All> for False {}

/// Every part of the list `Self`, in a composition of the parts `Parts`,
/// lists each family once in its own list.
#[doc(hidden)]
pub trait OwnListedOnce<Parts> {}
impl<All, Parts: OwnListedOnce<All>, Layout> OwnListedOnce<All>
    for crate::structure::PartsWithRows<Parts, Layout>
{
}
/// Every family of the items `Self` of the part `O`'s own list `All` is
/// in `All` once.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a list of contributions of the part `{O}`",
    note = "a part's `Contributions` lists `Contribution<F, C>`, one per family; every family it lists is `#[derive(Numbered)]`"
)]
pub trait OwnOnce<O, All> {}
/// What the part's own list found (`Self`) and what the composition's
/// found (`G`) are one item between them: checked where the composition
/// is written, whether or not a need takes the family.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the contribution of the part `{O}` for the family `{F}` is written in more than one place",
    note = "a part's contribution to a family is written once: in the part's own `Contributions` or in the composition's, not both, and once in each list, the lists spliced into the composition's counted"
)]
pub trait WrittenOnce<O, F, G> {}
impl<O, F, C> WrittenOnce<O, F, Listed<C>> for Unlisted {}
impl<O, F, C> WrittenOnce<O, F, Unlisted> for Listed<C> {}
/// The part `O` a composition's list names is one of its parts: [`True`]
/// only.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the composition lists a contribution of `{O}`, which is not one of its parts",
    label = "`{O}` is not among the parts",
    note = "an item `PartContribution<O, F, C>` of a composition's `Contributions`, or of a list spliced in, names a part of the composition; a contribution of a part it does not have is left out of the list"
)]
pub trait PartOfComposition<O> {}
impl<O> PartOfComposition<O> for True {}
