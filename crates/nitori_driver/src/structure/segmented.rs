//! Child positions and addresses in a segmented list.

use nitori_hetero::{
    for_list_sum_shapes,
    list::{FullList, List0, NonEmpty},
    position::{In, Next},
    sum::{FullSum, Sum0},
};

use super::{
    Address, ChildEntry, ChildIndex, ChildList, ChildOfKind, ChildStorage, KeyRoute, NoChild,
};

/// A child list segment that can be the tail of another segment.
pub(super) trait FullChildList:
    FullList + ChildList<Addr: FullSum, KeyAddr: FullSum>
{
}

impl ChildList for List0 {
    type Addr = Sum0;
    type KeyAddr = Sum0;
    type HeadKind = NoChild;
    type HeadStorage = NoChild;
    type Tail = Self;
    type SegmentTail = Self;

    fn splice(addr: &Sum0, _: &Sum0, _: usize) -> Option<Sum0> {
        match *addr {}
    }
}

impl FullChildList for List0 {}

type EntryHandle<E> = <<E as ChildEntry>::Storage as ChildStorage>::Handle;
type EntryKey<E> = <<E as ChildEntry>::Storage as ChildStorage>::Key;

macro_rules! child_segment {
    (empty $empty_list:path, $empty_sum:path) => {};
    (segment $klist:ident::list::$list:ident, $ksum:ident::sum::$sum:ident;
        $r:ident $tail:ident, $s:ident $next:ident;
        ($head:ident $first_sum:ident $first_row:ident $first_variant:ident $zero:literal)
        $(($entry:ident $sum_ty:ident $row:ident $variant:ident $index:literal))*
    ) => {
        child_segment!(@list $klist, $list, $ksum, $sum, $r, $next [$head];
            ($head $first_variant $zero) $(($entry $variant $index))*);
        child_segment!(@indices $klist, $list, $ksum, $sum, $r [($head $first_variant $zero) $(($entry $variant $index))*];
            ($head $first_variant $zero) $(($entry $variant $index))*);
    };
    (@list $klist:ident, $list:ident, $ksum:ident, $sum:ident, $r:ident, $next:ident [$head:ident];
        $(($entry:ident $variant:ident $index:literal))+
    ) => {
        impl<$($entry: ChildEntry,)+ $r: FullChildList>
            ChildList for $klist::list::$list<$($entry,)+ $r>
        {
            type Addr = $ksum::sum::$sum<$((EntryHandle<$entry>, Address<$entry::Kind>),)+ $r::Addr>;
            type KeyAddr = $ksum::sum::$sum<$((EntryKey<$entry>, KeyRoute<$entry::Kind>),)+ $r::KeyAddr>;
            type HeadKind = $head::Kind;
            type HeadStorage = $head::Storage;
            type Tail = <Self as NonEmpty>::Tail;
            type SegmentTail = $r;

            fn splice(addr: &Self::Addr, prefix: &Self::Addr, levels: usize) -> Option<Self::Addr> {
                match (addr, prefix) {
                    $(
                        ($ksum::sum::$sum::$variant((_, below)), $ksum::sum::$sum::$variant((handle, from))) => {
                            Some($ksum::sum::$sum::$variant((*handle, if levels <= 1 {
                                *below
                            } else {
                                below.splice(from, levels - 1)?
                            })))
                        }
                    )+
                    ($ksum::sum::$sum::$next(addr), $ksum::sum::$sum::$next(prefix)) => {
                        $r::splice(addr, prefix, levels).map($ksum::sum::$sum::$next)
                    }
                    _ => None,
                }
            }
        }

        impl<I, $($entry: ChildEntry,)+ $r: FullChildList + ChildIndex<I>>
            ChildIndex<Next<I>> for $klist::list::$list<$($entry,)+ $r>
        {
            type Kind = $r::Kind;
            type Storage = $r::Storage;

            fn inject(handle: <$r::Storage as ChildStorage>::Handle, below: Address<$r::Kind>) -> Self::Addr {
                $ksum::sum::$sum::$next($r::inject(handle, below))
            }

            fn project(addr: &Self::Addr) -> Option<(<$r::Storage as ChildStorage>::Handle, Address<$r::Kind>)> {
                match addr {
                    $ksum::sum::$sum::$next(tail) => $r::project(tail),
                    _ => None,
                }
            }

            fn inject_key(key: <$r::Storage as ChildStorage>::Key, below: KeyRoute<$r::Kind>) -> Self::KeyAddr {
                $ksum::sum::$sum::$next($r::inject_key(key, below))
            }

            fn project_key(addr: &Self::KeyAddr) -> Option<(&<$r::Storage as ChildStorage>::Key, &KeyRoute<$r::Kind>)> {
                match addr {
                    $ksum::sum::$sum::$next(tail) => $r::project_key(tail),
                    _ => None,
                }
            }
        }

        impl<CK, I, $($entry: ChildEntry,)+ $r: FullChildList + ChildOfKind<CK, I>>
            ChildOfKind<CK, Next<I>> for $klist::list::$list<$($entry,)+ $r> {}

        child_segment!(@full $klist, $list, $r; $(($entry))+);
    };
    (@full $klist:ident, List7, $r:ident; $(($entry:ident))+) => {
        impl<$($entry: ChildEntry,)+ $r: FullChildList> FullChildList
            for $klist::list::List7<$($entry,)+ $r> {}
    };
    (@full $klist:ident, $list:ident, $r:ident; $($slot:tt)+) => {};
    (@indices $klist:ident, $list:ident, $ksum:ident, $sum:ident, $r:ident $all:tt; $($slot:tt)+) => {
        $(child_segment!(@index $klist, $list, $ksum, $sum, $r $all; $slot);)+
    };
    (@index $klist:ident, $list:ident, $ksum:ident, $sum:ident, $r:ident
        [$(($entry:ident $variant:ident $index:literal))+];
        ($target:ident $selected:ident $position:literal)
    ) => {
        impl<$($entry: ChildEntry,)+ $r: FullChildList>
            ChildIndex<In<$position>> for $klist::list::$list<$($entry,)+ $r>
        {
            type Kind = $target::Kind;
            type Storage = $target::Storage;

            fn inject(handle: EntryHandle<$target>, below: Address<$target::Kind>) -> Self::Addr {
                $ksum::sum::$sum::$selected((handle, below))
            }

            fn project(addr: &Self::Addr) -> Option<(EntryHandle<$target>, Address<$target::Kind>)> {
                match addr {
                    $ksum::sum::$sum::$selected(entry) => Some(*entry),
                    _ => None,
                }
            }

            fn inject_key(key: EntryKey<$target>, below: KeyRoute<$target::Kind>) -> Self::KeyAddr {
                $ksum::sum::$sum::$selected((key, below))
            }

            fn project_key(addr: &Self::KeyAddr) -> Option<(&EntryKey<$target>, &KeyRoute<$target::Kind>)> {
                match addr {
                    $ksum::sum::$sum::$selected((key, below)) => Some((key, below)),
                    _ => None,
                }
            }
        }

        impl<$($entry: ChildEntry,)+ $r: FullChildList>
            ChildOfKind<$target::Kind, In<$position>> for $klist::list::$list<$($entry,)+ $r> {}
    };
}

