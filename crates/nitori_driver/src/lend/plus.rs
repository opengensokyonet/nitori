//! `+`: what the branches take, lent once as one union, and the handles of
//! a branch picked out of it each time the branch is taken.
//!
//! The union is a flat list of columns and node sets, each once ([`Norm`],
//! [`Dedup`]); a column some branch takes exclusive is in it exclusive, one
//! every branch only reads is in it shared. Taking a branch borrows the
//! union again: first the branch's exclusive columns, each lent again for
//! the branch, then the rest read through for its shared columns and node
//! sets ([`Pick`]).
use core::marker::PhantomData;

use frunk_core::{
    hlist::{HCons, HNil},
    indices::{Here, There},
};

use super::{
    Lend,
    check::{Check, Deep, Disjoint, Takes, TakesExclusive, Touch, Uniq},
    context::LendContext,
    line::{Inside, LineAt},
    list::{And, Append, IndexEq, Nowhere, Or, RouteEq},
    plan::{Anchored, Copied, ExCol, NodeSet, PartPlan, Plan, Rebor, Run, ShCol, Shared},
    rows::{Rows, Span},
    table::KindTab,
    tree::Ctx,
};
use crate::{
    id::{False, NumberEq, Numbered, True},
    need::{Branches, Plus, PlusView, Pos},
};

// ------------------------------------------------------------------ the union

/// A plan as the flat list of what it takes.
pub trait Norm {
    /// The flat list.
    type Out;
}
impl Norm for () {
    type Out = HNil;
}
impl<A: Norm, B: Norm> Norm for (A, B)
where
    A::Out: Append<B::Out>,
{
    type Out = <A::Out as Append<B::Out>>::Out;
}
impl Norm for HNil {
    type Out = HNil;
}
impl<A: Norm, B: Norm> Norm for HCons<A, B>
where
    A::Out: Append<B::Out>,
{
    type Out = <A::Out as Append<B::Out>>::Out;
}
impl<Rt, J, F, X> Norm for ExCol<Rt, J, F, X> {
    type Out = HCons<ExCol<Rt, J, F, X>, HNil>;
}
impl<Rt, J, F, X> Norm for ShCol<Rt, J, F, X> {
    type Out = HCons<ShCol<Rt, J, F, X>, HNil>;
}
impl<Rt, F, A> Norm for NodeSet<Rt, F, A> {
    type Out = HCons<NodeSet<Rt, F, A>, HNil>;
}
impl<A, P: Norm> Norm for Anchored<A, P> {
    type Out = P::Out;
}

/// Whether two items of a flat plan are the same column, exclusive or
/// shared, or the same node set.
pub trait SameItem<B> {
    /// [`True`] or [`False`].
    type Out;
}
/// Whether two columns are the same: of the kind at one route, at one
/// position of its components.
pub type SameCol<R1, J1, R2, J2> = <<R1 as RouteEq<R2>>::Out as And<<J1 as IndexEq<J2>>::Out>>::Out;
macro_rules! same_col {
    ($($a:ident $b:ident;)*) => {$(
        impl<R1: RouteEq<R2>, J1: IndexEq<J2>, F1, X1, R2, J2, F2, X2> SameItem<$b<R2, J2, F2, X2>>
            for $a<R1, J1, F1, X1>
        where
            R1::Out: And<J1::Out>,
        {
            type Out = SameCol<R1, J1, R2, J2>;
        }
    )*};
}
same_col! {
    ExCol ExCol;
    ExCol ShCol;
    ShCol ExCol;
    ShCol ShCol;
}
impl<R1, J1, F1, X1, R2, F2, A2> SameItem<NodeSet<R2, F2, A2>> for ExCol<R1, J1, F1, X1> {
    type Out = False;
}
impl<R1, F1, A1, R2, J2, F2, X2> SameItem<ExCol<R2, J2, F2, X2>> for NodeSet<R1, F1, A1> {
    type Out = False;
}
impl<R1, J1, F1, X1, R2, F2, A2> SameItem<NodeSet<R2, F2, A2>> for ShCol<R1, J1, F1, X1> {
    type Out = False;
}
impl<R1, F1, A1, R2, J2, F2, X2> SameItem<ShCol<R2, J2, F2, X2>> for NodeSet<R1, F1, A1> {
    type Out = False;
}
/// Node sets are the same when they are of one kind below one anchor.
impl<R1: RouteEq<R2>, F1, A1: RouteEq<A2>, R2, F2, A2> SameItem<NodeSet<R2, F2, A2>>
    for NodeSet<R1, F1, A1>
where
    R1::Out: And<A1::Out>,
{
    type Out = <R1::Out as And<A1::Out>>::Out;
}

/// One item of a flat plan for two that are the same: a column exclusive
/// when either is.
pub trait Merge<B> {
    /// The item.
    type Out;
}
impl<Rt, J, F, X, B> Merge<B> for ExCol<Rt, J, F, X> {
    type Out = Self;
}
impl<Rt, J, F, X, Rt2, J2, F2, X2> Merge<ExCol<Rt2, J2, F2, X2>> for ShCol<Rt, J, F, X> {
    type Out = ExCol<Rt2, J2, F2, X2>;
}
impl<Rt, J, F, X, Rt2, J2, F2, X2> Merge<ShCol<Rt2, J2, F2, X2>> for ShCol<Rt, J, F, X> {
    type Out = Self;
}
impl<Rt, F, A, B> Merge<B> for NodeSet<Rt, F, A> {
    type Out = Self;
}

