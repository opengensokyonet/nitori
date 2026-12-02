//! Child positions and addresses in a segmented list.

use nitori_hetero::{
    list::{FullList, List0, List1, List2, List3, List4, List5, List6, List7, NonEmpty},
    position::{In, Next},
    sum::{FullSum, Sum0, Sum1, Sum2, Sum3, Sum4, Sum5, Sum6, Sum7},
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
    ($list:ident, $sum:ident;
        ($head:ident $first:ident $zero:literal) $($slot:tt)*
    ) => {
        child_segment!(@list $list, $sum [$head];
            ($head $first $zero) $($slot)*);
        child_segment!(@indices $list, $sum [($head $first $zero) $($slot)*];
            ($head $first $zero) $($slot)*);
    };
    (@list $list:ident, $sum:ident [$head:ident];
        $(($entry:ident $variant:ident $index:literal))+
    ) => {
        impl<$($entry: ChildEntry,)+ R: FullChildList>
            ChildList for $list<$($entry,)+ R>
        {
            type Addr = $sum<$((EntryHandle<$entry>, Address<$entry::Kind>),)+ R::Addr>;
            type KeyAddr = $sum<$((EntryKey<$entry>, KeyRoute<$entry::Kind>),)+ R::KeyAddr>;
            type HeadKind = $head::Kind;
            type HeadStorage = $head::Storage;
            type Tail = <Self as NonEmpty>::Tail;
            type SegmentTail = R;

            fn splice(addr: &Self::Addr, prefix: &Self::Addr, levels: usize) -> Option<Self::Addr> {
                match (addr, prefix) {
                    $(
                        ($sum::$variant((_, below)), $sum::$variant((handle, from))) => {
                            Some($sum::$variant((*handle, if levels <= 1 {
                                *below
                            } else {
                                below.splice(from, levels - 1)?
                            })))
                        }
                    )+
                    ($sum::Next(addr), $sum::Next(prefix)) => {
                        R::splice(addr, prefix, levels).map($sum::Next)
                    }
                    _ => None,
                }
            }
        }

        impl<I, $($entry: ChildEntry,)+ R: FullChildList + ChildIndex<I>>
            ChildIndex<Next<I>> for $list<$($entry,)+ R>
        {
            type Kind = R::Kind;
            type Storage = R::Storage;

            fn inject(handle: <R::Storage as ChildStorage>::Handle, below: Address<R::Kind>) -> Self::Addr {
                $sum::Next(R::inject(handle, below))
            }

            fn project(addr: &Self::Addr) -> Option<(<R::Storage as ChildStorage>::Handle, Address<R::Kind>)> {
                match addr {
                    $sum::Next(tail) => R::project(tail),
                    _ => None,
                }
            }

            fn inject_key(key: <R::Storage as ChildStorage>::Key, below: KeyRoute<R::Kind>) -> Self::KeyAddr {
                $sum::Next(R::inject_key(key, below))
            }

            fn project_key(addr: &Self::KeyAddr) -> Option<(&<R::Storage as ChildStorage>::Key, &KeyRoute<R::Kind>)> {
                match addr {
                    $sum::Next(tail) => R::project_key(tail),
                    _ => None,
                }
            }
        }

        impl<CK, I, $($entry: ChildEntry,)+ R: FullChildList + ChildOfKind<CK, I>>
            ChildOfKind<CK, Next<I>> for $list<$($entry,)+ R> {}

        child_segment!(@full $list; $(($entry))+);
    };
    (@full List7; $(($entry:ident))+) => {
        impl<$($entry: ChildEntry,)+ R: FullChildList> FullChildList
            for List7<$($entry,)+ R> {}
    };
    (@full $list:ident; $($slot:tt)+) => {};
    (@indices $list:ident, $sum:ident $all:tt; $($slot:tt)+) => {
        $(child_segment!(@index $list, $sum $all; $slot);)+
    };
    (@index $list:ident, $sum:ident
        [$(($entry:ident $variant:ident $index:literal))+];
        ($target:ident $selected:ident $position:literal)
    ) => {
        impl<$($entry: ChildEntry,)+ R: FullChildList>
            ChildIndex<In<$position>> for $list<$($entry,)+ R>
        {
            type Kind = $target::Kind;
            type Storage = $target::Storage;

            fn inject(handle: EntryHandle<$target>, below: Address<$target::Kind>) -> Self::Addr {
                $sum::$selected((handle, below))
            }

            fn project(addr: &Self::Addr) -> Option<(EntryHandle<$target>, Address<$target::Kind>)> {
                match addr {
                    $sum::$selected(entry) => Some(*entry),
                    _ => None,
                }
            }

            fn inject_key(key: EntryKey<$target>, below: KeyRoute<$target::Kind>) -> Self::KeyAddr {
                $sum::$selected((key, below))
            }

            fn project_key(addr: &Self::KeyAddr) -> Option<(&EntryKey<$target>, &KeyRoute<$target::Kind>)> {
                match addr {
                    $sum::$selected((key, below)) => Some((key, below)),
                    _ => None,
                }
            }
        }

        impl<$($entry: ChildEntry,)+ R: FullChildList>
            ChildOfKind<$target::Kind, In<$position>> for $list<$($entry,)+ R> {}
    };
}

child_segment!(List1, Sum1; (A V0 0));
child_segment!(List2, Sum2; (A V0 0) (B V1 1));
child_segment!(List3, Sum3; (A V0 0) (B V1 1) (C V2 2));
child_segment!(List4, Sum4; (A V0 0) (B V1 1) (C V2 2) (D V3 3));
child_segment!(List5, Sum5; (A V0 0) (B V1 1) (C V2 2) (D V3 3) (E V4 4));
child_segment!(List6, Sum6; (A V0 0) (B V1 1) (C V2 2) (D V3 3) (E V4 4) (F V5 5));
child_segment!(List7, Sum7; (A V0 0) (B V1 1) (C V2 2) (D V3 3) (E V4 4) (F V5 5) (G V6 6));

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use nitori_hetero::list::List;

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
