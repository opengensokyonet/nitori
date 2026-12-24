//! Member collection and node lookup along a typed route, written once in
//! this crate instead of in every composition.
//!
//! The composition macros generate calls to this module. A composition
//! names a route as `Down<Parent, Child, ... Stop<Member>>`. The walkers
//! below visit the members of an anchor or descend along a key route; the
//! composition supplies only the projection of each member row.
//!
//! An exclusive walk hands the data of every intermediate node on the lend
//! point's branch to a slot, so the composition can lend those rows next to
//! the members below them in one pass.

use core::marker::PhantomData;

use nitori_hetero::list::{Concat, List, List0};

#[doc(hidden)]
pub use crate::driver::external::BranchMatch;
use crate::{
    call::__pack::FindInKids,
    driver::{ProjectionVec, WakerSource, child_key_step, expect_live_plan, waker_source},
    need::{Below, Here, MemberEdge, MemberRoute, Shape},
    structure::{
        AtChild, ChildAt, ChildMut, ChildOfKind, ChildRef, ChildrenMut, KeyAddress, KeyAt,
        KeyRoute, KindFor, Node, NodeKind, NodeMut, StorageAt, route::IsSelf,
    },
};

/// The child position of `Child` under `Self`.
#[doc(hidden)]
pub trait ChildEdge<Child>: NodeKind {
    /// The position used by the child list.
    type I;
}

impl<Parent, Child, I> ChildEdge<Child> for Parent
where
    Parent: NodeKind,
    Parent::Children: FindInKids<Child, I = AtChild<I, IsSelf>> + ChildOfKind<Child, I>,
{
    type I = I;
}

type EdgeI<Parent, Child> = <Parent as ChildEdge<Child>>::I;
type EdgeStorage<Parent, Child> = StorageAt<<Parent as NodeKind>::Children, EdgeI<Parent, Child>>;
type EdgeKey<Parent, Child> = KeyAt<<Parent as NodeKind>::Children, EdgeI<Parent, Child>>;
type Keys<R, P> = <<R as RouteWalk<P>>::Route as MemberRoute>::Keys;
type DataOf<K, P> = <K as KindFor<P>>::Data;
/// The store of `Child` under `Parent`, exclusive.
#[doc(hidden)]
pub type StoreMut<'a, Parent, Child, P> = ChildMut<'a, EdgeStorage<Parent, Child>, Child, P>;

/// Whether a walk builds the address of each member below the anchor.
#[doc(hidden)]
pub trait Track {
    /// The address from `S` to `E`, or nothing.
    type Addr<S: NodeKind, E>;
    /// The address of the anchor itself.
    fn here<K: NodeKind>() -> Self::Addr<K, K>;
    /// The address one edge further up.
    fn below<S: NodeKind, C: NodeKind, I, E>(
        key: &KeyAt<S::Children, I>,
        below: Self::Addr<C, E>,
    ) -> Self::Addr<S, E>
    where
        S::Children: ChildOfKind<C, I>;
}

/// Walks without building addresses.
#[doc(hidden)]
pub struct NoAddr;

impl Track for NoAddr {
    type Addr<S: NodeKind, E> = ();

    #[inline]
    fn here<K: NodeKind>() {}

    #[inline]
    fn below<S: NodeKind, C: NodeKind, I, E>(_: &KeyAt<S::Children, I>, (): ())
    where
        S::Children: ChildOfKind<C, I>,
    {
    }
}

/// Walks building the address of each member below the anchor.
#[doc(hidden)]
pub struct WithAddr;

impl Track for WithAddr {
    type Addr<S: NodeKind, E> = KeyAddress<S, E>;

    #[inline]
    fn here<K: NodeKind>() -> KeyAddress<K, K> {
        KeyAddress::here()
    }

    #[inline]
    fn below<S: NodeKind, C: NodeKind, I, E>(
        key: &KeyAt<S::Children, I>,
        below: KeyAddress<C, E>,
    ) -> KeyAddress<S, E>
    where
        S::Children: ChildOfKind<C, I>,
    {
        KeyAddress::<S, S>::below::<C, I, E>(key.clone(), below)
    }
}

/// The end of a typed route.
#[doc(hidden)]
pub struct Stop<K>(PhantomData<fn() -> K>);

/// A child edge from `Parent` to `Child`, followed by `Tail` from `Child`.
#[doc(hidden)]
#[allow(
    clippy::type_complexity,
    reason = "the marker names the edge's parent, child and the rest of the route"
)]
pub struct Down<Parent, Child, Tail>(PhantomData<fn() -> (Parent, Child, Tail)>);

