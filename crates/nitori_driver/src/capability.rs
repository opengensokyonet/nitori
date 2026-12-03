//! Capabilities assembled from short, named borrows.
//!
//! A [`Capability`] defines the data its object needs. A composition supplies
//! these fields through [`ShortCapability`](crate::driver::ShortCapability).
//! The caller can release that loan before using another branch.
//!
//! A family of contributed capabilities has one contribution per part.
//! Each contribution implements [`Contribute`] and is declared in the part
//! with [`Contribution`] or supplied by the composition with
//! [`PartContribution`]. [`ContributionOf`] selects that part's contribution
//! to a family in the composition. A
//! [`ShortContribution`](crate::driver::ShortContribution) runs the
//! contribution using the fields borrowed for its branch.
//!
//! A part is found by its number, and a family by its own
//! [`Numbered`](crate::id::Numbered) identity. The composition rejects a
//! contribution appearing in both declarations or more than once. It
//! also rejects declarations for parts it doesn't include.

use nitori_hetero::{list::List0, sum::Sum0};

use crate::need::{Need, Pos, View};

mod dispatch;
pub use dispatch::{
    BranchOwner, BranchParts, DispatchBranch, DispatchByPart, EachByPart, EmptyBranch,
};
pub(crate) mod contribution;
pub use contribution::{CompositionContributions, Contribution, PartContribution};

/// The contribution of `O` to family `F` in composition `Q`.
pub type ContributionOf<O, F, Q> = <O as contribution::ContributionTo<F, Q>>::Contribution;

/// The resolved contributions to family `F` in the part order of `Q`.
pub type ContributionsOf<Q, F> = <Q as CompositionContributions<F>>::Contributions;

// ---------------------------------------------------------------- composed capabilities

/// A composed capability: needs, and the object made of their view.
///
/// A short loan builds the object from the fields declared at the call site.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a capability",
    note = "a capability implements `Capability` and declares the view it assembles"
)]
pub trait Capability: 'static {
    /// The needs.
    type Needs: Need;
    /// The object, lent for `'t`, of the needs' view at `P`.
    type Object<'t, P: Pos>;
    /// Put the object together.
    fn assemble<'t, P: Pos>(view: View<'t, Self::Needs, P>) -> Self::Object<'t, P>;
}

// ---------------------------------------------------------------- contributed capabilities

/// What the type `Self` needs to contribute to the family `F`.
///
/// The part lists it as a [`Contribution`], or the composition lists it
/// as a [`PartContribution`]. An unlisted part contributes `()`. The
/// type can define how to use the short loan with [`DispatchRun`] or
/// [`EachRun`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` is listed as a contribution to the family `{F}` and does not implement `Contribute<{F}>`",
    note = "a contribution implements `Contribute<{F}>` to declare the needs of its part's branch"
)]
pub trait Contribute<F> {
    /// The needs of this contribution.
    type Needs: Need;
}

/// The contribution of a part that has none: no needs.
impl<F> Contribute<F> for () {
    type Needs = List0;
}

/// The needs of a part for a family in a composition.
///
/// In a generated loan, use one branch of
/// [`SequentialNeeds`](crate::need::SequentialNeeds) per part. Annotate the
/// contribution's implementation with [`export_needs`](crate::export_needs)
/// so the composition can read its declaration. The generated plan reads
/// visible `List!` declarations from the part and the composition.
/// Use the same spelling of `F` as in the registered contribution so the
/// composition macro can find its declaration.
pub type PartNeeds<F, Q, O> = <ContributionOf<O, F, Q> as Contribute<F>>::Needs;

/// What the contribution `Self` to the family `F` does with `R`, its
/// part's alternative of a sum, with the argument `A`, lent its needs
/// alone at the position `P`; giving `O`.
pub trait DispatchRun<F, R, A, O>: Contribute<F> {
    /// Dispatch the item.
    fn dispatch_run<P: Pos>(needs: View<'_, Self::Needs, P>, item: R, arg: A) -> O;
}
/// A part that contributes nothing dispatches the empty sum.
impl<F, A, O> DispatchRun<F, Sum0, A, O> for () {
    fn dispatch_run<P: Pos>(_: View<'_, List0, P>, item: Sum0, _: A) -> O {
        match item {}
    }
}
/// What the contribution `Self` to the family `F` does in turn with the
/// argument `A`, lent its needs alone at the position `P`.
pub trait EachRun<F, A>: Contribute<F> {
    /// Run the contribution.
    fn each_run<P: Pos>(needs: View<'_, Self::Needs, P>, arg: &mut A);
}
/// A part that contributes nothing runs as nothing.
impl<F, A> EachRun<F, A> for () {
    fn each_run<P: Pos>(_: View<'_, List0, P>, _: &mut A) {}
}
