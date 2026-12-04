//! Ordered short loans such that different branches can borrow the same fields.

use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List0, NonEmpty, for_list_shapes};

use crate::{
    call::Composition,
    react::{Point, ReactionPoint},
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
pub struct Fire<P>(PhantomData<fn() -> P>);

impl<P: ReactionPoint> Need for Fire<P> {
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
            anchor: state.anchor.clone(),
            context: state.context,
        }
    }
}

type Binding<N, P, S> = for<'s, 't> fn(&'s mut <S as BranchSource>::State<'t>) -> View<'s, N, P>;

/// The generated borrow for each branch of a canonical list.
#[doc(hidden)]
pub trait BranchList: 'static {
    /// A typed table of the borrow for each branch.
    type Table<P: Pos, S: BranchSource>: Copy;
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

    /// Splits the table into this branch and the remaining table.
    #[allow(clippy::type_complexity)]
    fn split<P: Pos, S: BranchSource>(
        table: Self::Table<P, S>,
    ) -> (
        Binding<Self::Head, P::Head, S>,
        <Self::Tail as BranchList>::Table<P::Tail, S>,
    );

    /// Constructs the branch table from its first binding and remaining table.
    #[doc(hidden)]
    fn join<P: Pos, S: BranchSource>(
        head: Binding<Self::Head, P::Head, S>,
        tail: <Self::Tail as BranchList>::Table<P::Tail, S>,
    ) -> Self::Table<P, S>;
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
                table: Self::Table<P, S>,
            ) -> (Binding<$head, P::Head, S>, <<Self as NonEmpty>::Tail as BranchList>::Table<P::Tail, S>) {
                table
            }

            fn join<P: Pos, S: BranchSource>(
                head: Binding<Self::Head, P::Head, S>,
                tail: <Self::Tail as BranchList>::Table<P::Tail, S>,
            ) -> Self::Table<P, S> {
                (head, tail)
            }
        }
    };
}

for_list_shapes!(branch_lists);

/// The remaining short-loan branches, at the same lend point.
pub struct Sequential<'t, L: BranchList, P: Pos, S: BranchSource> {
    state: S::State<'t>,
    table: L::Table<P, S>,
}

impl<'t, L: BranchList, P: Pos, S: BranchSource> Sequential<'t, L, P, S> {
    /// Attaches the generated short borrows to the selected node.
    #[doc(hidden)]
    pub fn new(state: S::State<'t>, table: L::Table<P, S>) -> Self {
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