/// A typed route between two kinds.
#[doc(hidden)]
pub trait RouteWalk<P> {
    /// The kind where the route starts.
    type Start: KindFor<P>;
    /// The kind where the route ends.
    type End: KindFor<P>;
    /// The corresponding storage route, which fixes the output shape.
    type Route: MemberRoute;
    /// The stored key of the end node, given the key of the start node.
    type EndKey<K: 'static>: 'static;
    /// One slot per node below the start, for the row of the node on the
    /// lend point's branch.
    type Slots<'a>
    where
        P: 'a;

    /// Empty slots.
    fn slots<'a>() -> Self::Slots<'a>
    where
        P: 'a;

    /// Visits every end node at or below `node`, exclusive. The row of an
    /// intermediate node on the lend point's branch goes to its slot; `slot`
    /// is the slot of `node` itself.
    #[allow(
        clippy::too_many_arguments,
        reason = "a walk carries the node, its key, its branch match, its slots and the member callback"
    )]
    fn walk_node_mut<'a, 'r, K: 'static, T: Track, F>(
        node: NodeMut<'a, Self::Start, P>,
        key: &'a K,
        own: BranchMatch<'r, Self::Start>,
        slot: &mut Option<&'a mut DataOf<Self::Start, P>>,
        slots: &mut Self::Slots<'a>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            NodeMut<'a, Self::End, P>,
            &'a Self::EndKey<K>,
            BranchMatch<'r, Self::End>,
            T::Addr<Self::Start, Self::End>,
        );

    /// Visits every end node at or below `node`, shared.
    fn walk_node_ref<'a, 'r, K: 'static, T: Track, F>(
        node: &'a Node<Self::Start, P>,
        key: &'a K,
        own: BranchMatch<'r, Self::Start>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            &'a Node<Self::End, P>,
            &'a Self::EndKey<K>,
            BranchMatch<'r, Self::End>,
            T::Addr<Self::Start, Self::End>,
        );

    /// Follows `route` to the end kind, shared, with its stored key.
    #[allow(
        clippy::type_complexity,
        reason = "the result names the end node, its key and the rest of the route, each tied to a lifetime"
    )]
    fn descend_ref<'a, 'r, K: 'static>(
        node: &'a Node<Self::Start, P>,
        key: &'a K,
        route: &'r KeyRoute<Self::Start>,
    ) -> Option<(
        &'a Node<Self::End, P>,
        &'a Self::EndKey<K>,
        &'r KeyRoute<Self::End>,
    )>
    where
        P: 'a;

    /// Follows `route` to the end kind, exclusive.
    #[allow(
        clippy::type_complexity,
        reason = "the result names the end node and the rest of the route, each tied to a lifetime"
    )]
    fn descend_mut<'a, 'r>(
        node: NodeMut<'a, Self::Start, P>,
        route: &'r KeyRoute<Self::Start>,
    ) -> Option<(NodeMut<'a, Self::End, P>, &'r KeyRoute<Self::End>)>
    where
        P: 'a;

    /// Prefixes `below` with the keys `route` takes along this route.
    fn rebase<X>(
        route: &KeyRoute<Self::Start>,
        below: KeyAddress<Self::End, X>,
    ) -> Option<KeyAddress<Self::Start, X>>;

    /// The rest of `route` below the end kind of this route.
    fn follow(route: &KeyRoute<Self::Start>) -> Option<&KeyRoute<Self::End>>;
}

/// A route with at least one edge, which can start from the store of its
/// first edge.
#[doc(hidden)]
pub trait RouteBelow<P>: RouteWalk<P> {
    /// The store of the first edge, exclusive.
    type FirstStore<'a>
    where
        P: 'a;
    /// The store of the first edge, shared.
    type FirstRef<'a>: Copy
    where
        P: 'a;