/// A flat plan with every item once, merged ([`Merge`]) where it was
/// more than once.
pub trait Dedup {
    /// The plan.
    type Out;
}
impl Dedup for HNil {
    type Out = HNil;
}
impl<H: AddTo<T::Out>, T: Dedup> Dedup for HCons<H, T> {
    type Out = H::Out;
}
/// An item of a flat plan, or a [`Block`] of them, put into the flat
/// plan `Acc` with every item once.
pub trait AddTo<Acc> {
    /// The plan.
    type Out;
}
/// An item is put in by [`Insert`].
macro_rules! union_item {
    ($([$($g:ident),*] $item:ty;)*) => {$(
        impl<Acc: $crate::lend::plus::Insert<$item>, $($g),*> $crate::lend::plus::AddTo<Acc> for $item {
            type Out = <Acc as $crate::lend::plus::Insert<$item>>::Out;
        }
    )*};
}
pub(super) use union_item;
union_item! {
    [Rt, J, F, X] ExCol<Rt, J, F, X>;
    [Rt, J, F, X] ShCol<Rt, J, F, X>;
    [Rt, F, A] NodeSet<Rt, F, A>;
}
/// The union of a `+` inside a branch of another: its items, each once
/// already.
pub struct Block<U>(PhantomData<fn() -> U>);
/// The items of a block are merged with those of `Acc` only: they are not
/// compared with one another.
impl<L: InsertAll<Acc>, Acc> AddTo<Acc> for Block<L>
where
    L::Acc: Append<L::New>,
{
    type Out = <L::Acc as Append<L::New>>::Out;
}
/// The items `Self`, each once, put into the flat plan `Acc`, each once:
/// `Acc` with the same items merged, and the items `Acc` lacks.
pub trait InsertAll<Acc> {
    /// `Acc`, merged.
    type Acc;
    /// The items `Acc` lacks.
    type New;
}
impl<Acc> InsertAll<Acc> for HNil {
    type Acc = Acc;
    type New = HNil;
}
impl<H, T: InsertAll<Acc>, Acc> InsertAll<Acc> for HCons<H, T>
where
    T::Acc: MergeItem<H>,
    <T::Acc as MergeItem<H>>::Found: KeepNew<H, T::New>,
{
    type Acc = <T::Acc as MergeItem<H>>::Out;
    type New = <<T::Acc as MergeItem<H>>::Found as KeepNew<H, T::New>>::Out;
}
/// The flat plan `Self` with `X` merged into the same item, and whether
/// there was one.
pub trait MergeItem<X> {
    /// [`True`] or [`False`].
    type Found;
    /// The plan.
    type Out;
}
impl<X> MergeItem<X> for HNil {
    type Found = False;
    type Out = HNil;
}
impl<X: SameItem<H>, H, T> MergeItem<X> for HCons<H, T>
where
    X::Out: MergeItemAt<X, H, T>,
{
    type Found = <X::Out as MergeItemAt<X, H, T>>::Found;
    type Out = <X::Out as MergeItemAt<X, H, T>>::Out;
}
/// [`MergeItem`] at the item `H` before `T`, by whether `X` is the
/// same item as `H`.
pub trait MergeItemAt<X, H, T> {
    /// [`True`] or [`False`].
    type Found;
    /// The plan.
    type Out;
}
impl<X: Merge<H>, H, T> MergeItemAt<X, H, T> for True {
    type Found = True;
    type Out = HCons<X::Out, T>;
}
impl<X, H, T: MergeItem<X>> MergeItemAt<X, H, T> for False {
    type Found = T::Found;
    type Out = HCons<H, T::Out>;
}
/// A flat plan with every item once, with the item `X` put in: merged
/// with the same item, or added at the end.
pub trait Insert<X> {
    /// The plan.
    type Out;
}
impl<X> Insert<X> for HNil {
    type Out = HCons<X, HNil>;
}
impl<X: SameItem<H>, H, T> Insert<X> for HCons<H, T>
where
    X::Out: InsertAt<X, H, T>,
{
    type Out = <X::Out as InsertAt<X, H, T>>::Out;
}
/// [`Insert`] at the item `H` before `T`, by whether `X` is the same
/// item as `H`.
pub trait InsertAt<X, H, T> {
    /// The plan.
    type Out;
}
impl<X: Merge<H>, H, T> InsertAt<X, H, T> for True {
    type Out = HCons<X::Out, T>;
}
impl<X, H, T: Insert<X>> InsertAt<X, H, T> for False {
    type Out = HCons<H, T::Out>;
}

