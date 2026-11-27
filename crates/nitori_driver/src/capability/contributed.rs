//! Lending and running one part's contribution at a time.
//!
//! [`Contributed<F, Q>`](Contributed) takes what every part's
//! contribution to the family `F` takes, as the branches of a `+`
//! ([`Plus`](crate::need::Plus)), one branch per part in the order of the
//! parts. The parts' needs are not checked against one another, so two
//! parts may take the same component exclusive; against the other needs of
//! the list, it takes every component any part takes. Its view
//! ([`ContributedView`]) lends one part's needs at a time, again for each item:
//! the contribution is handed the view of its needs at their position, as a
//! reaction is ([`DispatchRun`], [`EachRun`]), so it may take a branch
//! of a `+` of its own, end it, and take another before the next item.
//!
//! Two parts' contributions to one family that take the same component
//! exclusive can use the same family:
//!
//! ```
//! #![feature(impl_trait_in_assoc_type)]
//! use nitori_driver::{
//!     __private::calls::{Root, StillClock, Total},
//!     capability::{Contribute, Contributed, DispatchRun, PartContribution},
//!     component::Part,
//!     composition, explain,
//!     frunk_core::HList,
//!     id::Numbered,
//!     need::{Mut, Pos, View},
//!     structure::Share,
//! };
//!
//! #[derive(Numbered)]
//! struct Tally;
//! /// Either part's contribution: the total, exclusive.
//! struct Add;
//! impl Contribute<Tally> for Add {
//!     type Needs = Mut<Total>;
//! }
//! impl DispatchRun<Tally, u32, (), ()> for Add {
//!     fn dispatch_run<P: Pos>(total: View<'_, Self::Needs, P>, n: u32, (): ()) {
//!         total.0 += n;
//!     }
//! }
//! #[derive(Numbered)]
//! struct Counter;
//! impl<L> Part<L> for Counter {
//!     type Args = ();
//!     type Shares = HList![Share<Root, HList![Total]>];
//! }
//! #[derive(Numbered)]
//! struct Audit;
//! impl<L> Part<L> for Audit {
//!     type Args = ();
//! }
//! type Adds = HList![PartContribution<Counter, Tally, Add>, PartContribution<Audit, Tally, Add>];
//! struct Q;
//! composition!(impl for Q: Root, HList![Counter, Audit], StillClock, u8, Adds);
//!
//! explain!(Q, Root, HList![Contributed<Tally, Q>]);
//! ```
//!
//! Both borrows in one part's needs still overlap:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Root, StillClock, Total},
//! #     capability::{Contribute, Contributed, PartContribution},
//! #     component::Part,
//! #     composition, explain,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::Mut,
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct Add;
//! # impl Contribute<Tally> for Add {
//! #     type Needs = HList![Mut<Total>, Mut<Total>];
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>];
//! # }
//! # #[derive(Numbered)]
//! # struct Audit;
//! # impl<L> Part<L> for Audit {
//! #     type Args = ();
//! # }
//! # type Adds = HList![PartContribution<Counter, Tally, Add>];
//! # struct Q;
//! # composition!(impl for Q: Root, HList![Counter, Audit], StillClock, u8, Adds);
//! explain!(Q, Root, HList![Contributed<Tally, Q>]);
//! ```
//!
//! A need beside it that takes what a part takes exclusive overlaps it:
//!
//! ```compile_fail,E0277
//! # #![feature(impl_trait_in_assoc_type)]
//! # use nitori_driver::{
//! #     __private::calls::{Root, StillClock, Total},
//! #     capability::{Contribute, Contributed, PartContribution},
//! #     component::Part,
//! #     composition, explain,
//! #     frunk_core::HList,
//! #     id::Numbered,
//! #     need::{Mut, Ref},
//! #     structure::Share,
//! # };
//! # #[derive(Numbered)]
//! # struct Tally;
//! # struct Add;
//! # impl Contribute<Tally> for Add {
//! #     type Needs = Mut<Total>;
//! # }
//! # #[derive(Numbered)]
//! # struct Counter;
//! # impl<L> Part<L> for Counter {
//! #     type Args = ();
//! #     type Shares = HList![Share<Root, HList![Total]>];
//! # }
//! # #[derive(Numbered)]
//! # struct Audit;
//! # impl<L> Part<L> for Audit {
//! #     type Args = ();
//! # }
//! # type Adds = HList![PartContribution<Counter, Tally, Add>, PartContribution<Audit, Tally, Add>];
//! # struct Q;
//! # composition!(impl for Q: Root, HList![Counter, Audit], StillClock, u8, Adds);
//! explain!(Q, Root, HList![Contributed<Tally, Q>, Ref<Total>]);
//! ```
use core::marker::PhantomData;

