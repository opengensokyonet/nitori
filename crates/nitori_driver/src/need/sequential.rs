//! Ordered short loans such that different branches can borrow the same fields.

use alloc::borrow::Cow;
use core::marker::{Freeze, PhantomData};

use nitori_hetero::list::{FullList, List0, NonEmpty, for_list_shapes};

use crate::{
    call::Composition,
    react::{Immediate, Point, ReactionPoint},
    structure::NodeKind,
};

use super::{EmptyPos, Need, Pos, ScopeState, View};

/// A canonical list of short-loan branches in lending order.
///
/// Each item declares its own inputs. When a branch's callback returns,
/// the next branch can borrow the same fields. Take branches in order with
/// [`Sequential::next`], or advance without borrowing with [`Sequential::skip`].
pub struct SequentialNeeds<L>(PhantomData<fn() -> L>);

impl<L: BranchList> Need for SequentialNeeds<L> {
    type View<'t, P: Pos> = Sequential<'t, L, P::Inner, P::Branches>;
}

/// Runs the reactions declared for the point `P` at this lend point.
///
/// A [`SequentialNeeds`] branch can declare this need separately from
/// the fields that the caller has to release before firing the reactions.
/// `P` is an [`Immediate`] point: a [`Deferred`](crate::react::Deferred)
/// one is recorded with [`Defer`](super::Defer) instead.
pub struct Fire<P>(PhantomData<fn() -> P>);

impl<P: ReactionPoint<Timing = Immediate>> Need for Fire<P> {
    type View<'t, B: Pos> = Firing<'t, P, B::Branches>;
}

/// The tree and context retained between branches.
#[doc(hidden)]
pub trait BranchSource: 'static {
    /// The state held during the entire short-loan sequence.
    type State<'t>;
    /// Reborrows the sequence's state for a shorter traversal.
    fn reborrow<'s, 't>(state: &'s mut Self::State<'t>) -> Self::State<'s>;
}

impl BranchSource for EmptyPos {
    type State<'t> = ();

    fn reborrow<'t>(_: &mut ()) {}
}

/// The state and branch positions calculated for a loan.
#[doc(hidden)]
pub struct BranchPosition<Q, K, P>(PhantomData<Q>, PhantomData<K>, PhantomData<P>);

impl<Q: Composition, K: NodeKind, P: Pos> Pos for BranchPosition<Q, K, P> {
    type Branches = Self;
    type Inner = P;
}

impl<Q: Composition, K: NodeKind, P: Pos> BranchSource for BranchPosition<Q, K, P> {
    type State<'t> = ScopeState<'t, Q, K>;

    fn reborrow<'s, 't>(state: &'s mut Self::State<'t>) -> Self::State<'s> {
        ScopeState {
            root: state.root.reborrow(),
            anchor: Cow::Borrowed(&*state.anchor),
            context: state.context,
        }
    }
}

type Binding<N, P, S> = for<'s, 't> fn(&'s mut <S as BranchSource>::State<'t>) -> View<'s, N, P>;

/// The generated borrow for each branch of a canonical list.
#[doc(hidden)]
pub trait BranchList: 'static {
    /// A typed table of the borrow for each branch.
    type Table<P: Pos, S: BranchSource>: Copy + Freeze + 'static;
}

impl BranchList for List0 {
    type Table<P: Pos, S: BranchSource> = ();
}

/// A branch and the remaining branches of a canonical list.
#[doc(hidden)]
pub trait NonEmptyBranches: BranchList {
    /// The first branch's inputs.
    type Head: Need;
    /// The following branches.
    type Tail: BranchList;

    /// Splits the table into this branch and a reference to the remainder.
    #[allow(clippy::type_complexity)]
    fn split<P: Pos, S: BranchSource>(
        table: &'static Self::Table<P, S>,
    ) -> (
        Binding<Self::Head, P::Head, S>,
        &'static <Self::Tail as BranchList>::Table<P::Tail, S>,
    );
}

macro_rules! branch_lists {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $t:ident;
        ($head:ident $h:ident) $(($rest:ident $r:ident))*
    ) => {
        impl<$head: Need, $($rest: Need,)* $tail: FullList + 'static> BranchList
            for $krate::list::$shape<$head, $($rest,)* $tail>
        where Self: NonEmpty<Head = $head, Tail: BranchList>
        {
            type Table<P: Pos, S: BranchSource> = (
                Binding<$head, P::Head, S>,
                <<Self as NonEmpty>::Tail as BranchList>::Table<P::Tail, S>,
            );
        }

        impl<$head: Need, $($rest: Need,)* $tail: FullList + 'static> NonEmptyBranches
            for $krate::list::$shape<$head, $($rest,)* $tail>
        where Self: NonEmpty<Head = $head, Tail: BranchList>
        {
            type Head = $head;
            type Tail = <Self as NonEmpty>::Tail;

            fn split<P: Pos, S: BranchSource>(
                table: &'static Self::Table<P, S>,
            ) -> (Binding<$head, P::Head, S>, &'static <<Self as NonEmpty>::Tail as BranchList>::Table<P::Tail, S>) {
                (table.0, &table.1)
            }
        }
    };
}

