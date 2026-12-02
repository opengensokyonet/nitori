//! Putting a node into the tree and taking it out by its full key, along
//! the route of its kind.
use nitori_hetero::list::{FullList, List0, List1, List7, NonEmpty, ToRef, for_list_shapes};

use crate::structure::{
    ChildAt, ChildIndex, KindAt, KindFor, Node, NodeIdent, Store, route::SplitKeyRefs,
};

/// The place of a node down the route `Rt` from a node of the kind `K`
/// (`Self` is `(K, Rt)`), by what is left `F` of its full key, for the
/// parts `P`.
pub trait FkPlace<P, F> {
    /// The kind the route starts at.
    type Kind0: KindFor<P>;
    /// The kind the route leads to.
    type Target: KindFor<P>;
    /// Whether the place is free: `None` when its parent is not there, or
    /// the route is empty.
    fn vacant(n: &Node<Self::Kind0, P>, full: &F) -> Option<bool>;
    /// Put `node` at its place, giving which node its parent is; it comes
    /// back when its parent is not there or keeps another node under its
    /// key, or the route is empty.
    #[allow(clippy::result_large_err)]
    fn insert(
        n: &mut Node<Self::Kind0, P>,
        full: &F,
        node: Node<Self::Target, P>,
    ) -> Result<NodeIdent, Node<Self::Target, P>>;
    /// Take the node at its place out, with every node below it; `None`
    /// when it is not there, or the route is empty.
    fn remove(n: &mut Node<Self::Kind0, P>, full: &F) -> Option<Node<Self::Target, P>>;
    /// Which node is at the place, when one is.
    fn ident(n: &Node<Self::Kind0, P>, full: &F) -> Option<NodeIdent>;
}
impl<K, R, P, F, Target> FkPlace<P, F> for (K, R)
where
    K: KindFor<P>,
    Target: KindFor<P>,
    F: 'static + for<'a> ToRef<'a>,
    (K, R): for<'a> PlaceFrom<P, <F as ToRef<'a>>::Output, Kind0 = K, Target = Target>,
{
    type Kind0 = K;
    type Target = Target;

    fn vacant(n: &Node<K, P>, full: &F) -> Option<bool> {
        Self::vacant_from(n, full.to_ref())
    }

    fn insert(
        n: &mut Node<K, P>,
        full: &F,
        node: Node<Target, P>,
    ) -> Result<NodeIdent, Node<Target, P>> {
        Self::insert_from(n, full.to_ref(), node)
    }

    fn remove(n: &mut Node<K, P>, full: &F) -> Option<Node<Target, P>> {
        Self::remove_from(n, full.to_ref())
    }

    fn ident(n: &Node<K, P>, full: &F) -> Option<NodeIdent> {
        Self::ident_from(n, full.to_ref())
    }
}

/// Uses the references to a full key's fields while traversing the route.
trait PlaceFrom<P, F> {
    type Kind0: KindFor<P>;
    type Target: KindFor<P>;
    fn vacant_from(n: &Node<Self::Kind0, P>, full: F) -> Option<bool>;
    fn insert_from(
        n: &mut Node<Self::Kind0, P>,
        full: F,
        node: Node<Self::Target, P>,
    ) -> Result<NodeIdent, Node<Self::Target, P>>;
    fn remove_from(n: &mut Node<Self::Kind0, P>, full: F) -> Option<Node<Self::Target, P>>;
    fn ident_from(n: &Node<Self::Kind0, P>, full: F) -> Option<NodeIdent>;
}
impl<K: KindFor<P>, P> PlaceFrom<P, List0> for (K, List0) {
    type Kind0 = K;
    type Target = K;
    fn vacant_from(_: &Node<K, P>, _: List0) -> Option<bool> {
        None
    }
    fn insert_from(
        _: &mut Node<K, P>,
        _: List0,
        node: Node<K, P>,
    ) -> Result<NodeIdent, Node<K, P>> {
        Err(node)
    }
    fn remove_from(_: &mut Node<K, P>, _: List0) -> Option<Node<K, P>> {
        None
    }
    fn ident_from(n: &Node<K, P>, _: List0) -> Option<NodeIdent> {
        Some(n.ident)
    }
}
impl<K: KindFor<P>, P, F, J> PlaceFrom<P, F> for (K, List1<J>)
where
    K::Children: ChildAt<J, P>,
    <K::Children as ChildIndex<J>>::Storage: SplitKeyRefs<F>,
{
    type Kind0 = K;
    type Target = KindAt<K::Children, J>;
    fn vacant_from(n: &Node<K, P>, full: F) -> Option<bool> {
        let (key, _) =
            <<K::Children as ChildIndex<J>>::Storage as SplitKeyRefs<F>>::split_key_refs(full);
        Some(
            <K::Children as ChildAt<J, P>>::store(&n.children)
                .find(&key)
                .is_none(),
        )
    }
    fn insert_from(
        n: &mut Node<K, P>,
        full: F,
        node: Node<Self::Target, P>,
    ) -> Result<NodeIdent, Node<Self::Target, P>> {
        let (key, _) =
            <<K::Children as ChildIndex<J>>::Storage as SplitKeyRefs<F>>::split_key_refs(full);
        <K::Children as ChildAt<J, P>>::store_mut(&mut n.children)
            .insert(key, node)
            .map(|_| n.ident)
            .map_err(|o| o.0)
    }
    fn remove_from(n: &mut Node<K, P>, full: F) -> Option<Node<Self::Target, P>> {
        let (key, _) =
            <<K::Children as ChildIndex<J>>::Storage as SplitKeyRefs<F>>::split_key_refs(full);
        let store = <K::Children as ChildAt<J, P>>::store_mut(&mut n.children);
        let h = store.find(&key)?;
        store.remove(h)
    }
    fn ident_from(n: &Node<K, P>, full: F) -> Option<NodeIdent> {
        let (key, _) =
            <<K::Children as ChildIndex<J>>::Storage as SplitKeyRefs<F>>::split_key_refs(full);
        let store = <K::Children as ChildAt<J, P>>::store(&n.children);
        store.find(&key).and_then(|h| store.get(h)).map(|c| c.ident)
    }
}
type Down<K, J> = KindAt<<K as crate::structure::NodeKind>::Children, J>;
type Rest<K, J, F> =
    <<<K as crate::structure::NodeKind>::Children as ChildIndex<J>>::Storage as SplitKeyRefs<F>>::Rest;