    /// Gives up the exclusive borrow of the store for a shared one.
    fn share<'a>(store: Self::FirstStore<'a>) -> Self::FirstRef<'a>
    where
        P: 'a;

    /// Follows `route` from the store to the end kind, shared.
    #[allow(
        clippy::type_complexity,
        reason = "the result names the end node, its key and the rest of the route, each tied to a lifetime"
    )]
    fn descend_store_ref<'a, 'r>(
        store: Self::FirstRef<'a>,
        route: &'r KeyRoute<Self::Start>,
    ) -> Option<(
        &'a Node<Self::End, P>,
        &'a Self::EndKey<()>,
        &'r KeyRoute<Self::End>,
    )>
    where
        P: 'a;

    /// Visits every end node below the store, shared.
    fn walk_store_ref<'a, 'r, T: Track, F>(
        store: Self::FirstRef<'a>,
        own: BranchMatch<'r, Self::Start>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            &'a Node<Self::End, P>,
            &'a Self::EndKey<()>,
            BranchMatch<'r, Self::End>,
            T::Addr<Self::Start, Self::End>,
        );

    /// Visits every end node below the store, exclusive.
    fn walk_store_mut<'a, 'r, T: Track, F>(
        store: Self::FirstStore<'a>,
        own: BranchMatch<'r, Self::Start>,
        slots: &mut Self::Slots<'a>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            NodeMut<'a, Self::End, P>,
            &'a Self::EndKey<()>,
            BranchMatch<'r, Self::End>,
            T::Addr<Self::Start, Self::End>,
        );
}

impl<P, K0: KindFor<P>> RouteWalk<P> for Stop<K0> {
    type Start = K0;
    type End = K0;
    type Route = Here;
    type EndKey<K: 'static> = K;
    type Slots<'a>
        = ()
    where
        P: 'a;

    #[inline]
    fn slots<'a>()
    where
        P: 'a,
    {
    }

    #[inline]
    fn walk_node_mut<'a, 'r, K: 'static, T: Track, F>(
        node: NodeMut<'a, K0, P>,
        key: &'a K,
        own: BranchMatch<'r, K0>,
        _: &mut Option<&'a mut DataOf<K0, P>>,
        (): &mut (),
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(List0, NodeMut<'a, K0, P>, &'a K, BranchMatch<'r, K0>, T::Addr<K0, K0>),
    {
        f(List0, node, key, own, T::here::<K0>());
    }

    #[inline]
    fn walk_node_ref<'a, 'r, K: 'static, T: Track, F>(
        node: &'a Node<K0, P>,
        key: &'a K,
        own: BranchMatch<'r, K0>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(List0, &'a Node<K0, P>, &'a K, BranchMatch<'r, K0>, T::Addr<K0, K0>),
    {
        f(List0, node, key, own, T::here::<K0>());
    }

    #[inline]
    fn descend_ref<'a, 'r, K: 'static>(
        node: &'a Node<K0, P>,
        key: &'a K,
        route: &'r KeyRoute<K0>,
    ) -> Option<(&'a Node<K0, P>, &'a K, &'r KeyRoute<K0>)>
    where
        P: 'a,
    {
        Some((node, key, route))
    }

    #[inline]
    fn descend_mut<'a, 'r>(
        node: NodeMut<'a, K0, P>,
        route: &'r KeyRoute<K0>,
    ) -> Option<(NodeMut<'a, K0, P>, &'r KeyRoute<K0>)>
    where
        P: 'a,
    {
        Some((node, route))
    }

    #[inline]
    fn rebase<X>(_: &KeyRoute<K0>, below: KeyAddress<K0, X>) -> Option<KeyAddress<K0, X>> {
        Some(below)
    }

    #[inline]
    fn follow(route: &KeyRoute<K0>) -> Option<&KeyRoute<K0>> {
        Some(route)
    }
}