for_list_shapes!(branch_lists);

/// The remaining short-loan branches, at the same lend point.
pub struct Sequential<'t, L: BranchList, P: Pos, S: BranchSource> {
    state: S::State<'t>,
    table: &'static L::Table<P, S>,
}

impl<'t, L: BranchList, P: Pos, S: BranchSource> Sequential<'t, L, P, S> {
    /// Attaches the generated short borrows to the selected node.
    #[doc(hidden)]
    pub fn new(state: S::State<'t>, table: &'static L::Table<P, S>) -> Self {
        Self { state, table }
    }

    /// Starts a shorter traversal when the sequence is itself borrowed,
    /// as it is in a call's poll view.
    pub fn reborrow(&mut self) -> Sequential<'_, L, P, S> {
        Sequential::new(S::reborrow(&mut self.state), self.table)
    }
}

impl<'t, L: NonEmptyBranches, P: Pos, S: BranchSource> Sequential<'t, L, P, S> {
    /// Borrows the first remaining branch during `f`. The result and the
    /// following branches are returned after that borrow ends.
    pub fn next<R>(
        mut self,
        f: impl for<'a> FnOnce(View<'a, L::Head, P::Head>) -> R,
    ) -> (R, Sequential<'t, L::Tail, P::Tail, S>) {
        let (lend, tail) = L::split::<P, S>(self.table);
        let result = f(lend(&mut self.state));
        (result, Sequential::new(self.state, tail))
    }

    /// Advances past the first remaining branch without borrowing its inputs.
    pub fn skip(self) -> Sequential<'t, L::Tail, P::Tail, S> {
        let (_, tail) = L::split::<P, S>(self.table);
        Sequential::new(self.state, tail)
    }
}

/// A single short-loan branch at a leaf of a balanced branch tree.
#[doc(hidden)]
pub struct BranchLeaf<N>(PhantomData<fn() -> N>);

impl<N: Need> BranchList for BranchLeaf<N> {
    type Table<P: Pos, S: BranchSource> = Binding<N, P, S>;
}

impl<'t, N: Need, P: Pos, S: BranchSource> Sequential<'t, BranchLeaf<N>, P, S> {
    /// Borrows this branch's inputs for `f` and returns its result.
    #[inline]
    pub fn borrow<R>(mut self, f: impl for<'a> FnOnce(View<'a, N, P>) -> R) -> R {
        f((*self.table)(&mut self.state))
    }
}

macro_rules! balanced_branches {
    ($(#[$meta:meta])* $name:ident; [$($param:ident $branch_ty:ident $method:ident $idx:tt),+]) => {
        $(#[$meta])*
        #[doc(hidden)]
        pub struct $name<$($param),+>(PhantomData<fn() -> ($($param),+)>);

        impl<$($param: Pos),+> Pos for $name<$($param),+> {
            $(type $branch_ty = $param;)+
        }

        impl<$($param: BranchList),+> BranchList for $name<$($param),+> {
            type Table<P: Pos, S: BranchSource> = (
                $($param::Table<P::$branch_ty, S>,)+
            );
        }

        impl<'t, $($param: BranchList,)+ P: Pos, S: BranchSource>
            Sequential<'t, $name<$($param),+>, P, S>
        {
            $(
                /// Descends into this child branch subtree, preserving the remaining tree state.
                #[inline]
                pub fn $method(self) -> Sequential<'t, $param, P::$branch_ty, S> {
                    Sequential::new(self.state, &self.table.$idx)
                }
            )+
        }
    };
}

balanced_branches! {
    /// A pair of child branch subtrees in a balanced branch tree.
    Branch2; [B0 Branch0 branch0 0, B1 Branch1 branch1 1]
}
balanced_branches! {
    /// Three child branch subtrees in a balanced branch tree.
    Branch3; [B0 Branch0 branch0 0, B1 Branch1 branch1 1, B2 Branch2 branch2 2]
}
balanced_branches! {
    /// Four child branch subtrees in a balanced branch tree.
    Branch4; [B0 Branch0 branch0 0, B1 Branch1 branch1 1, B2 Branch2 branch2 2, B3 Branch3 branch3 3]
}

type RunPoint<'t, P, S> = fn(&mut <S as BranchSource>::State<'t>, <P as Point>::Payload<'_>);

/// The reactions at a point, ready to fire in declaration order.
pub struct Firing<'t, P: Point, S: BranchSource> {
    state: S::State<'t>,
    run: RunPoint<'t, P, S>,
}

impl<'t, P: Point, S: BranchSource> Firing<'t, P, S> {
    /// Attaches the point's generated runner.
    #[doc(hidden)]
    pub fn new(state: S::State<'t>, run: RunPoint<'t, P, S>) -> Self {
        Self { state, run }
    }

    /// Runs every declared reaction in order. Each reaction's borrow
    /// ends before the next reaction begins.
    pub fn fire(&mut self, payload: P::Payload<'_>) {
        (self.run)(&mut self.state, payload);
    }
}