/// The position of the item `X` in a flat plan.
pub trait IndexOf<X> {
    /// [`Here`], [`There`] or, missing, [`Nowhere`].
    type I;
}
impl<X> IndexOf<X> for HNil {
    type I = Nowhere;
}
impl<X, H: SameItem<X>, T> IndexOf<X> for HCons<H, T>
where
    H::Out: IndexAfter<X, T>,
{
    type I = <H::Out as IndexAfter<X, T>>::I;
}
/// [`IndexOf`] at the item before `T`, by whether it is `X`: the rest
/// of the list is searched only when it is not.
pub trait IndexAfter<X, T> {
    /// [`Here`], [`There`] or, missing, [`Nowhere`].
    type I;
}
impl<X, T> IndexAfter<X, T> for True {
    type I = Here;
}
impl<X, T: IndexOf<X>> IndexAfter<X, T> for False {
    type I = There<T::I>;
}

// ------------------------------------------------------------------ lending the union again

/// An item of the union, lent again for `'b` from handles lent for `'c`.
pub trait Item: Plan {
    /// The item, exclusive, until a branch takes it.
    type Slot<'b, 'c>
    where
        'c: 'b;
    /// What is left of it, read through.
    type Seen<'b, 'c>: Copy
    where
        'c: 'b;
    /// The item, from its handles.
    fn slot<'b, 'c: 'b>(hs: &'b mut Self::Hs<'c>) -> Self::Slot<'b, 'c>;
    /// What is left of the item.
    fn seen<'b, 'c: 'b>(slot: Self::Slot<'b, 'c>) -> Self::Seen<'b, 'c>;
}
impl<Rt: 'static, J: 'static, F: 'static, X: 'static> Item for ExCol<Rt, J, F, X> {
    type Slot<'b, 'c>
        = Option<&'b mut Rows<(F, &'c mut X, Span)>>
    where
        'c: 'b;
    type Seen<'b, 'c>
        = Option<&'b [(F, &'c mut X, Span)]>
    where
        'c: 'b;
    fn slot<'b, 'c: 'b>(hs: &'b mut Rows<(F, &'c mut X, Span)>) -> Self::Slot<'b, 'c> {
        Some(hs)
    }
    fn seen<'b, 'c: 'b>(slot: Self::Slot<'b, 'c>) -> Self::Seen<'b, 'c> {
        slot.map(|v| &v[..])
    }
}
impl<Rt: 'static, F: 'static, A: 'static> Item for NodeSet<Rt, F, A> {
    type Slot<'b, 'c>
        = &'b [(&'c F, Span)]
    where
        'c: 'b;
    type Seen<'b, 'c>
        = &'b [(&'c F, Span)]
    where
        'c: 'b;
    fn slot<'b, 'c: 'b>(hs: &'b mut &'c [(&'c F, Span)]) -> &'b [(&'c F, Span)] {
        hs
    }
    fn seen<'b, 'c: 'b>(slot: &'b [(&'c F, Span)]) -> &'b [(&'c F, Span)] {
        slot
    }
}

impl<Rt: 'static, J: 'static, F: 'static, X: 'static> Item for ShCol<Rt, J, F, X> {
    type Slot<'b, 'c>
        = Shared<'b, F, X>
    where
        'c: 'b;
    type Seen<'b, 'c>
        = Shared<'b, F, X>
    where
        'c: 'b;
    fn slot<'b, 'c: 'b>(hs: &'b mut Shared<'c, F, X>) -> Shared<'b, F, X> {
        *hs
    }
    fn seen<'b, 'c: 'b>(slot: Shared<'b, F, X>) -> Shared<'b, F, X> {
        slot
    }
}

/// The union, lent again item by item.
pub trait Union: Plan {
    /// Every item, exclusive, until a branch takes it.
    type Slots<'b, 'c>
    where
        'c: 'b;
    /// What is left, read through.
    type Seen<'b, 'c>: Copy
    where
        'c: 'b;
    /// Every item, from the handles.
    fn slots<'b, 'c: 'b>(hs: &'b mut Self::Hs<'c>) -> Self::Slots<'b, 'c>;
    /// What is left.
    fn seen<'b, 'c: 'b>(slots: Self::Slots<'b, 'c>) -> Self::Seen<'b, 'c>;
}
impl Union for HNil {
    type Slots<'b, 'c>
        = HNil
    where
        'c: 'b;
    type Seen<'b, 'c>
        = HNil
    where
        'c: 'b;
    fn slots<'b, 'c: 'b>(_: &'b mut HNil) -> HNil {
        HNil
    }
    fn seen<'b, 'c: 'b>(_: HNil) -> HNil {
        HNil
    }
}
impl<H: Item, T: Union> Union for HCons<H, T> {
    type Slots<'b, 'c>
        = HCons<H::Slot<'b, 'c>, T::Slots<'b, 'c>>
    where
        'c: 'b;
    type Seen<'b, 'c>
        = HCons<H::Seen<'b, 'c>, T::Seen<'b, 'c>>
    where
        'c: 'b;
    fn slots<'b, 'c: 'b>(hs: &'b mut Self::Hs<'c>) -> Self::Slots<'b, 'c> {
        HCons {
            head: H::slot(&mut hs.head),
            tail: T::slots(&mut hs.tail),
        }
    }
    fn seen<'b, 'c: 'b>(slots: Self::Slots<'b, 'c>) -> Self::Seen<'b, 'c> {
        HCons {
            head: H::seen(slots.head),
            tail: T::seen(slots.tail),
        }
    }
}