impl<P, Parent, Child, Tail> RouteWalk<P> for Down<Parent, Child, Tail>
where
    Parent: KindFor<P> + ChildEdge<Child>,
    Child: KindFor<P>,
    Parent::Children: ChildAt<EdgeI<Parent, Child>, P> + ChildOfKind<Child, EdgeI<Parent, Child>>,
    Tail: RouteWalk<P, Start = Child>,
    EdgeStorage<Parent, Child>: MemberEdge<Tail::Route>,
{
    type Start = Parent;
    type End = Tail::End;
    type Route = Below<EdgeStorage<Parent, Child>, Tail::Route>;
    type EndKey<K: 'static> = Tail::EndKey<EdgeKey<Parent, Child>>;
    type Slots<'a>
        = (Option<&'a mut DataOf<Child, P>>, Tail::Slots<'a>)
    where
        P: 'a;

    #[inline]
    fn slots<'a>() -> Self::Slots<'a>
    where
        P: 'a,
    {
        (None, Tail::slots())
    }

    #[inline]
    fn walk_node_mut<'a, 'r, K: 'static, T: Track, F>(
        node: NodeMut<'a, Parent, P>,
        _key: &'a K,
        own: BranchMatch<'r, Parent>,
        slot: &mut Option<&'a mut DataOf<Parent, P>>,
        slots: &mut Self::Slots<'a>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            NodeMut<'a, Self::End, P>,
            &'a Self::EndKey<K>,
            BranchMatch<'r, Self::End>,
            T::Addr<Parent, Self::End>,
        ),
    {
        let NodeMut { data, children, .. } = node;
        if let BranchMatch::Below(_) = own {
            *slot = Some(data);
        }
        let store = StoreMut::<'a, Parent, Child, P> {
            store: <Parent::Children as ChildAt<EdgeI<Parent, Child>, P>>::store_mut(
                children.stores,
            ),
        };
        <Self as RouteBelow<P>>::walk_store_mut::<T, _>(store, own, slots, f);
    }

    #[inline]
    fn walk_node_ref<'a, 'r, K: 'static, T: Track, F>(
        node: &'a Node<Parent, P>,
        _key: &'a K,
        own: BranchMatch<'r, Parent>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            &'a Node<Self::End, P>,
            &'a Self::EndKey<K>,
            BranchMatch<'r, Self::End>,
            T::Addr<Parent, Self::End>,
        ),
    {
        let store: ChildRef<'a, EdgeStorage<Parent, Child>, Child, P> = ChildRef {
            store: <Parent::Children as ChildAt<EdgeI<Parent, Child>, P>>::store(&node.children),
        };
        for (key, child) in store.iter() {
            let own = own.child::<Child, EdgeI<Parent, Child>>(key);
            Tail::walk_node_ref::<_, T, _>(
                child,
                key,
                own,
                &mut |keys, member, end_key, own, addr| {
                    f(
                        Below::<EdgeStorage<Parent, Child>, Tail::Route>::prepend_key(key, keys),
                        member,
                        end_key,
                        own,
                        T::below::<Parent, Child, EdgeI<Parent, Child>, Self::End>(key, addr),
                    )
                },
            );
        }
    }

    #[inline]
    fn descend_ref<'a, 'r, K: 'static>(
        node: &'a Node<Parent, P>,
        _key: &'a K,
        route: &'r KeyRoute<Parent>,
    ) -> Option<(
        &'a Node<Self::End, P>,
        &'a Self::EndKey<K>,
        &'r KeyRoute<Self::End>,
    )>
    where
        P: 'a,
    {
        let step = child_key_step::<Parent, Child, EdgeI<Parent, Child>>(route)?;
        let store: ChildRef<'a, EdgeStorage<Parent, Child>, Child, P> = ChildRef {
            store: <Parent::Children as ChildAt<EdgeI<Parent, Child>, P>>::store(&node.children),
        };
        let handle = store.find(step.key)?;
        let key = store.key(handle)?;
        let child = store.get(handle)?;
        Tail::descend_ref(child, key, step.below)
    }

    #[inline]
    fn descend_mut<'a, 'r>(
        node: NodeMut<'a, Parent, P>,
        route: &'r KeyRoute<Parent>,
    ) -> Option<(NodeMut<'a, Self::End, P>, &'r KeyRoute<Self::End>)>
    where
        P: 'a,
    {
        let store = child_store_mut::<Parent, Child, P>(node.children);
        let (child, below) = descend_store_mut::<Parent, Child, P>(store, route)?;
        Tail::descend_mut(child, below)
    }

    #[inline]
    fn rebase<X>(
        route: &KeyRoute<Parent>,
        below: KeyAddress<Self::End, X>,
    ) -> Option<KeyAddress<Parent, X>> {
        let step = child_key_step::<Parent, Child, EdgeI<Parent, Child>>(route)?;
        let below = Tail::rebase(step.below, below)?;
        Some(KeyAddress::<Parent, Parent>::below::<
            Child,
            EdgeI<Parent, Child>,
            X,
        >(step.key.clone(), below))
    }

    #[inline]
    fn follow(route: &KeyRoute<Parent>) -> Option<&KeyRoute<Self::End>> {
        let step = child_key_step::<Parent, Child, EdgeI<Parent, Child>>(route)?;
        Tail::follow(step.below)
    }
}

