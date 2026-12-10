//! Stores and route lookup for a node kind's segmented list of children.

use nitori_hetero::{
    for_list_sum_shapes,
    list::{At, FullList, List0, List7},
    position::{In, Next},
    sum::Sum0,
};

use super::{
    ChildAt, ChildEntry, ChildIndex, ChildMut, ChildRef, ChildStorage, ChildStores, ChildViews,
    KindFor, Node, NodeIdent, Store, StoreOf,
    address::{ChildAddresses, resolve_ident, resolve_node},
    segmented::FullChildList,
};

trait FullChildStores<P>: FullChildList + ChildStores<P, Stores: FullList> {}

trait FullChildViews<'a, P>:
    FullChildStores<P> + ChildViews<'a, P, Read: FullList, Write: FullList>
{
}

impl<P> ChildStores<P> for List0 {
    type Stores = List0;
}
impl<P> FullChildStores<P> for List0 {}

impl<'a, P> ChildViews<'a, P> for List0 {
    type Read = List0;
    type Write = List0;

    fn read(_: &List0) -> List0 {
        List0
    }

    fn write(_: &mut List0) -> List0 {
        List0
    }
}
impl<'a, P> FullChildViews<'a, P> for List0 {}

impl<P> ChildAddresses<P> for List0 {
    fn resolve(_: &List0, key: &Sum0) -> Option<Sum0> {
        match *key {}
    }

    fn ident(_: &List0, key: &Sum0) -> Option<NodeIdent> {
        match *key {}
    }
}