for_list_sum_shapes!(child_segment);

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use nitori_hetero::{
        list::List,
        sum::{Sum2, Sum7},
    };

    use super::*;
    use crate::structure::{AtMostOne, End, KeyAddress, NodeKind, PathFrom, SlotVec, Step};

    struct Leaf<const N: usize>;
    impl<const N: usize> NodeKind for Leaf<N> {
        type Children = List0;
    }

    struct Branch;
    impl NodeKind for Branch {
        type Children = List![SlotVec<u16, Leaf<8>>, SlotVec<u16, Leaf<9>>];
    }

    struct Root;
    impl NodeKind for Root {
        type Children = List![
            AtMostOne<Leaf<0>>,
            AtMostOne<Leaf<1>>,
            AtMostOne<Leaf<2>>,
            AtMostOne<Leaf<3>>,
            AtMostOne<Leaf<4>>,
            AtMostOne<Leaf<5>>,
            AtMostOne<Leaf<6>>,
            AtMostOne<Leaf<7>>,
            SlotVec<String, Branch>,
        ];
    }

    type BranchAt = Next<In<6>>;

    #[test]
    fn key_address_infers_child_across_segments() {
        let child = KeyAddress::<Branch, Branch>::child::<Leaf<9>, _>(13);
        let address =
            KeyAddress::<Root, Root>::below::<Branch, _, _>(String::from("branch"), child);
        let route = address.route().below_here().unwrap();
        let (key, below) =
            <<Root as NodeKind>::Children as ChildIndex<BranchAt>>::project_key(route).unwrap();
        assert_eq!(key, "branch");
        let tail = below.below_here().unwrap();
        let (key, end) =
            <<Branch as NodeKind>::Children as ChildIndex<In<1>>>::project_key(tail).unwrap();
        assert_eq!(*key, 13);
        assert!(end.below_here().is_none());
        assert!(<<Branch as NodeKind>::Children as ChildIndex<In<0>>>::project_key(tail).is_none());
        assert!(matches!(route, Sum2::Next(Sum7::V6(_))));
    }

    #[test]
    fn splice_changes_handles_at_the_selected_tree_levels() {
        type LeafAt = In<1>;
        let address = |parent, leaf| {
            let path = Step::<BranchAt, _, _>::new(parent, Step::<LeafAt, _, _>::new(leaf, End));
            <_ as PathFrom<Root>>::address(&path)
        };
        let current = address(3, 5);
        let new = address(4, 7);
        assert_eq!(current.splice(&new, 1), Some(address(4, 5)));
        assert_eq!(current.splice(&new, 2), Some(new));
        assert_eq!(current.splice(&new, 3), None);

        let other = Step::<BranchAt, _, _>::new(4, Step::<In<0>, _, _>::new(7, End));
        let other = <_ as PathFrom<Root>>::address(&other);
        assert_eq!(current.splice(&other, 1), Some(address(4, 5)));
        assert_eq!(current.splice(&other, 2), None);
    }
}