/// The column of the components `X` of nodes with full keys `F` is in the
/// union at `I`.
pub trait ColAt<I, F, X>: Union {
    /// The column, exclusive, taken out of the slots.
    fn ex<'b, 'c: 'b>(slots: &mut Self::Slots<'b, 'c>) -> &'b mut Rows<(F, &'c mut X, Span)>;
}
impl<Rt: 'static, J: 'static, F: Clone + 'static, X: 'static, T: Union> ColAt<Here, F, X>
    for HCons<ExCol<Rt, J, F, X>, T>
{
    fn ex<'b, 'c: 'b>(slots: &mut Self::Slots<'b, 'c>) -> &'b mut Rows<(F, &'c mut X, Span)> {
        // Invariant: a branch's needs were checked not to overlap, so it
        // takes a column exclusive once.
        slots
            .head
            .take()
            .expect("a branch takes a column exclusive once")
    }
}
impl<H: Item, T: ColAt<I, F, X>, I, F, X> ColAt<There<I>, F, X> for HCons<H, T> {
    fn ex<'b, 'c: 'b>(slots: &mut Self::Slots<'b, 'c>) -> &'b mut Rows<(F, &'c mut X, Span)> {
        T::ex(&mut slots.tail)
    }
}

/// The column of the components `X` of nodes with full keys `F` is in the
/// union at `I`, exclusive or shared, and is read there.
pub trait ReadAt<I, F, X>: Union {
    /// The column, read through.
    fn read<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> Shared<'b, F, X>;
}
impl<Rt: 'static, J: 'static, F: 'static, X: 'static, T: Union> ReadAt<Here, F, X>
    for HCons<ExCol<Rt, J, F, X>, T>
{
    fn read<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> Shared<'b, F, X> {
        // Invariant: a branch's needs were checked not to overlap, so a
        // branch does not take a column both exclusive and shared.
        Shared::Held(
            seen.head
                .expect("a branch does not take a column both exclusive and shared"),
        )
    }
}
impl<Rt: 'static, J: 'static, F: 'static, X: 'static, T: Union> ReadAt<Here, F, X>
    for HCons<ShCol<Rt, J, F, X>, T>
{
    fn read<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> Shared<'b, F, X> {
        seen.head
    }
}
impl<H: Item, T: ReadAt<I, F, X>, I, F, X> ReadAt<There<I>, F, X> for HCons<H, T> {
    fn read<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> Shared<'b, F, X> {
        T::read(seen.tail)
    }
}