impl<P, Parent, Child, Tail> RouteBelow<P> for Down<Parent, Child, Tail>
where
    Parent: KindFor<P> + ChildEdge<Child>,
    Child: KindFor<P>,
    Parent::Children: ChildAt<EdgeI<Parent, Child>, P> + ChildOfKind<Child, EdgeI<Parent, Child>>,
    Tail: RouteWalk<P, Start = Child>,
    EdgeStorage<Parent, Child>: MemberEdge<Tail::Route>,
{
    type FirstStore<'a>
        = StoreMut<'a, Parent, Child, P>
    where
        P: 'a;
    type FirstRef<'a>
        = ChildRef<'a, EdgeStorage<Parent, Child>, Child, P>
    where
        P: 'a;

    #[inline]
    fn share<'a>(store: StoreMut<'a, Parent, Child, P>) -> Self::FirstRef<'a>
    where
        P: 'a,
    {
        ChildRef { store: store.store }
    }

    #[inline]
    fn descend_store_ref<'a, 'r>(
        store: Self::FirstRef<'a>,
        route: &'r KeyRoute<Parent>,
    ) -> Option<(
        &'a Node<Self::End, P>,
        &'a Self::EndKey<()>,
        &'r KeyRoute<Self::End>,
    )>
    where
        P: 'a,
    {
        let step = child_key_step::<Parent, Child, EdgeI<Parent, Child>>(route)?;
        let handle = store.find(step.key)?;
        let key = store.key(handle)?;
        let child = store.get(handle)?;
        Tail::descend_ref(child, key, step.below)
    }

    #[inline]
    fn walk_store_ref<'a, 'r, T: Track, F>(
        store: Self::FirstRef<'a>,
        own: BranchMatch<'r, Parent>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            &'a Node<Self::End, P>,
            &'a Self::EndKey<()>,
            BranchMatch<'r, Self::End>,
            T::Addr<Parent, Self::End>,
        ),
    {
        for (key, child) in store.iter() {
            let own = own.child::<Child, EdgeI<Parent, Child>>(key);
            Tail::walk_node_ref::<_, T, _>(
                child,
                key,
                own,
                &mut |keys, member, end_key, own, addr| {
                    f(
                        Below::<EdgeStorage<Parent, Child>, Tail::Route>::prepend_key(key, keys),
                        member,
                        end_key,
                        own,
                        T::below::<Parent, Child, EdgeI<Parent, Child>, Self::End>(key, addr),
                    )
                },
            );
        }
    }

    #[inline]
    fn walk_store_mut<'a, 'r, T: Track, F>(
        store: StoreMut<'a, Parent, Child, P>,
        own: BranchMatch<'r, Parent>,
        slots: &mut Self::Slots<'a>,
        f: &mut F,
    ) where
        P: 'a,
        F: FnMut(
            Keys<Self, P>,
            NodeMut<'a, Self::End, P>,
            &'a Self::EndKey<()>,
            BranchMatch<'r, Self::End>,
            T::Addr<Parent, Self::End>,
        ),
    {
        let (slot, rest) = slots;
        for (key, child) in store.iter_mut() {
            let own = own.child::<Child, EdgeI<Parent, Child>>(key);
            Tail::walk_node_mut::<_, T, _>(
                child,
                key,
                own,
                slot,
                rest,
                &mut |keys, member, end_key, own, addr| {
                    f(
                        Below::<EdgeStorage<Parent, Child>, Tail::Route>::prepend_key(key, keys),
                        member,
                        end_key,
                        own,
                        T::below::<Parent, Child, EdgeI<Parent, Child>, Self::End>(key, addr),
                    )
                },
            );
        }
    }
}

/// The store of `Child` among a node's child stores, exclusive.
#[doc(hidden)]
#[inline]
pub fn child_store_mut<'a, Parent, Child, P: 'a>(
    children: ChildrenMut<'a, Parent, P>,
) -> StoreMut<'a, Parent, Child, P>
where
    Parent: KindFor<P> + ChildEdge<Child>,
    Child: KindFor<P>,
    Parent::Children: ChildAt<EdgeI<Parent, Child>, P> + ChildOfKind<Child, EdgeI<Parent, Child>>,
{
    ChildMut {
        store: <Parent::Children as ChildAt<EdgeI<Parent, Child>, P>>::store_mut(children.stores),
    }
}

