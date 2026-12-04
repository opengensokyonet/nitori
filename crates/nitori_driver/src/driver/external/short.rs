//! Short borrows reuse the live tree and project each branch separately.

use core::marker::PhantomData;

use nitori_hetero::list::List0;

use crate::{
    call::{Composition, PartsOf, RootMut, RootOf},
    need::{
        BranchList, BranchSource, EachChild, EmptyPos, Fire, Firing, NonEmptyBranches, Pos, Scope,
        ScopeSource, Sequential, SequentialNeeds, View,
    },
    react::{Point, Reaction, ReactionPoint},
    structure::{Address, ChildRef, ChildStorage, KeyAddress, KeyRoute, KindFor, NodeKind},
};

use super::{Loan, Project, VisibleField, fields::ListPosition, members::Anchor};

pub struct Branches<Q, P>(PhantomData<(Q, P)>);

impl<Q: Composition, P: Pos> Pos for Branches<Q, P> {
    type Branches = Self;
    type Inner = P;
}

impl<Q: Composition, P: Pos> BranchSource for Branches<Q, P> {
    type State<'a> = Loan<'a, Q>;

    fn reborrow<'s, 'a>(state: &'s mut Loan<'a, Q>) -> Loan<'s, Q> {
        state.reborrow()
    }
}

pub trait BranchPlan<Q: Composition, K: NodeKind>: BranchList {
    type Position: Pos;
    fn bindings<P: Pos>() -> Self::Table<Self::Position, Branches<Q, P>>;
}

impl<Q: Composition, K: NodeKind> BranchPlan<Q, K> for List0 {
    type Position = EmptyPos;

    fn bindings<P: Pos>() {}
}

impl<Q: Composition, K: NodeKind, L: NonEmptyBranches> BranchPlan<Q, K> for L
where
    L::Head: Project<Q, K>,
    L::Tail: BranchPlan<Q, K>,
{
    type Position =
        ListPosition<<L::Head as Project<Q, K>>::Position, <L::Tail as BranchPlan<Q, K>>::Position>;

    fn bindings<P: Pos>() -> Self::Table<Self::Position, Branches<Q, P>> {
        L::join::<Self::Position, Branches<Q, P>>(
            |loan| L::Head::project(loan.reborrow()),
            L::Tail::bindings::<P>(),
        )
    }
}

impl<Q: Composition, K: NodeKind, L: BranchPlan<Q, K>> Project<Q, K> for SequentialNeeds<L> {
    type Position = Branches<Q, L::Position>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        Sequential::new(loan, L::bindings::<L::Position>())
    }
}

/// The entry of a composition's reaction sequence at a given lend point.
pub trait ReactionsAt<K, P> {
    /// The first registration index, or the end of the sequence.
    type First;
}

/// A reaction and its successor, as concrete registrations of a composition.
pub trait ReactionAt<K, P: Point, I> {
    /// The reaction at this index.
    type Reaction: Reaction<P>;
    /// The next registration index, or the end of the sequence.
    type Next;
}

/// The index of one registration for a given point and lend point.
pub struct ReactionIndex<const I: usize>;

/// The end of the eligible reaction registrations.
pub struct NoReaction;

pub trait Run<Q: Composition, K: NodeKind, P: Point> {
    fn run(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>);
}

impl<Q: Composition, K: NodeKind, P: Point> Run<Q, K, P> for NoReaction {
    fn run(_: &mut Loan<'_, Q>, _: P::Payload<'_>) {}
}

impl<Q, K, P, const I: usize> Run<Q, K, P> for ReactionIndex<I>
where
    Q: Composition + ReactionAt<K, P, Self, Next: Run<Q, K, P>>,
    K: NodeKind,
    P: Point,
    <Q::Reaction as Reaction<P>>::Needs: Project<Q, K>,
{
    fn run(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>) {
        run_reaction::<Q, K, P, Q::Reaction>(loan.reborrow(), payload);
        Q::Next::run(loan, payload);
    }
}

fn run_reaction<Q: Composition, K: NodeKind, P: Point, R: Reaction<P, Needs: Project<Q, K>>>(
    loan: Loan<'_, Q>,
    payload: P::Payload<'_>,
) {
    R::run::<<R::Needs as Project<Q, K>>::Position>(R::Needs::project(loan), payload);
}

impl<Q, K, P> Project<Q, K> for Fire<P>
where
    Q: Composition + ReactionsAt<K, P, First: Run<Q, K, P>>,
    K: NodeKind,
    P: ReactionPoint,
{
    type Position = Branches<Q, EmptyPos>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        Firing::new(loan, Q::First::run)
    }
}

/// The direct child of `K` identified by its component `B`.
pub trait DirectChild<K: KindFor<PartsOf<Self>>, B>: Composition {
    /// The selected child kind.
    type Kind: KindFor<PartsOf<Self>>;
}

/// The edge of the node tree from `A` to its direct child `C`.
pub trait ChildPath<A: KindFor<PartsOf<Self>>, C: KindFor<PartsOf<Self>>>: Composition {
    /// The storage of the selected child.
    type Storage: ChildStorage;

    /// Borrows the child store at the live anchor address.
    fn store<'s>(
        root: &'s RootMut<'_, Self>,
        address: Address<RootOf<Self>>,
    ) -> ChildRef<'s, Self::Storage, C, PartsOf<Self>>;

    /// Forms the child's address using the ancestor keys of the lend point.
    fn address(
        from: &KeyRoute<RootOf<Self>>,
        key: <Self::Storage as ChildStorage>::Key,
    ) -> KeyAddress<RootOf<Self>, C>;
}

pub struct ChildPosition<Q, Key, P>(PhantomData<(Q, Key, P)>);

impl<Q: Composition, Key: Clone + 'static, P: Pos> Pos for ChildPosition<Q, Key, P> {
    type Inner = P;
    type Scope = Self;
}

impl<Q: Composition, Key: Clone + 'static, P: Pos> ScopeSource for ChildPosition<Q, Key, P> {
    type Key = Key;
    type State<'a> = Loan<'a, Q>;
}

type ChildKind<Q, K, A, B> = <Q as DirectChild<Anchor<Q, K, A>, B>>::Kind;
type ChildStore<Q, K, A, B> = <Q as ChildPath<Anchor<Q, K, A>, ChildKind<Q, K, A, B>>>::Storage;
type ChildKey<Q, K, A, B> = <ChildStore<Q, K, A, B> as ChildStorage>::Key;

impl<Q, K, A, B, N> Project<Q, K> for EachChild<A, B, N>
where
    Q: VisibleField<K, A>
        + DirectChild<Anchor<Q, K, A>, B>
        + ChildPath<Anchor<Q, K, A>, ChildKind<Q, K, A, B>>,
    K: NodeKind,
    A: 'static,
    B: 'static,
    Anchor<Q, K, A>: KindFor<PartsOf<Q>>,
    N: Project<Q, ChildKind<Q, K, A, B>>,
{
    type Position = ChildPosition<Q, ChildKey<Q, K, A, B>, N::Position>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        Scope::<N, Self::Position>::new(
            loan,
            |loan, cursor| Q::store(&loan.root, loan.address).next_key(cursor),
            |loan, key| {
                let store = Q::store(&loan.root, loan.address);
                store.find(key).and_then(|handle| store.key(handle))
            },
            |loan, key| {
                let at = Q::address(&loan.route, key.clone());
                N::project(loan.reborrow().at::<_, Self>(at))
            },
        )
    }
}