/// The full keys of the nodes of one kind, `F`, are in the union at `I`.
pub trait SetAt<I, F>: Union {
    /// The full keys.
    fn set<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> &'b [(&'c F, Span)];
}
impl<Rt: 'static, F: 'static, A: 'static, T: Union> SetAt<Here, F> for HCons<NodeSet<Rt, F, A>, T> {
    fn set<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> &'b [(&'c F, Span)] {
        seen.head
    }
}
impl<H: Item, T: SetAt<I, F>, I, F> SetAt<There<I>, F> for HCons<H, T> {
    fn set<'b, 'c: 'b>(seen: Self::Seen<'b, 'c>) -> &'b [(&'c F, Span)] {
        T::set(seen.tail)
    }
}

/// A branch's plan, its handles picked out of the union `U`.
pub trait Pick<U: Union>: Plan {
    /// What the first pass takes.
    type Ex<'b>;
    /// The first pass: the exclusive columns, taken out of the slots.
    fn ex<'b, 'c: 'b>(slots: &mut U::Slots<'b, 'c>) -> Self::Ex<'b>;
    /// The handles, with what is left read through.
    fn pick<'b, 'c: 'b>(ex: Self::Ex<'b>, seen: U::Seen<'b, 'c>) -> Self::Hs<'b>;
}
impl<U: Union> Pick<U> for () {
    type Ex<'b> = ();
    fn ex<'b, 'c: 'b>(_: &mut U::Slots<'b, 'c>) {}
    fn pick<'b, 'c: 'b>(_: (), _: U::Seen<'b, 'c>) {}
}
impl<U: Union, A: Pick<U>, B: Pick<U>> Pick<U> for (A, B) {
    type Ex<'b> = (A::Ex<'b>, B::Ex<'b>);
    fn ex<'b, 'c: 'b>(slots: &mut U::Slots<'b, 'c>) -> Self::Ex<'b> {
        let a = A::ex(slots);
        (a, B::ex(slots))
    }
    fn pick<'b, 'c: 'b>((a, b): Self::Ex<'b>, seen: U::Seen<'b, 'c>) -> Self::Hs<'b> {
        (A::pick(a, seen), B::pick(b, seen))
    }
}
impl<U: Union> Pick<U> for HNil {
    type Ex<'b> = HNil;
    fn ex<'b, 'c: 'b>(_: &mut U::Slots<'b, 'c>) -> HNil {
        HNil
    }
    fn pick<'b, 'c: 'b>(_: HNil, _: U::Seen<'b, 'c>) -> HNil {
        HNil
    }
}
impl<U: Union, A: Pick<U>, B: Pick<U>> Pick<U> for HCons<A, B> {
    type Ex<'b> = HCons<A::Ex<'b>, B::Ex<'b>>;
    fn ex<'b, 'c: 'b>(slots: &mut U::Slots<'b, 'c>) -> Self::Ex<'b> {
        let head = A::ex(slots);
        HCons {
            head,
            tail: B::ex(slots),
        }
    }
    fn pick<'b, 'c: 'b>(ex: Self::Ex<'b>, seen: U::Seen<'b, 'c>) -> Self::Hs<'b> {
        HCons {
            head: A::pick(ex.head, seen),
            tail: B::pick(ex.tail, seen),
        }
    }
}
impl<U, Rt: 'static, J: 'static, F: Clone + 'static, X: 'static> Pick<U> for ExCol<Rt, J, F, X>
where
    U: IndexOf<ExCol<Rt, J, F, X>> + ColAt<<U as IndexOf<ExCol<Rt, J, F, X>>>::I, F, X>,
{
    type Ex<'b> = Rows<(F, &'b mut X, Span)>;
    fn ex<'b, 'c: 'b>(slots: &mut U::Slots<'b, 'c>) -> Rows<(F, &'b mut X, Span)> {
        <U as ColAt<_, F, X>>::ex(slots)
            .iter_mut()
            .map(|(f, x, s)| (f.clone(), &mut **x, *s))
            .collect()
    }
    fn pick<'b, 'c: 'b>(
        ex: Rows<(F, &'b mut X, Span)>,
        _: U::Seen<'b, 'c>,
    ) -> Rows<(F, &'b mut X, Span)> {
        ex
    }
}
impl<U, Rt: 'static, J: 'static, F: Clone + 'static, X: 'static> Pick<U> for ShCol<Rt, J, F, X>
where
    U: IndexOf<ShCol<Rt, J, F, X>> + ReadAt<<U as IndexOf<ShCol<Rt, J, F, X>>>::I, F, X>,
{
    type Ex<'b> = ();
    fn ex<'b, 'c: 'b>(_: &mut U::Slots<'b, 'c>) {}
    fn pick<'b, 'c: 'b>(_: (), seen: U::Seen<'b, 'c>) -> Shared<'b, F, X> {
        <U as ReadAt<_, F, X>>::read(seen)
    }
}
impl<U, Rt: 'static, F: 'static, A: 'static> Pick<U> for NodeSet<Rt, F, A>
where
    U: IndexOf<NodeSet<Rt, F, A>> + SetAt<<U as IndexOf<NodeSet<Rt, F, A>>>::I, F>,
{
    type Ex<'b> = ();
    fn ex<'b, 'c: 'b>(_: &mut U::Slots<'b, 'c>) {}
    fn pick<'b, 'c: 'b>(_: (), seen: U::Seen<'b, 'c>) -> &'b [(&'b F, Span)] {
        <U as SetAt<_, F>>::set(seen)
    }
}

impl<U: Union, A: 'static, P: Pick<U>> Pick<U> for Anchored<A, P> {
    type Ex<'b> = P::Ex<'b>;
    fn ex<'b, 'c: 'b>(slots: &mut U::Slots<'b, 'c>) -> Self::Ex<'b> {
        P::ex(slots)
    }
    fn pick<'b, 'c: 'b>(ex: Self::Ex<'b>, seen: U::Seen<'b, 'c>) -> Self::Hs<'b> {
        P::pick(ex, seen)
    }
}

// ------------------------------------------------------------------ the need

/// The position of a `Plus`: its branches' positions `Ps`, the union `U`,
/// and the lend point's full key `F`.
pub struct PlusPos<Ps, U, F>(PhantomData<fn() -> (Ps, U, F)>);
impl<Ps: Pos, U: Plan, F: 'static> Pos for PlusPos<Ps, U, F> {
    type Inner = Ps;
    type Held<'t> = PlusHeld<'t, U, F>;
}

/// What the view of a `Plus` holds: the handles of the union, lent for
/// `'t`, and the lend point's full key.
pub struct PlusHeld<'t, U: Plan, F> {
    hs: U::Hs<'t>,
    at: F,
}
impl<'t, U: Plan, F> PlusHeld<'t, U, F> {
    /// What holds the handles `hs` of the union, lent at `at`.
    pub(super) fn new(hs: U::Hs<'t>, at: F) -> Self {
        Self { hs, at }
    }
}

/// The view of the branch `B`, at the position `PB`, from what a `Plus`
/// lent at `C` holds.
pub(super) fn branch<'t, 'b, C: Ctx, B: Lend<C, PB>, PB: Pos, U: Union>(
    held: &'b mut PlusHeld<'t, U, C::Fk>,
) -> B::View<'b, PB>
where
    B::Cols: Pick<U>,
{
    let PlusHeld { hs, at } = held;
    let mut slots = U::slots(hs);
    let ex = <B::Cols as Pick<U>>::ex(&mut slots);
    let hs = <B::Cols as Pick<U>>::pick(ex, U::seen(slots));
    B::build(hs, at)
}