use frunk_core::{
    coproduct::{CNil, Coproduct},
    hlist::{HCons, HNil, Selector},
    indices::{Here, There},
};

use super::{
    Contribute, ContributionNeeds,
    contribution::{ContributionLists, ContributionTo},
};
use crate::need::{BranchAt, Branches, Need, Plus, PlusView, Pos, View};

/// Every part's contribution to the family `F`, the parts being those of
/// the composition `Q`, lent one part at a time: [`ContributedView`].
///
/// The needs of each part are a branch of a `+`: checked within the part,
/// not against the other parts; against the other needs of the list, the
/// need takes every component a part takes, exclusive when one takes it
/// exclusive. The structure where this need is lent must have the parts of
/// `Q`.
///
/// A call of the composition `Q` taking contributions under another, `Q2`,
/// whose parts are not `Q`'s:
///
/// ```compile_fail,E0277
/// # #![feature(impl_trait_in_assoc_type)]
/// # use nitori_call::{LentAccess, call};
/// # use nitori_driver::{
/// #     __private::calls::{Root, StillClock, Total},
/// #     call::{CallFamily, CallKind, Composition, LoanNeeds},
/// #     capability::{Contribute, Contributed, Contribution},
/// #     component::Part,
/// #     composition,
/// #     frunk_core::HList,
/// #     id::Numbered,
/// #     need::Ref,
/// #     structure::{NodeKind, Share},
/// # };
/// # #[derive(Numbered)]
/// # struct Tally;
/// # struct TotalTally;
/// # impl Contribute<Tally> for TotalTally {
/// #     type Needs = HList![Ref<Total>];
/// # }
/// # #[derive(Numbered)]
/// # struct Counter;
/// # impl<L> Part<L> for Counter {
/// #     type Args = ();
/// #     type Shares = HList![Share<Root, HList![Total]>];
/// #     type Contributions = HList![Contribution<Tally, TotalTally>];
/// # }
/// # #[derive(Numbered)]
/// # struct Audit;
/// # impl<L> Part<L> for Audit {
/// #     type Args = ();
/// # }
/// impl<Q: Composition, K: NodeKind> CallKind<Q, K> for Counting {
///     type Needs = HList![Contributed<Tally, Q2>];
///     type Op = Self;
///     fn start(_: &mut K::Start) -> Self {
///         Counting::new()
///     }
/// }
/// #[call]
/// async fn counting<W: CallFamily<C = Counting>>(host: &mut impl LentAccess<Family = W>) {
///     host.with(|_| ());
/// }
/// #[derive(Numbered)]
/// struct Calls;
/// impl<L> Part<L> for Calls {
///     type Args = ();
///     type Shares = HList![Share<Root, HList![], HList![Counting]>];
/// }
/// struct Q2;
/// composition!(impl for Q2: Root, HList![Counter, Audit], StillClock, u8);
/// struct Q;
/// composition!(impl for Q: Root, HList![Counter, Calls], StillClock, u8);
/// ```
pub struct Contributed<F, Q>(PhantomData<fn() -> (F, Q)>);
impl<F: 'static, Q: ContributionNeeds<F>> Need for Contributed<F, Q> {
    type View<'t, P: Pos> = ContributedView<'t, F, Q, P::Inner>;
}

/// The needs of a part `O` of the composition `Q` for the family `F`.
pub type PartNeeds<F, Q, O> = <<O as ContributionTo<F, Q>>::Contribution as Contribute<F>>::Needs;

/// The position of the needs of the part `O`, at `I` among the parts, lent
/// from a [`ContributedView`] at `P`.
type PartPos<F, Q, O, I, P> =
    <<Q as ContributionNeeds<F>>::Needs as BranchAt<PartNeeds<F, Q, O>, I>>::At<<P as Pos>::Inner>;

/// The view of the needs of the part `O`, at `I` among the parts, lent
/// for `'b` from a [`ContributedView`] at `P`.
type PartView<'b, F, Q, O, I, P> = View<'b, PartNeeds<F, Q, O>, PartPos<F, Q, O, I, P>>;

