//! Short borrows reuse the live tree and project each branch separately.

use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{__pack::AnyIs, Composition, PartsOf, RootMut, RootOf},
    driver::operation_capability::VisibleReactions,
    id::True,
    need::{
        BranchList, BranchSource, EachChild, EmptyPos, Fire, Firing, Need, Pos, Scope, ScopeSource,
        Sequential, SequentialNeeds, View,
    },
    react::{Immediate, Point, Reaction, ReactionPoint, WithLendPoint, selection::Filter},
    structure::{Address, ChildRef, ChildStorage, KeyAddress, KeyRoute, KindFor, NodeKind},
};

use super::{
    Fact, Fact2, Fact3, Loan, Project, VisibleField, fields::ListPosition, members::Anchor,
};

pub struct Branches<Q, P>(PhantomData<(Q, P)>);

impl<Q: Composition, P: Pos> Pos for Branches<Q, P> {
    type Branches = Branches<Q, EmptyPos>;
    type Inner = P;
}

impl<Q: Composition, P: Pos> BranchSource for Branches<Q, P> {
    type State<'a> = Loan<'a, Q>;

    fn reborrow<'s, 'a>(state: &'s mut Loan<'a, Q>) -> Loan<'s, Q> {
        state.reborrow()
    }
}

pub(crate) trait BranchPlan<Q: Composition, K: NodeKind>: BranchList {
    type Position: Pos;
    const BINDINGS: &'static Self::Table<Self::Position, Branches<Q, EmptyPos>>;
}

impl<Q: Composition, K: NodeKind> BranchPlan<Q, K> for List0 {
    type Position = EmptyPos;

    const BINDINGS: &'static () = &();
}

macro_rules! branch_plans {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $t:ident;
        ($head:ident $h:ident) $(($rest:ident $r:ident))*
    ) => {
        impl<Q, K, $head, $($rest,)* $tail> BranchPlan<Q, K>
            for $krate::list::$shape<$head, $($rest,)* $tail>
        where
            Q: Composition,
            K: NodeKind,
            $head: Need + Project<Q, K>,
            $($rest: Need,)*
            $tail: FullList + 'static,
            Self: NonEmpty<Head = $head, Tail: BranchPlan<Q, K>>,
        {
            type Position = ListPosition<
                <$head as Project<Q, K>>::Position,
                <<Self as NonEmpty>::Tail as BranchPlan<Q, K>>::Position,
            >;

            const BINDINGS: &'static Self::Table<Self::Position, Branches<Q, EmptyPos>> = &(
                |loan| $head::project(loan.reborrow()),
                *<<Self as NonEmpty>::Tail as BranchPlan<Q, K>>::BINDINGS,
            );
        }
    };
}

for_list_shapes!(branch_plans);

impl<Q: Composition, K: NodeKind, L: BranchPlan<Q, K>> Project<Q, K> for SequentialNeeds<L> {
    type Position = Branches<Q, L::Position>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        Sequential::new(loan, L::BINDINGS)
    }
}

/// The entry of a composition's reaction sequence at a given lend point.
pub trait ReactionsAt<F: Fact2> {
    /// The first registration index, or the end of the sequence.
    type First;
}

/// A reaction and its successor, as concrete registrations of a composition.
pub trait ReactionAt<F: Fact3>
where
    F::Second: Point,
{
    /// The reaction at this index.
    type Reaction: Reaction<F::Second>;
    /// The next registration index, or the end of the sequence.
    type Next;
}

/// The index of one registration for a given point and lend point.
pub struct ReactionIndex<const I: usize>;

/// The end of the eligible reaction registrations.
pub struct NoReaction;

/// The reactions the parts declare for a point, found by its type. The macros
/// of different crates write their own points alike with `$crate`, so a
/// composition that has such points cannot link the registrations by spelling.
/// `Points` are the points of all its registrations: only these can be fired.
pub struct Declared<Points>(PhantomData<fn() -> Points>);

impl<Q, K, P, Points> Run<Q, K, P> for Declared<Points>
where
    Points: AnyIs<P, Out = True>,
    Q: VisibleReactions<K, WithLendPoint, Declarations: Filter<P, Out: RunAll<Q, K, P>>>,
    K: NodeKind,
    P: Point,
{
    fn run(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>) {
        <Q::Declarations as Filter<P>>::Out::run_all(loan, payload);
    }
}

