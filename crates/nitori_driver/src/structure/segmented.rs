//! Child positions and addresses in a segmented list.

use nitori_hetero::{
    list::{FullList, List0, List1, List2, List3, List4, List5, List6, List7, NonEmpty},
    position::{In, Next},
    sum::{FullSum, Sum0, Sum1, Sum2, Sum3, Sum4, Sum5, Sum6, Sum7},
};

use super::{
    Address, Child, ChildIndex, ChildList, ChildOfKind, ChildStorage, KeyRoute, NoChild, NodeKind,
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

macro_rules! child_segment {
    ($list:ident, $sum:ident;
        ($head:ident $head_store:ident $first:ident $zero:literal) $($slot:tt)*
    ) => {
        child_segment!(@list $list, $sum [$head $head_store];
            ($head $head_store $first $zero) $($slot)*);
        child_segment!(@indices $list, $sum [($head $head_store $first $zero) $($slot)*];
            ($head $head_store $first $zero) $($slot)*);
    };
    (@list $list:ident, $sum:ident [$head:ident $head_store:ident];
        $(($kind:ident $storage:ident $variant:ident $index:literal))+
    ) => {
        impl<$($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList>
            ChildList for $list<$(Child<$kind, $storage>,)+ R>
        {
            type Addr = $sum<$(($storage::Handle, Address<$kind>),)+ R::Addr>;
            type KeyAddr = $sum<$(($storage::Key, KeyRoute<$kind>),)+ R::KeyAddr>;
            type HeadKind = $head;
            type HeadStorage = $head_store;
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

        impl<I, $($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList + ChildIndex<I>>
            ChildIndex<Next<I>> for $list<$(Child<$kind, $storage>,)+ R>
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

        impl<CK, I, $($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList + ChildOfKind<CK, I>>
            ChildOfKind<CK, Next<I>> for $list<$(Child<$kind, $storage>,)+ R> {}

        child_segment!(@full $list; $(($kind $storage))+);
    };
    (@full List7; $(($kind:ident $storage:ident))+) => {
        impl<$($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList> FullChildList
            for List7<$(Child<$kind, $storage>,)+ R> {}
    };
    (@full $list:ident; $($slot:tt)+) => {};
    (@indices $list:ident, $sum:ident $all:tt; $($slot:tt)+) => {
        $(child_segment!(@index $list, $sum $all; $slot);)+
    };
    (@index $list:ident, $sum:ident
        [$(($kind:ident $storage:ident $variant:ident $index:literal))+];
        ($target:ident $target_store:ident $selected:ident $position:literal)
    ) => {
        impl<$($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList>
            ChildIndex<In<$position>> for $list<$(Child<$kind, $storage>,)+ R>
        {
            type Kind = $target;
            type Storage = $target_store;

            fn inject(handle: $target_store::Handle, below: Address<$target>) -> Self::Addr {
                $sum::$selected((handle, below))
            }

            fn project(addr: &Self::Addr) -> Option<($target_store::Handle, Address<$target>)> {
                match addr {
                    $sum::$selected(entry) => Some(*entry),
                    _ => None,
                }
            }

            fn inject_key(key: $target_store::Key, below: KeyRoute<$target>) -> Self::KeyAddr {
                $sum::$selected((key, below))
            }

            fn project_key(addr: &Self::KeyAddr) -> Option<(&$target_store::Key, &KeyRoute<$target>)> {
                match addr {
                    $sum::$selected((key, below)) => Some((key, below)),
                    _ => None,
                }
            }
        }

        impl<$($kind: NodeKind, $storage: ChildStorage,)+ R: FullChildList>
            ChildOfKind<$target, In<$position>> for $list<$(Child<$kind, $storage>,)+ R> {}
    };
}

child_segment!(List1, Sum1; (A SA V0 0));
child_segment!(List2, Sum2; (A SA V0 0) (B SB V1 1));
child_segment!(List3, Sum3; (A SA V0 0) (B SB V1 1) (C SC V2 2));
child_segment!(List4, Sum4; (A SA V0 0) (B SB V1 1) (C SC V2 2) (D SD V3 3));
child_segment!(List5, Sum5; (A SA V0 0) (B SB V1 1) (C SC V2 2) (D SD V3 3) (E SE V4 4));
child_segment!(List6, Sum6; (A SA V0 0) (B SB V1 1) (C SC V2 2) (D SD V3 3) (E SE V4 4) (F SF V5 5));
child_segment!(List7, Sum7; (A SA V0 0) (B SB V1 1) (C SC V2 2) (D SD V3 3) (E SE V4 4) (F SF V5 5) (G SG V6 6));

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use nitori_hetero::list::List;

    use super::*;
    use crate::structure::{AtMostOne, End, KeyAddress, PathFrom, SlotVec, Step};

    struct Leaf<const N: usize>;
    impl<const N: usize> NodeKind for Leaf<N> {
        type Children = List0;
    }

    struct Branch;
    impl NodeKind for Branch {
        type Children = List![Child<Leaf<8>, SlotVec<u16>>, Child<Leaf<9>, SlotVec<u16>>];
    }

    struct Root;
    impl NodeKind for Root {
        type Children = List![
            Child<Leaf<0>, AtMostOne>,
            Child<Leaf<1>, AtMostOne>,
            Child<Leaf<2>, AtMostOne>,
            Child<Leaf<3>, AtMostOne>,
            Child<Leaf<4>, AtMostOne>,
            Child<Leaf<5>, AtMostOne>,
            Child<Leaf<6>, AtMostOne>,
            Child<Leaf<7>, AtMostOne>,
            Child<Branch, SlotVec<String>>,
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