/// The view of a [`Contributed`] lent for `'t`: one part's needs at a
/// time, `P` being the position of the `+` of the parts.
pub struct ContributedView<'t, F, Q: ContributionNeeds<F>, P: Pos> {
    // Written as the view of the `+`, which it is, so that the lending
    // builds it under a bound on the `+`.
    parts: View<'t, Plus<Q::Needs>, P>,
    family: PhantomData<fn() -> F>,
}
impl<'t, F, Q: ContributionNeeds<F>, P: Pos> ContributedView<'t, F, Q, P> {
    /// The view of the parts, each a branch of `parts`.
    pub(crate) fn new(parts: View<'t, Plus<Q::Needs>, P>) -> Self {
        Self {
            parts,
            family: PhantomData,
        }
    }
    /// Dispatch `item`, an alternative of the sum `R`, to the contribution
    /// of its part, the sum lined up with the parts by position, and lent
    /// that part's needs alone. Parts after the last alternative get
    /// nothing.
    pub fn dispatch_sum<R, A, O>(&mut self, item: R, arg: A) -> O
    where
        Q: DispatchSum<F, R, A, O>,
    {
        Q::dispatch_sum(&mut self.parts, item, arg)
    }
    /// Run every part's contribution in turn, in the order of the parts,
    /// each lent its needs alone.
    pub fn each_part<A>(&mut self, arg: &mut A)
    where
        Q: EachPart<F, A>,
    {
        Q::each_part(&mut self.parts, arg);
    }
    /// The needs of the part `O` alone, lent again from this view; `I` is
    /// inferred: `part::<O, _>()`.
    pub fn part<O, I>(&mut self) -> PartView<'_, F, Q, O, I, P>
    where
        Q: ContributionLists,
        <Q as ContributionLists>::Parts: Selector<O, I>,
        O: ContributionTo<F, Q>,
        Q::Needs: BranchAt<PartNeeds<F, Q, O>, I>,
    {
        self.parts.take::<PartNeeds<F, Q, O>, I>()
    }
}

// ---------------------------------------------------------------- the two rules

