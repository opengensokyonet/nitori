//! Stores and route lookup for a node kind's segmented list of children.

use nitori_hetero::{
    list::{At, FullList, List0, List1, List2, List3, List4, List5, List6, List7},
    position::{In, Next},
    sum::{Sum0, Sum1, Sum2, Sum3, Sum4, Sum5, Sum6, Sum7},
};

use super::{
    Child, ChildAt, ChildIndex, ChildMut, ChildRef, ChildStorage, ChildStores, ChildViews, KindFor,
    Node, NodeIdent, Store, StoreOf,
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
    ($list:ident, $sum:ident; $(($kind:ident $store:ident $row:ident $variant:ident)),+) => {
        impl<P, $($kind: KindFor<P>, $store: ChildStorage,)+ R: FullChildStores<P>> ChildStores<P>
            for $list<$(Child<$kind, $store>,)+ R>
        {
            type Stores = $list<$($store::Store<Node<$kind, P>>,)+ R::Stores>;
        }

        impl<'a, P, $($kind: KindFor<P>, $store: ChildStorage,)+ R: FullChildViews<'a, P>>
            ChildViews<'a, P> for $list<$(Child<$kind, $store>,)+ R>
        where
            $($store::Store<Node<$kind, P>>: 'a,)+
            R::Stores: 'a,
        {
            type Read = $list<$(ChildRef<'a, $store, $kind, P>,)+ R::Read>;
            type Write = $list<$(ChildMut<'a, $store, $kind, P>,)+ R::Write>;

            fn read(stores: &'a Self::Stores) -> Self::Read {
                let $list($($row,)+ tail) = stores;
                $list($(ChildRef { store: $row },)+ R::read(tail))
            }

            fn write(stores: &'a mut Self::Stores) -> Self::Write {
                let $list($($row,)+ tail) = stores;
                $list($(ChildMut { store: $row },)+ R::write(tail))
            }
        }

        impl<P, $($kind, $store,)+ R> ChildAddresses<P> for $list<$(Child<$kind, $store>,)+ R>
        where
            $($kind: KindFor<P, Children: ChildAddresses<P>>, $store: ChildStorage,)+
            R: FullChildStores<P> + ChildAddresses<P>,
        {
            fn resolve(stores: &Self::Stores, key: &Self::KeyAddr) -> Option<Self::Addr> {
                let $list($($row,)+ tail) = stores;
                match key {
                    $($sum::$variant((key, route)) => {
                        let handle = $row.find(key)?;
                        let below = resolve_node($row.get(handle)?, route)?;
                        Some($sum::$variant((handle, below)))
                    },)+
                    $sum::Next(route) => R::resolve(tail, route).map($sum::Next),
                }
            }

            fn ident(stores: &Self::Stores, key: &Self::KeyAddr) -> Option<NodeIdent> {
                let $list($($row,)+ tail) = stores;
                match key {
                    $($sum::$variant((key, route)) => resolve_ident($row.get($row.find(key)?)?, route),)+
                    $sum::Next(route) => R::ident(tail, route),
                }
            }
        }
    };
}

store_segment!(List1, Sum1; (A Sa a V0));
store_segment!(List2, Sum2; (A Sa a V0), (B Sb b V1));
store_segment!(List3, Sum3; (A Sa a V0), (B Sb b V1), (C Sc c V2));
store_segment!(List4, Sum4; (A Sa a V0), (B Sb b V1), (C Sc c V2), (D Sd d V3));
store_segment!(List5, Sum5; (A Sa a V0), (B Sb b V1), (C Sc c V2), (D Sd d V3), (E Se e V4));
store_segment!(List6, Sum6; (A Sa a V0), (B Sb b V1), (C Sc c V2), (D Sd d V3), (E Se e V4), (F Sf f V5));
store_segment!(List7, Sum7; (A Sa a V0), (B Sb b V1), (C Sc c V2), (D Sd d V3), (E Se e V4), (F Sf f V5), (G Sg g V6));

impl<P, A, B, C, D, E, F, G, Sa, Sb, Sc, Sd, Se, Sf, Sg, R> FullChildStores<P>
    for List7<
        Child<A, Sa>,
        Child<B, Sb>,
        Child<C, Sc>,
        Child<D, Sd>,
        Child<E, Se>,
        Child<F, Sf>,
        Child<G, Sg>,
        R,
    >
where
    A: KindFor<P>,
    B: KindFor<P>,
    C: KindFor<P>,
    D: KindFor<P>,
    E: KindFor<P>,
    F: KindFor<P>,
    G: KindFor<P>,
    Sa: ChildStorage,
    Sb: ChildStorage,
    Sc: ChildStorage,
    Sd: ChildStorage,
    Se: ChildStorage,
    Sf: ChildStorage,
    Sg: ChildStorage,
    R: FullChildStores<P>,
{
}

impl<'a, P, A, B, C, D, E, F, G, Sa, Sb, Sc, Sd, Se, Sf, Sg, R> FullChildViews<'a, P>
    for List7<
        Child<A, Sa>,
        Child<B, Sb>,
        Child<C, Sc>,
        Child<D, Sd>,
        Child<E, Se>,
        Child<F, Sf>,
        Child<G, Sg>,
        R,
    >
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
    use nitori_hetero::list::List;
    use nitori_hetero::list::List0;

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
        Child<First, SlotVec<u32>>,
        Child<B, AtMostOne>,
        Child<C, AtMostOne>,
        Child<D, AtMostOne>,
        Child<E, AtMostOne>,
        Child<F, AtMostOne>,
        Child<G, AtMostOne>,
        Child<Last, SlotVec<u32>>,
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