/// What the branches `Self`, at the positions `Ps`, take at `C`: their
/// plans as one flat list.
pub trait CatCols<C, Ps> {
    /// The flat list, with repeats.
    type Cat;
}
impl<C> CatCols<C, HNil> for HNil {
    type Cat = HNil;
}
impl<C: Ctx, B, T, PB: Pos, PT> CatCols<C, HCons<PB, PT>> for HCons<B, T>
where
    B: Lend<C, PB>,
    B::Cols: Norm,
    T: CatCols<C, PT>,
    <B::Cols as Norm>::Out: Append<T::Cat>,
{
    type Cat = <<B::Cols as Norm>::Out as Append<T::Cat>>::Out;
}

/// The functions that make the branches' views from the union `U`.
pub trait MakeFns<C: Ctx, Ps: Pos, U: Union>: Branches {
    /// One function per branch.
    fn fns<'t>() -> Self::Fns<PlusHeld<'t, U, C::Fk>, Ps>;
}
impl<C: Ctx, U: Union> MakeFns<C, HNil, U> for HNil {
    fn fns<'t>() -> Self::Fns<PlusHeld<'t, U, C::Fk>, HNil> {
        HNil
    }
}
impl<C: Ctx, U: Union, B, T, PB: Pos, PT: Pos> MakeFns<C, HCons<PB, PT>, U> for HCons<B, T>
where
    B: Lend<C, PB>,
    B::Cols: Pick<U>,
    T: MakeFns<C, PT, U>,
{
    fn fns<'t>() -> Self::Fns<PlusHeld<'t, U, C::Fk>, HCons<PB, PT>> {
        HCons {
            head: branch::<C, B, PB, U>,
            tail: T::fns(),
        }
    }
}

impl<C, Bs, Ps: Pos, U, F> Lend<C, PlusPos<Ps, U, F>> for Plus<Bs>
where
    C: Ctx<Fk = F>,
    F: Clone + PartialEq + 'static,
    Bs: CatCols<C, Ps> + MakeFns<C, Ps, U>,
    <Bs as CatCols<C, Ps>>::Cat: Dedup<Out = U>,
    U: Union,
{
    type Cols = Whole<U>;
    fn build<'a>(hs: U::Hs<'a>, at: &F) -> PlusView<'a, Bs, PlusPos<Ps, U, F>>
    where
        Self: 'a,
    {
        PlusView::new(
            PlusHeld { hs, at: at.clone() },
            <Bs as MakeFns<C, Ps, U>>::fns(),
        )
    }
}

/// The union `U` of a `+` as the plan of the `+`: its items no longer say
/// which anchor they are below, so it is taken with only the root on the
/// route ([`LineAt`]), every other row of each table its items take.
pub struct Whole<U>(PhantomData<fn() -> U>);
impl<U: Plan> Plan for Whole<U> {
    type Hs<'a> = U::Hs<'a>;
}
impl<R: KindTab<Pt, HNil>, Pt: 'static, X: LendContext, U: Run<R, Pt, X>> Run<R, Pt, X>
    for Whole<U>
{
    type Ex<'a> = U::Ex<'a>;
    type Store<'b> = U::Store<'b>;
    fn mark(tab: &mut R::Table<'_>) {
        U::mark(tab);
    }
    fn take<'a, Ln: LineAt>(tab: &mut R::Table<'a>, cx: &mut X::Row<'a>) -> Self::Ex<'a>
    where
        Self: 'a,
    {
        U::take::<Inside<Ln, HNil>>(tab, cx)
    }
    fn gather<'a: 'b, 'b, Ln: LineAt>(tab: &'b R::Table<'a>) -> Self::Store<'b>
    where
        Self: 'a,
    {
        U::gather::<Inside<Ln, HNil>>(tab)
    }
    fn handles<'a: 'c, 'b: 'c, 'c>(ex: Self::Ex<'a>, store: &'c Self::Store<'b>) -> Self::Hs<'c>
    where
        Self: 'a,
    {
        U::handles(ex, store)
    }
}
impl<MRt, U: PartPlan<MRt>> PartPlan<MRt> for Whole<U> {
    type Left<'a>
        = U::Left<'a>
    where
        Self: 'a;
    fn left<'a>(hs: U::Hs<'a>) -> Self::Left<'a>
    where
        Self: 'a,
    {
        U::left(hs)
    }
    fn part<'a>(left: &mut Self::Left<'a>, member: Span) -> U::Hs<'a>
    where
        Self: 'a,
    {
        U::part(left, member)
    }
}
impl<MRt, U: Rebor<MRt>> Rebor<MRt> for Whole<U> {
    fn rebor<'b, 'c: 'b>(hs: &'b mut U::Hs<'c>, member: Span) -> U::Hs<'b> {
        U::rebor(hs, member)
    }
    fn rebor_all<'b, 'c: 'b>(hs: &'b mut U::Hs<'c>) -> U::Hs<'b> {
        U::rebor_all(hs)
    }
}
impl<U: Copied> Copied for Whole<U> {
    fn copied<'b, 'c: 'b>(hs: &'b U::Hs<'c>) -> U::Hs<'c> {
        U::copied(hs)
    }
    fn shortened<'b, 'c: 'b>(hs: &'b U::Hs<'c>) -> U::Hs<'b> {
        U::shortened(hs)
    }
}
impl<U> Norm for Whole<U> {
    type Out = HCons<Block<U>, HNil>;
}
impl<V: Union, U: Pick<V>> Pick<V> for Whole<U> {
    type Ex<'b> = U::Ex<'b>;
    fn ex<'b, 'c: 'b>(slots: &mut V::Slots<'b, 'c>) -> Self::Ex<'b> {
        U::ex(slots)
    }
    fn pick<'b, 'c: 'b>(ex: Self::Ex<'b>, seen: V::Seen<'b, 'c>) -> U::Hs<'b> {
        U::pick(ex, seen)
    }
}