macro_rules! store_segment {
    (empty $empty_list:path, $empty_sum:path) => {};
    (segment $klist:ident::list::$list:ident, $ksum:ident::sum::$sum:ident;
        $r:ident $tail:ident, $s:ident $next:ident;
        $(($entry:ident $sum_ty:ident $row:ident $variant:ident $index:literal))+
    ) => {
        impl<P, $($entry: ChildEntry<Kind: KindFor<P>>,)+ $r: FullChildStores<P>> ChildStores<P>
            for $klist::list::$list<$($entry,)+ $r>
        {
            type Stores = $klist::list::$list<$(StoreOf<$entry::Storage, Node<$entry::Kind, P>>,)+ $r::Stores>;
        }

        impl<'a, P, $($entry: ChildEntry<Kind: KindFor<P>>,)+ $r: FullChildViews<'a, P>>
            ChildViews<'a, P> for $klist::list::$list<$($entry,)+ $r>
        where
            $(StoreOf<$entry::Storage, Node<$entry::Kind, P>>: 'a,)+
            $r::Stores: 'a,
        {
            type Read = $klist::list::$list<$(ChildRef<'a, $entry::Storage, $entry::Kind, P>,)+ $r::Read>;
            type Write = $klist::list::$list<$(ChildMut<'a, $entry::Storage, $entry::Kind, P>,)+ $r::Write>;

            fn read(stores: &'a Self::Stores) -> Self::Read {
                let $klist::list::$list($($row,)+ $tail) = stores;
                $klist::list::$list($(ChildRef { store: $row },)+ $r::read($tail))
            }

            fn write(stores: &'a mut Self::Stores) -> Self::Write {
                let $klist::list::$list($($row,)+ $tail) = stores;
                $klist::list::$list($(ChildMut { store: $row },)+ $r::write($tail))
            }
        }

        impl<P, $($entry,)+ $r> ChildAddresses<P> for $klist::list::$list<$($entry,)+ $r>
        where
            $($entry: ChildEntry<Kind: KindFor<P, Children: ChildAddresses<P>>>,)+
            $r: FullChildStores<P> + ChildAddresses<P>,
        {
            fn resolve(stores: &Self::Stores, key: &Self::KeyAddr) -> Option<Self::Addr> {
                let $klist::list::$list($($row,)+ $tail) = stores;
                match key {
                    $($ksum::sum::$sum::$variant((key, route)) => {
                        let handle = $row.find(key)?;
                        let below = resolve_node($row.get(handle)?, route)?;
                        Some($ksum::sum::$sum::$variant((handle, below)))
                    },)+
                    $ksum::sum::$sum::$next(route) => $r::resolve($tail, route).map($ksum::sum::$sum::$next),
                }
            }

            fn ident(stores: &Self::Stores, key: &Self::KeyAddr) -> Option<NodeIdent> {
                let $klist::list::$list($($row,)+ $tail) = stores;
                match key {
                    $($ksum::sum::$sum::$variant((key, route)) => resolve_ident($row.get($row.find(key)?)?, route),)+
                    $ksum::sum::$sum::$next(route) => $r::ident($tail, route),
                }
            }
        }
    };
}

for_list_sum_shapes!(store_segment);

impl<P, A, B, C, D, E, F, G, R> FullChildStores<P> for List7<A, B, C, D, E, F, G, R>
where
    A: ChildEntry<Kind: KindFor<P>>,
    B: ChildEntry<Kind: KindFor<P>>,
    C: ChildEntry<Kind: KindFor<P>>,
    D: ChildEntry<Kind: KindFor<P>>,
    E: ChildEntry<Kind: KindFor<P>>,
    F: ChildEntry<Kind: KindFor<P>>,
    G: ChildEntry<Kind: KindFor<P>>,
    R: FullChildStores<P>,
{
}

impl<'a, P, A, B, C, D, E, F, G, R> FullChildViews<'a, P> for List7<A, B, C, D, E, F, G, R>
where
    Self: FullChildStores<P> + ChildViews<'a, P, Read: FullList, Write: FullList>,
    R: FullList,
{
}

macro_rules! child_at {
    ([$($index_args:tt)*] [$index:ty]) => {
        impl<P, K, S, Children, $($index_args)*> ChildAt<$index, P> for Children
        where
            K: KindFor<P>,
            S: ChildStorage,
            Children: ChildStores<P> + ChildIndex<$index, Kind = K, Storage = S>,
            Children::Stores: At<$index, Item = StoreOf<S, Node<K, P>>>,
        {
            fn store(stores: &Self::Stores) -> &StoreOf<S, Node<K, P>> {
                stores.at()
            }

            fn store_mut(stores: &mut Self::Stores) -> &mut StoreOf<S, Node<K, P>> {
                stores.at_mut()
            }
        }
    };
}
child_at!([const N: usize] [In<N>]);
child_at!([I] [Next<I>]);

#[cfg(test)]
mod tests {
    use nitori_hetero::{
        list::{List, List0},
        sum::{Sum1, Sum7},
    };

    use crate::structure::{AtMostOne, KeyAddress, NodeKind, SlotVec};

    use super::*;

    macro_rules! leaf {
        ($($kind:ident),+) => {$(
            struct $kind;

            impl NodeKind for $kind {
                type Children = List0;
            }
        )+};
    }

    leaf!(First, B, C, D, E, F, G, Last);

    type Children = List![
        SlotVec<u32, First>,
        AtMostOne<B>,
        AtMostOne<C>,
        AtMostOne<D>,
        AtMostOne<E>,
        AtMostOne<F>,
        AtMostOne<G>,
        SlotVec<u32, Last>,
    ];

    struct Root;
    impl NodeKind for Root {
        type Children = Children;
    }

    #[test]
    fn resolves_and_mutates_stores_across_the_segment_boundary() {
        type LastPosition = Next<In<6>>;

        let mut root = Node::<Root, List0>::new(List0);
        let first = <Children as ChildAt<In<0>, List0>>::store_mut(&mut root.children);
        assert_eq!(first.insert(8, Node::new(List0)).ok(), Some(0));

        let last = <Children as ChildAt<LastPosition, List0>>::store_mut(&mut root.children);
        assert_eq!(last.insert(3, Node::new(List0)).ok(), Some(0));

        let first = KeyAddress::<Root, Root>::child::<First, _>(8);
        let last = KeyAddress::<Root, Root>::child::<Last, _>(3);
        let first_address = resolve_node(&root, first.route()).unwrap();
        let last_address = resolve_node(&root, last.route()).unwrap();
        assert!(matches!(first_address.below_here(), Some(Sum1::V0((0, _)))));
        assert!(matches!(
            last_address.below_here(),
            Some(Sum1::Next(Sum7::V6((0, _))))
        ));
        assert_ne!(
            resolve_ident(&root, first.route()),
            resolve_ident(&root, last.route())
        );

        let store = <Children as ChildAt<LastPosition, List0>>::store_mut(&mut root.children);
        assert!(store.remove(0).is_some());
        assert!(resolve_node(&root, last.route()).is_none());
        assert!(resolve_node(&root, first.route()).is_some());
    }
}
