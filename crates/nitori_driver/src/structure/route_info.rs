//! The key and node kinds described by a typed route.

use nitori_hetero::list::{FullList, List, List0, List1, NonEmpty, for_list_shapes};

use super::{ChildIndex, KindAt, NodeKind, StorageAt, route::FkStep};

/// The route from the kind `K` at full key `F`, for `(K, Route)`.
pub trait RouteInfo<F> {
    /// The destination's full key.
    type Key: Clone + PartialEq + 'static;
    /// Kinds on the route, root first and including the destination.
    type Kinds: List;
    /// Kinds on the route strictly above the destination.
    type Ancestors: List;
}

impl<K: NodeKind, F: Clone + PartialEq + 'static> RouteInfo<F> for (K, List0) {
    type Key = F;
    type Kinds = List1<K>;
    type Ancestors = List0;
}

type ChildKey<K, I, F> = <StorageAt<<K as NodeKind>::Children, I> as FkStep<F>>::Out;
type Rest<K, I, R> = (KindAt<<K as NodeKind>::Children, I>, R);

macro_rules! route_info_segment {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $field:ident) $(($item:ident $slot:ident))*
    ) => {
        impl<K: NodeKind, FullKey, I, $($item,)* $tail: FullList, Remaining> RouteInfo<FullKey>
                    for (K, $krate::list::$shape<I, $($item,)* $tail>)
        where
            $krate::list::$shape<I, $($item,)* $tail>: NonEmpty<Tail = Remaining>,
            K::Children: ChildIndex<I>,
            StorageAt<K::Children, I>: FkStep<FullKey>,
            Rest<K, I, Remaining>: RouteInfo<ChildKey<K, I, FullKey>>,
        {
            type Key = <Rest<K, I, Remaining> as RouteInfo<ChildKey<K, I, FullKey>>>::Key;
            type Kinds = < <Rest<K, I, Remaining> as RouteInfo<ChildKey<K, I, FullKey>>>::Kinds as List>::Prepended<K>;
            type Ancestors = < <Rest<K, I, Remaining> as RouteInfo<ChildKey<K, I, FullKey>>>::Ancestors as List>::Prepended<K>;
        }
    };
}
for_list_shapes!(route_info_segment);