// ------------------------------------------------------------------ checks

/// The checks of each branch.
pub trait CheckBranches<C, Ps> {}
impl<C> CheckBranches<C, HNil> for HNil {}
impl<C, B: Check<C, PB>, T: CheckBranches<C, PT>, PB, PT> CheckBranches<C, HCons<PB, PT>>
    for HCons<B, T>
{
}
/// No two needs of one branch overlap.
pub trait DisjointBranches<C, Ps> {}
impl<C> DisjointBranches<C, HNil> for HNil {}
impl<C, B, T, PB, PT> DisjointBranches<C, HCons<PB, PT>> for HCons<B, T>
where
    B: Takes<C, PB>,
    B::Touches: Disjoint,
    T: DisjointBranches<C, PT>,
{
}
impl<C: Ctx, Bs, Ps, U, F> Check<C, PlusPos<Ps, U, F>> for Plus<Bs>
where
    Bs: CheckBranches<C, Ps>,
    Bs: DisjointBranches<C, Ps>,
{
}

impl<Bs: TakesExclusive> TakesExclusive for Plus<Bs> {
    type Out = Bs::Out;
}

/// What the branches take, one after another.
pub trait TakesBranches<C, Ps> {
    /// The takings, with repeats.
    type Touches;
}
impl<C> TakesBranches<C, HNil> for HNil {
    type Touches = HNil;
}
impl<C, B: Takes<C, PB>, T: TakesBranches<C, PT>, PB, PT> TakesBranches<C, HCons<PB, PT>>
    for HCons<B, T>
where
    B::Touches: Append<T::Touches>,
{
    type Touches = <B::Touches as Append<T::Touches>>::Out;
}
impl<C, Bs, Ps, U, F> Takes<C, PlusPos<Ps, U, F>> for Plus<Bs>
where
    Bs: TakesBranches<C, Ps>,
    Bs::Touches: OneEach,
{
    type Touches = <Bs::Touches as OneEach>::Out;
}

/// Whether two takings are of the same thing: one component of one kind.
pub trait SameTaking<B> {
    /// [`True`] or [`False`].
    type Out;
}
impl<R1, X1: Numbered, E1, R2, X2: Numbered, E2> SameTaking<Touch<R2, X2, E2>> for Touch<R1, X1, E1>
where
    R1: RouteEq<R2>,
    X1::Number: NumberEq<X2::Number>,
    R1::Out: And<<X1::Number as NumberEq<X2::Number>>::Out>,
{
    type Out = <R1::Out as And<<X1::Number as NumberEq<X2::Number>>::Out>>::Out;
}
impl<R1, X1, E1, I, Sd, W> SameTaking<Deep<I, Sd, W>> for Touch<R1, X1, E1> {
    type Out = False;
}
impl<I, Sd, W, B> SameTaking<B> for Deep<I, Sd, W> {
    type Out = False;
}

/// One taking for two of the same thing: exclusive when either is.
pub trait MergeTaking<B> {
    /// The taking.
    type Out;
}
impl<R, X, E1: Or<E2>, R2, X2, E2> MergeTaking<Touch<R2, X2, E2>> for Touch<R, X, E1> {
    type Out = Touch<R, X, E1::Out>;
}