macro_rules! place_from_segment {
    (empty $empty:path) => {};
    (segment $krate:ident::list::List1; $tail:ident $value:ident; ($first:ident $field:ident)) => {
        place_from_segment!(@deeper J List1<J, List7<A, B, C, D, E, G, H, T>>;
            [A, B, C, D, E, G, H, T] [T: FullList,]);
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $field:ident) $(($item:ident $slot:ident))+
    ) => {
        place_from_segment!(@deeper J $krate::list::$shape<J, $($item,)+ $tail>;
            [$($item,)+ $tail] [$tail: FullList,]);
    };
    (@deeper $index:ident $shape:ty; [$($item:ident),+] [$($bounds:tt)*]) => {
        impl<K: KindFor<P>, P, KeyRefs, $index, $($item,)* Remaining> PlaceFrom<P, KeyRefs> for (K, $shape)
                where
                    $shape: NonEmpty<Tail = Remaining>,
                    $($bounds)*
            K::Children: ChildAt<$index, P>,
            <K::Children as ChildIndex<$index>>::Storage: SplitKeyRefs<KeyRefs>,
            (Down<K, $index>, Remaining): PlaceFrom<P, Rest<K, $index, KeyRefs>, Kind0 = Down<K, $index>>,
        {
            type Kind0 = K;
            type Target = <(Down<K, $index>, Remaining) as PlaceFrom<P, Rest<K, $index, KeyRefs>>>::Target;
            fn vacant_from(n: &Node<K, P>, full: KeyRefs) -> Option<bool> {
                let (key, rest) =
                    <<K::Children as ChildIndex<$index>>::Storage as SplitKeyRefs<KeyRefs>>::split_key_refs(full);
                let store = <K::Children as ChildAt<$index, P>>::store(&n.children);
                let child = store.find(&key).and_then(|h| store.get(h))?;
                <(Down<K, $index>, Remaining) as PlaceFrom<P, _>>::vacant_from(child, rest)
            }
            fn insert_from(
                n: &mut Node<K, P>,
                full: KeyRefs,
                node: Node<Self::Target, P>,
            ) -> Result<NodeIdent, Node<Self::Target, P>> {
                let (key, rest) =
                    <<K::Children as ChildIndex<$index>>::Storage as SplitKeyRefs<KeyRefs>>::split_key_refs(full);
                let store = <K::Children as ChildAt<$index, P>>::store_mut(&mut n.children);
                let Some(child) = store.find(&key).and_then(|h| store.get_mut(h)) else {
                    return Err(node);
                };
                <(Down<K, $index>, Remaining) as PlaceFrom<P, _>>::insert_from(child, rest, node)
            }
            fn remove_from(n: &mut Node<K, P>, full: KeyRefs) -> Option<Node<Self::Target, P>> {
                let (key, rest) =
                    <<K::Children as ChildIndex<$index>>::Storage as SplitKeyRefs<KeyRefs>>::split_key_refs(full);
                let store = <K::Children as ChildAt<$index, P>>::store_mut(&mut n.children);
                let child = store.find(&key).and_then(|h| store.get_mut(h))?;
                <(Down<K, $index>, Remaining) as PlaceFrom<P, _>>::remove_from(child, rest)
            }
            fn ident_from(n: &Node<K, P>, full: KeyRefs) -> Option<NodeIdent> {
                let (key, rest) =
                    <<K::Children as ChildIndex<$index>>::Storage as SplitKeyRefs<KeyRefs>>::split_key_refs(full);
                let store = <K::Children as ChildAt<$index, P>>::store(&n.children);
                let child = store.find(&key).and_then(|h| store.get(h))?;
                <(Down<K, $index>, Remaining) as PlaceFrom<P, _>>::ident_from(child, rest)
            }
        }
    };
}
for_list_shapes!(place_from_segment);