/// The child on the lend point's route, exclusive, with the rest of the route.
#[doc(hidden)]
#[inline]
pub fn descend_store_mut<'a, 'r, Parent, Child, P: 'a>(
    store: StoreMut<'a, Parent, Child, P>,
    route: &'r KeyRoute<Parent>,
) -> Option<(NodeMut<'a, Child, P>, &'r KeyRoute<Child>)>
where
    Parent: KindFor<P> + ChildEdge<Child>,
    Child: KindFor<P>,
    Parent::Children: ChildAt<EdgeI<Parent, Child>, P> + ChildOfKind<Child, EdgeI<Parent, Child>>,
{
    let step = child_key_step::<Parent, Child, EdgeI<Parent, Child>>(route)?;
    let child = store.get_key_mut(step.key)?;
    Some((child, step.below))
}

/// A path lending one row and its waker source per node.
#[doc(hidden)]
pub trait PathRows<P> {
    /// The first kind on the path.
    type Start: KindFor<P>;
    /// One pair per node, ending in `()`.
    type Rows<'a>
    where
        P: 'a;

    /// Borrows the rows if the keys match the entire path.
    fn rows<'a>(
        node: NodeMut<'a, Self::Start, P>,
        route: &KeyRoute<Self::Start>,
    ) -> Option<Self::Rows<'a>>
    where
        P: 'a;
}

impl<P, K: KindFor<P>> PathRows<P> for Stop<K> {
    type Start = K;
    type Rows<'a>
        = ((&'a mut K::Data, WakerSource), ())
    where
        P: 'a;

    #[inline]
    fn rows<'a>(node: NodeMut<'a, K, P>, route: &KeyRoute<K>) -> Option<Self::Rows<'a>>
    where
        P: 'a,
    {
        if route.below_here().is_some() {
            return None;
        }
        let source = waker_source(&node);
        Some(((node.data, source), ()))
    }
}

impl<P, Parent, Child, Tail> PathRows<P> for Down<Parent, Child, Tail>
where
    Parent: KindFor<P> + ChildEdge<Child>,
    Child: KindFor<P>,
    Parent::Children: ChildAt<EdgeI<Parent, Child>, P> + ChildOfKind<Child, EdgeI<Parent, Child>>,
    Tail: PathRows<P, Start = Child>,
{
    type Start = Parent;
    type Rows<'a>
        = ((&'a mut Parent::Data, WakerSource), Tail::Rows<'a>)
    where
        P: 'a;

    #[inline]
    fn rows<'a>(node: NodeMut<'a, Parent, P>, route: &KeyRoute<Parent>) -> Option<Self::Rows<'a>>
    where
        P: 'a,
    {
        let source = waker_source(&node);
        let store = child_store_mut::<Parent, Child, P>(node.children);
        let (child, below) = descend_store_mut::<Parent, Child, P>(store, route)?;
        Some(((node.data, source), Tail::rows(child, below)?))
    }
}

/// All rows on `R`, or none if a node is missing or the route differs.
#[doc(hidden)]
#[inline]
pub fn path_rows<'a, R: PathRows<P>, P: 'a>(
    node: NodeMut<'a, R::Start, P>,
    route: &KeyRoute<R::Start>,
) -> Option<R::Rows<'a>> {
    R::rows(node, route)
}

/// The address of the node `route` leads to along `R`.
#[doc(hidden)]
#[inline]
pub fn address<R: RouteWalk<P>, P>(
    route: &KeyRoute<R::Start>,
) -> Option<KeyAddress<R::Start, R::End>> {
    R::rebase(route, KeyAddress::here())
}

/// The part of `route` below the node it reaches along `R`.
#[doc(hidden)]
#[inline]
pub fn follow<R: RouteWalk<P>, P>(route: &KeyRoute<R::Start>) -> Option<&KeyRoute<R::End>> {
    R::follow(route)
}

/// The address of a node below the node at `anchor`.
#[doc(hidden)]
#[inline]
pub fn join<R: RouteWalk<P>, P, X>(
    anchor: &KeyAddress<R::Start, R::End>,
    below: KeyAddress<R::End, X>,
) -> KeyAddress<R::Start, X> {
    // A key address of a kind holds one key for every edge to that kind.
    R::rebase(anchor.route(), below).expect("a key address leads to its kind")
}

/// The node an At selector chose, which must be live.
#[doc(hidden)]
#[inline]
pub fn locate_ref<'a, R: RouteWalk<P>, P, Plan, X>(
    root: &'a Node<R::Start, P>,
    address: &KeyAddress<R::Start, X>,
    label: &'static str,
) -> (&'a Node<R::End, P>, &'a R::EndKey<()>)
where
    P: 'a,
{
    let (node, key, _) =
        expect_live_plan::<R::End, Plan, _>(R::descend_ref(root, &(), address.route()), label);
    (node, key)
}