/// A list of takings with one taking of each thing, exclusive when any of
/// its takings is. What is taken exclusive up the chain ([`Deep`]) is not
/// merged: it is kept apart, after the takings, so that the takings are
/// compared only with one another.
pub trait OneEach {
    /// The takings.
    type Out;
}
impl<L: SplitDeep> OneEach for L
where
    L::Touches: OneEachTouch,
{
    type Out = HCons<Uniq<<L::Touches as OneEachTouch>::Out>, L::Deeps>;
}
/// A list of takings as its [`Touch`]es and its [`Deep`]s, each in order.
pub trait SplitDeep {
    /// The `Touch`es.
    type Touches;
    /// The `Deep`s.
    type Deeps;
}
impl SplitDeep for HNil {
    type Touches = HNil;
    type Deeps = HNil;
}
impl<R, X, E, T: SplitDeep> SplitDeep for HCons<Touch<R, X, E>, T> {
    type Touches = HCons<Touch<R, X, E>, T::Touches>;
    type Deeps = T::Deeps;
}
impl<I, Sd, W, T: SplitDeep> SplitDeep for HCons<Deep<I, Sd, W>, T> {
    type Touches = T::Touches;
    type Deeps = HCons<Deep<I, Sd, W>, T::Deeps>;
}
impl<L, T: SplitDeep> SplitDeep for HCons<Uniq<L>, T> {
    type Touches = HCons<Uniq<L>, T::Touches>;
    type Deeps = T::Deeps;
}
/// A list of [`Touch`]es with one of each thing, exclusive when any of
/// its takings is.
pub trait OneEachTouch {
    /// The takings.
    type Out;
}
impl OneEachTouch for HNil {
    type Out = HNil;
}
impl<R, X, E, T: OneEachTouch> OneEachTouch for HCons<Touch<R, X, E>, T>
where
    T::Out: AddTaking<Touch<R, X, E>>,
{
    type Out = <T::Out as AddTaking<Touch<R, X, E>>>::Out;
}
/// The takings of a [`Uniq`] are merged with the others only: they are
/// not compared with one another.
impl<L, T: OneEachTouch> OneEachTouch for HCons<Uniq<L>, T>
where
    L: MergeUniq<T::Out>,
    <L as MergeUniq<T::Out>>::Acc: Append<<L as MergeUniq<T::Out>>::New>,
{
    type Out = <<L as MergeUniq<T::Out>>::Acc as Append<<L as MergeUniq<T::Out>>::New>>::Out;
}
/// The takings `Self`, one of each thing, merged into `Acc`: `Acc` with
/// those of the same things merged, and those of other things.
pub trait MergeUniq<Acc> {
    /// `Acc`, merged.
    type Acc;
    /// The takings of things `Acc` lacks.
    type New;
}
impl<Acc> MergeUniq<Acc> for HNil {
    type Acc = Acc;
    type New = HNil;
}
impl<H, T: MergeUniq<Acc>, Acc> MergeUniq<Acc> for HCons<H, T>
where
    T::Acc: FindMerge<H>,
    <T::Acc as FindMerge<H>>::Found: KeepNew<H, T::New>,
{
    type Acc = <T::Acc as FindMerge<H>>::Out;
    type New = <<T::Acc as FindMerge<H>>::Found as KeepNew<H, T::New>>::Out;
}
/// The taking `H` among the new ones `N` unless `Self` says it was
/// merged.
pub trait KeepNew<H, N> {
    /// The new ones.
    type Out;
}
impl<H, N> KeepNew<H, N> for True {
    type Out = N;
}
impl<H, N> KeepNew<H, N> for False {
    type Out = HCons<H, N>;
}
/// The list `Self` with `X` merged into the taking of the same thing,
/// and whether there was one.
pub trait FindMerge<X> {
    /// [`True`] or [`False`].
    type Found;
    /// The list.
    type Out;
}
impl<X> FindMerge<X> for HNil {
    type Found = False;
    type Out = HNil;
}
impl<X: SameTaking<H>, H, T> FindMerge<X> for HCons<H, T>
where
    X::Out: FindMergeAt<X, H, T>,
{
    type Found = <X::Out as FindMergeAt<X, H, T>>::Found;
    type Out = <X::Out as FindMergeAt<X, H, T>>::Out;
}
/// [`FindMerge`] at the taking `H` before `T`, by whether `X` is of
/// the same thing as `H`.
pub trait FindMergeAt<X, H, T> {
    /// [`True`] or [`False`].
    type Found;
    /// The list.
    type Out;
}
impl<X: MergeTaking<H>, H, T> FindMergeAt<X, H, T> for True {
    type Found = True;
    type Out = HCons<X::Out, T>;
}
impl<X, H, T: FindMerge<X>> FindMergeAt<X, H, T> for False {
    type Found = T::Found;
    type Out = HCons<H, T::Out>;
}
/// A list of takings with one taking of each thing, with `X` put in:
/// merged with the taking of the same thing, or added at the end.
pub trait AddTaking<X> {
    /// The takings.
    type Out;
}
impl<X> AddTaking<X> for HNil {
    type Out = HCons<X, HNil>;
}
impl<X: SameTaking<H>, H, T> AddTaking<X> for HCons<H, T>
where
    X::Out: AddTakingAt<X, H, T>,
{
    type Out = <X::Out as AddTakingAt<X, H, T>>::Out;
}
/// [`AddTaking`] at the taking `H` before `T`, by whether `X` is of
/// the same thing as `H`.
pub trait AddTakingAt<X, H, T> {
    /// The takings.
    type Out;
}
impl<X: MergeTaking<H>, H, T> AddTakingAt<X, H, T> for True {
    type Out = HCons<X::Out, T>;
}
impl<X, H, T: AddTaking<X>> AddTakingAt<X, H, T> for False {
    type Out = HCons<H, T::Out>;
}
