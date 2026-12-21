//! Bindings that lend an operation its needs.

use core::marker::PhantomData;

use nitori_hetero::list::List0;

use super::{
    Composition, ContextOf, RootMut, RootNode, RootOf,
    pack::{Desc, FkOf, IlOf, KindDesc},
};
use crate::{
    driver::checked_plan_result,
    need::{EmptyPos, LoanValues, Need, Pos, View},
    structure::{
        KeyAddress, NodeKind, resolve_node,
        route::{AddressOf, Locate},
    },
};

/// A lending bound to a composition's named field declaration.
pub struct Declared<Name>(PhantomData<fn() -> Name>);

/// A declaration that gives a driver operation its view.
#[doc(hidden)]
pub trait BindLoan<Q: Composition, K: NodeKind, N: Need> {
    /// The position at which this declaration lends its inputs.
    type Position: Pos = EmptyPos;

    /// Binds the view for one scheduled item or callback. Only an absent anchor node
    /// gives `None`. Optional inputs belong in the view.
    fn bind<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(View<'a, N, Self::Position>) -> R,
    ) -> Option<R>;
}

/// A declared binding for empty inputs represented by `List0`.
#[doc(hidden)]
pub struct NoNeeds;

impl<Q: Composition, K: NodeKind> BindLoan<Q, K, List0> for NoNeeds {
    fn bind<R>(
        _: RootMut<'_, Q>,
        _: &KeyAddress<RootOf<Q>, K>,
        _: &mut ContextOf<Q>,
        f: impl FnOnce(List0) -> R,
    ) -> Option<R> {
        Some(f(List0))
    }
}

/// A declared binding for any empty needs, shared by every composition.
///
/// Unlike [`NoNeeds`], it still checks that the anchor node exists, as
/// [`bind_empty_loan`] does. The impl is generic over the needs and states
/// emptiness only in its where clause, so it is checked once here instead of
/// once per composition declaration.
#[doc(hidden)]
pub struct EmptyLoan;

impl<Q, K, N> BindLoan<Q, K, N> for EmptyLoan
where
    Q: Composition,
    K: NodeKind,
    N: Need,
    for<'a> List0: LoanValues<View<'a, N, EmptyPos>>,
{
    fn bind<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        _: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(View<'a, N, Self::Position>) -> R,
    ) -> Option<R> {
        bind_empty_loan::<Q, K, N, R>(root, at, f)
    }
}

/// Shared implementation for explicit empty `Needs` (`List![]`) bindings.
#[doc(hidden)]
pub fn bind_empty_loan<Q, K, N, R>(
    root: RootMut<'_, Q>,
    at: &KeyAddress<RootOf<Q>, K>,
    f: impl for<'a> FnOnce(View<'a, N, EmptyPos>) -> R,
) -> Option<R>
where
    Q: Composition,
    K: NodeKind,
    N: Need,
    for<'a> List0: LoanValues<View<'a, N, EmptyPos>>,
{
    resolve_node(&root, at.route())?;
    Some(f(LoanValues::into_view(List0)))
}

/// The lending selected for a call at its composition.
#[doc(hidden)]
pub trait LendCall<Q: Composition, K: NodeKind, N: Need>
where
    Desc<K>: KindDesc<Q>,
{
    /// The position selected by the declared binding.
    type Position: Pos;

    /// Lends the bound view at the node with the given full key.
    fn lend<R>(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(View<'a, N, Self::Position>) -> R,
    ) -> Option<R>;
}

type RouteOf<Q, K> = <RootOf<Q> as Locate<K, IlOf<Q, K>>>::Route;

impl<Q, K, N, Name> LendCall<Q, K, N> for Declared<Name>
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    RootOf<Q>: Locate<K, IlOf<Q, K>>,
    (RootOf<Q>, RouteOf<Q, K>): AddressOf<FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>,
    N: Need,
    Name: BindLoan<Q, K, N> + 'static,
{
    type Position = Name::Position;

    fn lend<R>(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(View<'a, N, Self::Position>) -> R,
    ) -> Option<R> {
        let address = <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at);
        let result = Name::bind(root.view_root_mut(), &address, context, f);
        checked_plan_result::<Q, K, Name, _>(root, &address, result, "loan")
    }
}