/// The node an At selector chose below a store of the anchor, which must be live.
#[doc(hidden)]
#[inline]
pub fn locate_in_store<'a, R: RouteBelow<P>, P: 'a, Plan, X>(
    store: R::FirstRef<'a>,
    address: &KeyAddress<R::Start, X>,
    label: &'static str,
) -> (&'a Node<R::End, P>, &'a R::EndKey<()>) {
    let (node, key, _) =
        expect_live_plan::<R::End, Plan, _>(R::descend_store_ref(store, address.route()), label);
    (node, key)
}

/// The values of a walk that ran before the exclusive one, in the same order.
#[doc(hidden)]
#[inline]
pub fn next_early<V>(values: &mut impl Iterator<Item = V>) -> V {
    // Invariant: the exclusive walk visits the members the shared walk
    // visited, in the same order. The tree does not change between the two
    // walks (both run inside one loan, and the shared one ends before the
    // exclusive one starts), and `Store::iter` and `Store::iter_mut` visit
    // nodes in the same order, which the trait requires. So the iterator
    // holds one value for each member of the exclusive walk.
    values
        .next()
        .expect("the shared and exclusive walks visit the same members")
}

/// The members of `R` below an anchor, shared, in the route's shape. `own`
/// says where the lend point is relative to the anchor.
#[doc(hidden)]
#[inline]
pub fn collect_ref<'a, 'r, R, P, T, V>(
    anchor: &'a Node<R::Start, P>,
    own: BranchMatch<'r, R::Start>,
    mut project: impl FnMut(&'a Node<R::End, P>, &'a R::EndKey<()>, T::Addr<R::Start, R::End>) -> V,
) -> <<R::Route as MemberRoute>::Shape as Shape>::Out<'a, V>
where
    R: RouteWalk<P>,
    T: Track,
    P: 'a,
    V: 'a,
{
    let mut values = ProjectionVec::new();
    R::walk_node_ref::<_, T, _>(anchor, &(), own, &mut |keys, member, key, own, addr| {
        values.push_with(|| (keys, project(member, key, addr), own.is_own()))
    });
    <R::Route as MemberRoute>::collect_walked(values)
}

/// Values for each member of `R` below an anchor, shared, in walk order.
#[doc(hidden)]
#[inline]
pub fn early_ref<'a, R, P, T, V>(
    anchor: &'a Node<R::Start, P>,
    mut project: impl FnMut(&'a Node<R::End, P>, &'a R::EndKey<()>, T::Addr<R::Start, R::End>) -> V,
) -> ProjectionVec<V>
where
    R: RouteWalk<P>,
    T: Track,
    P: 'a,
{
    let mut values = ProjectionVec::new();
    R::walk_node_ref::<_, T, _>(
        anchor,
        &(),
        BranchMatch::Other,
        &mut |_, member, key, _, addr| values.push_with(|| project(member, key, addr)),
    );
    values
}

/// The members of `R` below an anchor's store, exclusive, before shaping.
/// `route` is the lend point's route below the anchor.
#[allow(
    clippy::type_complexity,
    reason = "the projection closure takes the member, its key, its branch match and its address"
)]
#[doc(hidden)]
#[inline]
pub fn walk_mut<'a, 'r, R, P, T, V>(
    store: R::FirstStore<'a>,
    route: &'r KeyRoute<R::Start>,
    slots: &mut R::Slots<'a>,
    project: impl FnMut(
        NodeMut<'a, R::End, P>,
        &'a R::EndKey<()>,
        BranchMatch<'r, R::End>,
        T::Addr<R::Start, R::End>,
    ) -> V,
) -> ProjectionVec<(Keys<R, P>, V, bool)>
where
    R: RouteBelow<P>,
    T: Track,
    P: 'a,
{
    walk_mut_from::<R, P, T, V>(store, BranchMatch::Below(route), slots, project)
}