/// Runs the reactions of a list in order.
pub trait RunAll<Q: Composition, K: NodeKind, P: Point> {
    fn run_all(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>);
}

macro_rules! run_all {
    (empty $empty:path) => {
        impl<Q: Composition, K: NodeKind, P: Point> RunAll<Q, K, P> for $empty {
            fn run_all(_: &mut Loan<'_, Q>, _: P::Payload<'_>) {}
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $tail_field:ident;
        ($head:ident $first:ident) $(($item:ident $field:ident))*
    ) => {
        impl<Q, K, P, $head, $($item,)* $tail> RunAll<Q, K, P>
            for $krate::list::$shape<$head, $($item,)* $tail>
        where
            Q: Composition,
            K: NodeKind,
            P: Point,
            $tail: FullList,
            $head: Reaction<P, Needs: Project<Q, K>>,
            Self: NonEmpty<Head = $head, Tail: RunAll<Q, K, P>>,
        {
            fn run_all(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>) {
                run_reaction::<Q, K, P, $head>(loan.reborrow(), payload);
                <Self as NonEmpty>::Tail::run_all(loan, payload);
            }
        }
    };
}
for_list_shapes!(run_all);

pub trait Run<Q: Composition, K: NodeKind, P: Point> {
    fn run(loan: &mut Loan<'_, Q>, payload: P::Payload<'_>);
}

impl<Q: Composition, K: NodeKind, P: Point> Run<Q, K, P> for NoReaction {
    fn run(_: &mut Loan<'_, Q>, _: P::Payload<'_>) {}
}

impl<Q, K, P, const I: usize> Run<Q, K, P> for ReactionIndex<I>
where
    Q: Composition + ReactionAt<Fact<(K, P, Self)>, Next: Run<Q, K, P>>,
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
    Q: Composition + ReactionsAt<Fact<(K, P)>, First: Run<Q, K, P>>,
    K: NodeKind,
    P: ReactionPoint<Timing = Immediate>,
{
    type Position = Branches<Q, EmptyPos>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        Firing::new(loan, Q::First::run)
    }
}

/// The direct child of `K` identified by its component `B`.
pub trait DirectChild<F: Fact2>: Composition
where
    F::First: KindFor<PartsOf<Self>>,
{
    /// The selected child kind.
    type Kind: KindFor<PartsOf<Self>>;
}

/// The edge of the node tree from `A` to its direct child `C`.
pub trait ChildPath<F: Fact2>: Composition
where
    F::First: KindFor<PartsOf<Self>>,
    F::Second: KindFor<PartsOf<Self>>,
{
    /// The storage of the selected child.
    type Storage: ChildStorage;

    /// Borrows the child store at the live anchor address.
    fn store<'s>(
        root: &'s RootMut<'_, Self>,
        address: Address<RootOf<Self>>,
    ) -> ChildRef<'s, Self::Storage, F::Second, PartsOf<Self>>;

    /// Forms the child's address using the ancestor keys of the lend point.
    fn address(
        from: &KeyRoute<RootOf<Self>>,
        key: <Self::Storage as ChildStorage>::Key,
    ) -> KeyAddress<RootOf<Self>, F::Second>;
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

type ChildKind<Q, K, A, B> = <Q as DirectChild<Fact<(Anchor<Q, K, A>, B)>>>::Kind;
type ChildStore<Q, K, A, B> =
    <Q as ChildPath<Fact<(Anchor<Q, K, A>, ChildKind<Q, K, A, B>)>>>::Storage;
type ChildKey<Q, K, A, B> = <ChildStore<Q, K, A, B> as ChildStorage>::Key;

impl<Q, K, A, B, N> Project<Q, K> for EachChild<A, B, N>
where
    Q: VisibleField<Fact<(K, A)>>
        + DirectChild<Fact<(Anchor<Q, K, A>, B)>>
        + ChildPath<Fact<(Anchor<Q, K, A>, ChildKind<Q, K, A, B>)>>,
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
