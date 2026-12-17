//! Reuses a composition's address selectors, capabilities and context.

use crate::{
    call::{Composition, RootMut, RootOf},
    capability::Capability,
    driver::{OperationContext, operation_context},
    need::{
        At, AtTarget, Cap, Clock, EmptyPos, ExactlyOne, RequestBox, Requests, Single, TreePosition,
        View, Wakes,
    },
    structure::{KeyAddress, KeyRoute, NodeKind},
};

use super::{
    Fact, Fact1, Loan, Project,
    fields::{NoColumns, Simultaneous, Slots},
};

/// The composition's registered selector for an [`At`] target.
///
/// [`AtTarget::Count`] is a sealed trait currently implemented only for
/// [`ExactlyOne`]: `SelectAt::select` must return a live node of
/// [`Self::Target`] carrying `B`, and violating this contract panics when
/// lending. Nodes that may be absent cannot be targeted with [`At`]; model
/// them as [`AtMostOne`](crate::structure::AtMostOne) children in the tree
/// and reach them via [`Under`](crate::need::Under) (whose view shape is
/// [`Optional`](crate::need::Optional)).
pub trait SelectAt<F: Fact1>: Composition {
    /// The kind to which the selector points.
    type Target: NodeKind;

    /// Runs the selector at the given lend point.
    ///
    /// For an [`ExactlyOne`] target, the returned address must refer to a live
    /// node of `Self::Target` carrying `B`.
    fn select(
        root: &RootMut<'_, Self>,
        from: &KeyRoute<RootOf<Self>>,
    ) -> KeyAddress<RootOf<Self>, Self::Target>;
}

impl<Q, K, B, N> Project<Q, K> for At<B, N>
where
    Q: SelectAt<Fact<B>>,
    K: NodeKind,
    B: AtTarget<Count = ExactlyOne> + 'static,
    N: Project<Q, Q::Target>,
{
    type Position = TreePosition<Single, N::Position>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        let at = Q::select(&loan.root, &loan.route);
        N::project(loan.at::<_, Self>(at))
    }
}

impl<Q, K, S, C> Simultaneous<Q, K, S> for Cap<C>
where
    Q: Composition,
    S: Slots<Q, K>,
    C: Capability<Needs: Simultaneous<Q, K, S>>,
{
    type Position = TreePosition<Single, <C::Needs as Simultaneous<Q, K, S>>::Position>;
    type Columns = <C::Needs as Simultaneous<Q, K, S>>::Columns;

    fn borrow<'a>(
        split: &mut S::Split<'a>,
        context: &OperationContext<'a, Q>,
    ) -> View<'a, Self, Self::Position> {
        C::assemble::<<C::Needs as Simultaneous<Q, K, S>>::Position>(C::Needs::borrow(
            split, context,
        ))
    }
}

impl<Q: Composition, K: NodeKind, C: Capability<Needs: Project<Q, K>>> Project<Q, K> for Cap<C> {
    type Position = TreePosition<Single, <C::Needs as Project<Q, K>>::Position>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        C::assemble::<<C::Needs as Project<Q, K>>::Position>(C::Needs::project(loan))
    }
}

/// Selects a request box of the given type from an operation's context.
pub trait RequestFor<F: Fact1>: Composition {
    /// Borrows the request box using this operation's batch order.
    fn requests<'a>(context: &OperationContext<'a, Self>) -> RequestBox<'a, F::First>;
}

macro_rules! context_need {
    ($need:ident<$param:ident : $bound:path>, $q:ident : $qbound:path, |$cx:ident| $value:expr) => {
        impl<$q: $qbound, K, S: Slots<$q, K>, $param: $bound + 'static> Simultaneous<$q, K, S>
            for $need<$param>
        {
            type Position = EmptyPos;
            type Columns = NoColumns;

            fn borrow<'a>(
                _: &mut S::Split<'a>,
                $cx: &OperationContext<'a, $q>,
            ) -> View<'a, Self, EmptyPos> {
                $value
            }
        }

        impl<$q: $qbound, K: NodeKind, $param: $bound + 'static> Project<$q, K> for $need<$param> {
            type Position = EmptyPos;

            fn project(loan: Loan<'_, $q>) -> View<'_, Self, EmptyPos> {
                let $cx = &operation_context::<$q>(loan.context);
                $value
            }
        }
    };
}

context_need!(Requests<R: Sized>, Q: RequestFor<Fact<R>>, |cx| Q::requests(cx));
context_need!(Clock<C: nitori_clock::MonotonicClock>, Q: Composition<Clock = C>, |cx| cx.clock);
context_need!(Wakes<P: Sized>, Q: Composition<Priority = P>, |cx| cx.wakes);