/// The members of `R` below the store of a member of another walk,
/// exclusive, before shaping. `own` says where that member is relative to
/// the lend point.
#[allow(
    clippy::type_complexity,
    reason = "the projection closure takes the member, its key, its branch match and its address"
)]
#[doc(hidden)]
#[inline]
pub fn walk_mut_from<'a, 'r, R, P, T, V>(
    store: R::FirstStore<'a>,
    own: BranchMatch<'r, R::Start>,
    slots: &mut R::Slots<'a>,
    mut project: impl FnMut(
        NodeMut<'a, R::End, P>,
        &'a R::EndKey<()>,
        BranchMatch<'r, R::End>,
        T::Addr<R::Start, R::End>,
    ) -> V,
) -> ProjectionVec<(Keys<R, P>, V, bool)>
where
    R: RouteBelow<P>,
    T: Track,
    P: 'a,
{
    let mut values = ProjectionVec::new();
    R::walk_store_mut::<T, _>(store, own, slots, &mut |keys, member, key, own, addr| {
        let is_own = own.is_own();
        values.push_with(|| (keys, project(member, key, own, addr), is_own))
    });
    values
}

/// Joins the members that walks below each member of a trunk walk found:
/// the key of each is the trunk member's keys followed by its own.
#[allow(
    clippy::type_complexity,
    reason = "the members of a fork nested in the members of the trunk walk, and their joined keys"
)]
#[doc(hidden)]
#[inline]
pub fn join_keys<Trunk, Sub, V>(
    walked: ProjectionVec<(Trunk, ProjectionVec<(Sub, V, bool)>, bool)>,
) -> ProjectionVec<(<Trunk as Concat<Sub>>::Output, V, bool)>
where
    Trunk: Concat<Sub> + Clone,
    Sub: List,
{
    let mut joined = ProjectionVec::new();
    for (trunk, members, _) in walked {
        for (keys, value, own) in members {
            joined.push((trunk.clone().concat(keys), value, own));
        }
    }
    joined
}

/// The members of `R`, a route below a member of an earlier walk, in the
/// stores of every such member, shared. `stores` holds the keys and store of
/// each member of the earlier walk; the members below the one at `own` are
/// own, the others are not. The keys of a member are those of the walk's
/// member, followed by its own.
#[allow(
    clippy::type_complexity,
    reason = "the members' keys are the trunk member's keys joined to their own"
)]
#[doc(hidden)]
#[inline]
pub fn collect_stores_ref<'a, R, P, Trunk, V>(
    stores: &[(Trunk, R::FirstRef<'a>)],
    own: usize,
    mut project: impl FnMut(&'a Node<R::End, P>, &'a R::EndKey<()>) -> V,
) -> ProjectionVec<(<Trunk as Concat<Keys<R, P>>>::Output, V, bool)>
where
    R: RouteBelow<P>,
    P: 'a,
    Trunk: Concat<Keys<R, P>> + Clone,
{
    let mut joined = ProjectionVec::new();
    for (position, (trunk, store)) in stores.iter().enumerate() {
        let start = if position == own {
            BranchMatch::Above
        } else {
            BranchMatch::Other
        };
        R::walk_store_ref::<NoAddr, _>(*store, start, &mut |keys, member, key, own, ()| {
            joined.push_with(|| {
                (
                    trunk.clone().concat(keys),
                    project(member, key),
                    own.is_own(),
                )
            })
        });
    }
    joined
}

/// Shapes the members of a walk.
#[doc(hidden)]
#[inline]
pub fn finish<'t, R: MemberRoute, V>(
    values: ProjectionVec<(R::Keys, V, bool)>,
) -> <R::Shape as Shape>::Out<'t, V>
where
    V: 't,
{
    R::collect_walked(values)
}

/// Splits the members of a walk lent to two needs of the same route into
/// one list of members for each.
///
/// A walk lent to more than two needs splits off one need at a time: its
/// closure returns `(first, (second, third))` and so on.
#[allow(
    clippy::type_complexity,
    reason = "the result is the members of the two needs over one route"
)]
#[doc(hidden)]
#[inline]
pub fn split<R: MemberRoute, V, W>(
    values: ProjectionVec<(R::Keys, (V, W), bool)>,
) -> (
    ProjectionVec<(R::Keys, V, bool)>,
    ProjectionVec<(R::Keys, W, bool)>,
)
where
    R::Keys: Clone,
{
    values.split_with(|(keys, (v, w), own)| ((keys.clone(), v, own), (keys, w, own)))
}

/// The anchor itself as its only member.
#[doc(hidden)]
#[inline]
pub fn single<'t, V>(value: V) -> <<Here as MemberRoute>::Shape as Shape>::Out<'t, V>
where
    V: 't,
{
    Here::collect([(List0, value, true)])
}