/// What the contribution `Self` to the family `F` does with `R`, its
/// part's alternative of a sum, with the argument `A`, lent its needs
/// alone at the position `P`; giving `O`.
pub trait DispatchRun<F, R, A, O>: Contribute<F> {
    /// Dispatch the item.
    fn dispatch_run<P: Pos>(needs: View<'_, Self::Needs, P>, item: R, arg: A) -> O;
}
/// A part that contributes nothing dispatches the empty sum.
impl<F, A, O> DispatchRun<F, CNil, A, O> for () {
    fn dispatch_run<P: Pos>(_: View<'_, HNil, P>, item: CNil, _: A) -> O {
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
    fn each_run<P: Pos>(_: View<'_, HNil, P>, _: &mut A) {}
}

/// The contributions of the composition `Self` to the family `F` dispatch
/// the sum `R`, lined up with the parts by position, each lent its part's
/// needs alone: what code generic over the composition bounds it with.
#[diagnostic::on_unimplemented(
    message = "the contributions of `{Self}` to `{F}` do not dispatch `{R}`",
    note = "the sum is lined up with the parts by position; the contribution of the part at each alternative implements `DispatchRun<{F}, _, {A}, {O}>` for it, and a part that contributes nothing has the alternative `CNil`"
)]
pub trait DispatchSum<F, R, A, O>: ContributionNeeds<F> {
    /// Dispatch `item` from the branches of the parts.
    #[doc(hidden)]
    fn dispatch_sum<P: Pos>(parts: &mut PlusView<'_, Self::Needs, P>, item: R, arg: A) -> O;
}
impl<F, R, A, O, Q> DispatchSum<F, R, A, O> for Q
where
    Q: ContributionNeeds<F> + ContributionLists,
    <Q as ContributionLists>::Parts:
        DispatchParts<F, Q, R, A, O, Here, <Q as ContributionNeeds<F>>::Needs>,
{
    fn dispatch_sum<P: Pos>(parts: &mut PlusView<'_, Self::Needs, P>, item: R, arg: A) -> O {
        <<Q as ContributionLists>::Parts as DispatchParts<F, Q, R, A, O, Here, Self::Needs>>::dispatch_parts(
            parts, item, arg,
        )
    }
}
/// The parts `Self`, from the branch `I` of the branches `Bs` on,
/// dispatch the sum `R`.
#[doc(hidden)]
pub trait DispatchParts<F, Q, R, A, O, I, Bs: Branches> {
    /// Dispatch `item` to the part of its alternative.
    fn dispatch_parts<P: Pos>(parts: &mut PlusView<'_, Bs, P>, item: R, arg: A) -> O;
}
/// The sum is spent: the parts left get nothing.
impl<F, Q, A, O, I, Bs: Branches, Ps> DispatchParts<F, Q, CNil, A, O, I, Bs> for Ps {
    fn dispatch_parts<P: Pos>(_: &mut PlusView<'_, Bs, P>, item: CNil, _: A) -> O {
        match item {}
    }
}
impl<F, Q, RH, RT, A, O, I, Bs, Pt, Ts> DispatchParts<F, Q, Coproduct<RH, RT>, A, O, I, Bs>
    for HCons<Pt, Ts>
where
    Bs: Branches + BranchAt<PartNeeds<F, Q, Pt>, I>,
    Pt: ContributionTo<F, Q>,
    Pt::Contribution: DispatchRun<F, RH, A, O>,
    Ts: DispatchParts<F, Q, RT, A, O, There<I>, Bs>,
{
    fn dispatch_parts<P: Pos>(
        parts: &mut PlusView<'_, Bs, P>,
        item: Coproduct<RH, RT>,
        arg: A,
    ) -> O {
        match item {
            Coproduct::Inl(head) => {
                let needs = parts.take::<PartNeeds<F, Q, Pt>, I>();
                <Pt::Contribution as DispatchRun<F, RH, A, O>>::dispatch_run::<
                    <Bs as BranchAt<PartNeeds<F, Q, Pt>, I>>::At<P::Inner>,
                >(needs, head, arg)
            }
            Coproduct::Inr(tail) => Ts::dispatch_parts(parts, tail, arg),
        }
    }
}

/// The contributions of the composition `Self` to the family `F` run in
/// turn, each lent its part's needs alone: what code generic over the
/// composition bounds it with.
#[diagnostic::on_unimplemented(
    message = "the contributions of `{Self}` to `{F}` do not run with `{A}`",
    note = "every part's contribution to `{F}` implements `EachRun<{F}, {A}>`; a part that contributes nothing runs as nothing"
)]
pub trait EachPart<F, A>: ContributionNeeds<F> {
    /// Run every part from the branches of the parts.
    #[doc(hidden)]
    fn each_part<P: Pos>(parts: &mut PlusView<'_, Self::Needs, P>, arg: &mut A);
}
impl<F, A, Q> EachPart<F, A> for Q
where
    Q: ContributionNeeds<F> + ContributionLists,
    <Q as ContributionLists>::Parts: EachParts<F, Q, A, Here, <Q as ContributionNeeds<F>>::Needs>,
{
    fn each_part<P: Pos>(parts: &mut PlusView<'_, Self::Needs, P>, arg: &mut A) {
        <<Q as ContributionLists>::Parts as EachParts<F, Q, A, Here, Self::Needs>>::each_parts(
            parts, arg,
        );
    }
}
/// The parts `Self`, from the branch `I` of the branches `Bs` on, run in
/// turn.
#[doc(hidden)]
pub trait EachParts<F, Q, A, I, Bs: Branches> {
    /// Run every part.
    fn each_parts<P: Pos>(parts: &mut PlusView<'_, Bs, P>, arg: &mut A);
}
impl<F, Q, A, I, Bs: Branches> EachParts<F, Q, A, I, Bs> for HNil {
    fn each_parts<P: Pos>(_: &mut PlusView<'_, Bs, P>, _: &mut A) {}
}
impl<F, Q, A, I, Bs, Pt, Ts> EachParts<F, Q, A, I, Bs> for HCons<Pt, Ts>
where
    Bs: Branches + BranchAt<PartNeeds<F, Q, Pt>, I>,
    Pt: ContributionTo<F, Q>,
    Pt::Contribution: EachRun<F, A>,
    Ts: EachParts<F, Q, A, There<I>, Bs>,
{
    fn each_parts<P: Pos>(parts: &mut PlusView<'_, Bs, P>, arg: &mut A) {
        {
            let needs = parts.take::<PartNeeds<F, Q, Pt>, I>();
            <Pt::Contribution as EachRun<F, A>>::each_run::<
                <Bs as BranchAt<PartNeeds<F, Q, Pt>, I>>::At<P::Inner>,
            >(needs, arg);
        }
        Ts::each_parts(parts, arg);
    }
}
