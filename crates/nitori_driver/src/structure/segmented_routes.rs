//! Kind enumeration and routes through segmented child lists.

use core::marker::PhantomData;

use nitori_hetero::{
    list::{Concat, List, List0, List1, List2, List3, List4, List5, List6, List7},
    position::{In, Next},
};

use super::{
    ChildEntry, ChildIndex,
    route::{Locate, LocateIn},
    segmented::FullChildList,
};
use crate::{
    call::__pack::{AllKinds, FindInKids, FindKind, HasKind, KidKinds},
    id::{False, True},
};

/// The child at position `I`, followed by the route below that child.
#[doc(hidden)]
pub struct AtChild<I, Inner>(PhantomData<fn() -> (I, Inner)>);

impl<L, I, Inner, Children> LocateIn<L, AtChild<I, Inner>> for Children
where
    Children: List + ChildIndex<I, Kind: Locate<L, Inner>>,
{
    type Route = <<Children::Kind as Locate<L, Inner>>::Route as List>::Prepended<I>;
}

impl KidKinds for List0 {
    type Kinds = List0;
}

/// Prepends a segment of child subtrees to the remaining kinds.
#[doc(hidden)]
pub trait AppendDescendants<Rest: List> {
    /// The kinds in preorder.
    type Kinds: List;
}

impl<Rest: List> AppendDescendants<Rest> for () {
    type Kinds = Rest;
}

impl<K: AllKinds, Tail: AppendDescendants<Rest>, Rest: List> AppendDescendants<Rest> for (K, Tail)
where
    K::Kinds: Concat<Tail::Kinds>,
{
    type Kinds = <K::Kinds as Concat<Tail::Kinds>>::Output;
}

macro_rules! descendant_slots {
    () => { () };
    ($entry:ident $($rest:ident)*) => { ($entry::Kind, descendant_slots!($($rest)*)) };
}

/// Searches the slots of one segment before continuing into its tail.
#[doc(hidden)]
pub trait FindSegmentKid<K, Tail> {
    /// The child position and the route below it.
    type I;
}

impl<K, Tail, I, Inner> FindSegmentKid<K, Tail> for ()
where
    Tail: FindInKids<K, I = AtChild<I, Inner>>,
{
    type I = AtChild<Next<I>, Inner>;
}

impl<K, Tail, C, I, Rest> FindSegmentKid<K, Tail> for (C, I, Rest)
where
    C: HasKind<K, Out: PickSegmentKid<K, Tail, (C, I, Rest)>>,
{
    type I = <C::Out as PickSegmentKid<K, Tail, (C, I, Rest)>>::I;
}

/// Chooses a slot by whether its subtree contains the kind.
#[doc(hidden)]
pub trait PickSegmentKid<K, Tail, Slot> {
    /// The child position and the route below it.
    type I;
}

impl<K, Tail, C: FindKind<K>, I, Rest> PickSegmentKid<K, Tail, (C, I, Rest)> for True {
    type I = AtChild<I, C::Il>;
}

impl<K, Tail, C, I, Rest: FindSegmentKid<K, Tail>> PickSegmentKid<K, Tail, (C, I, Rest)> for False {
    type I = Rest::I;
}

macro_rules! segment_slots {
    () => { () };
    (($entry:ident $index:literal) $($rest:tt)*) => {
        ($entry::Kind, In<$index>, segment_slots!($($rest)*))
    };
}

macro_rules! segment_routes {
    ($list:ident; $(($entry:ident $index:literal))+) => {
        impl<$($entry: ChildEntry,)+ R: FullChildList + KidKinds>
            KidKinds for $list<$($entry,)+ R>
        where
            descendant_slots!($($entry)+): AppendDescendants<R::Kinds>,
        {
            type Kinds = <descendant_slots!($($entry)+) as AppendDescendants<R::Kinds>>::Kinds;
        }

        impl<K, $($entry: ChildEntry,)+ R: FullChildList>
            FindInKids<K> for $list<$($entry,)+ R>
        where
            segment_slots!($(($entry $index))+): FindSegmentKid<K, R>,
        {
            type I = <segment_slots!($(($entry $index))+) as FindSegmentKid<K, R>>::I;
        }
    };
}

segment_routes!(List1; (A 0));
segment_routes!(List2; (A 0) (B 1));
segment_routes!(List3; (A 0) (B 1) (C 2));
segment_routes!(List4; (A 0) (B 1) (C 2) (D 3));
segment_routes!(List5; (A 0) (B 1) (C 2) (D 3) (E 4));
segment_routes!(List6; (A 0) (B 1) (C 2) (D 3) (E 4) (F 5));
segment_routes!(List7; (A 0) (B 1) (C 2) (D 3) (E 4) (F 5) (G 6));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        id::Numbered,
        structure::{
            AtMostOne, KeyAddress, NodeKind, SlotVec,
            route::{AddressOf, InKid, IsSelf},
        },
    };

    macro_rules! leaf_kinds {
        ($($kind:ident),+) => {
            $(
                #[derive(Numbered)]
                struct $kind;

                impl NodeKind for $kind {
                    type Children = List0;
                }
            )+
        };
    }

    leaf_kinds!(A, B, C, D, E, F, G, H, Early, Late);

    #[derive(Numbered)]
    struct Branch;
    impl NodeKind for Branch {
        type Children = List![AtMostOne<Early>, SlotVec<u16, Late>];
    }

    #[derive(Numbered)]
    struct Root;
    impl NodeKind for Root {
        type Children = List![
            AtMostOne<A>,
            AtMostOne<B>,
            AtMostOne<C>,
            AtMostOne<D>,
            AtMostOne<E>,
            AtMostOne<F>,
            SlotVec<u32, Branch>,
            AtMostOne<G>,
            AtMostOne<H>,
        ];
    }

    #[test]
    fn kind_enumeration_keeps_preorder_across_segments() {
        fn check<
            K: AllKinds<
                Kinds = nitori_hetero::List![Root, A, B, C, D, E, F, Branch, Early, Late, G, H],
            >,
        >() {
        }
        check::<Root>();
    }

    #[test]
    fn kind_search_keeps_tree_levels_separate_from_list_segments() {
        type Il = InKid<AtChild<Next<In<4>>, InKid<AtChild<In<1>, IsSelf>>>>;
        type Route = List![Next<In<4>>, In<1>];
        fn check<K>()
        where
            K: FindKind<Late, Il = Il>
                + Locate<Late, Il, Route = Route>
                + FindKind<B, Il = InKid<AtChild<In<1>, IsSelf>>>,
        {
        }
        check::<Root>();

        let actual = <(Root, Route) as AddressOf<_>>::address(&nitori_hetero::list![17u32, 8u16]);
        let expected =
            KeyAddress::<Root, Root>::below::<Branch, _, _>(17, KeyAddress::child::<Late, _>(8));
        assert_eq!(actual, expected);
    }
}
