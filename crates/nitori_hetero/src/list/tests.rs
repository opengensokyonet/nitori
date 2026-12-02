use super::select::{Pluck, Removed, Retype};
use super::*;
use crate::position::{In, Next};

#[derive(Debug, Eq, PartialEq)]
struct Item<const N: u8>(u8);

fn prepend<L: List, T>(list: L, item: T) -> L::Prepended<T> {
    list.prepend(item)
}

#[test]
fn shapes_at_segment_boundaries() {
    let empty: List0 = list![];
    let single: List1<u8> = prepend(empty, 1);
    type Seven = List7<u8, u8, u8, u8, u8, u8, u8>;
    let seven: Seven = list![1, 2, 3, 4, 5, 6, 7];
    let eight: List1<u8, Seven> = prepend(seven, 0);
    let list_pat![first, _, _, _, _, _, _, last] = eight;
    assert_eq!((first, last), (0, 7));

    assert_eq!(single.append(2u16), list![1, 2u16]);
    assert_eq!(seven.append(8u16), list![1, 2, 3, 4, 5, 6, 7, 8u16]);
    assert_eq!(eight.append(8u16), list![0, 1, 2, 3, 4, 5, 6, 7, 8u16]);
    assert_eq!(<List![u8, u8, u8, u8, u8, u8, u8, u8]>::LEN, 8);
}

#[test]
fn positional_and_inferred_access() {
    let mut values = list![true, Item::<0>(0), 2u16, 'x', 4u8, 5i8, 6i32, Item::<1>(7)];
    assert_eq!(Lookup::<Item<0>, _>::get(&values), &Item(0));
    *At::<Next<In<1>>>::at_mut(&mut values) = 12u16;
    assert_eq!(Lookup::<u16, _>::replace(&mut values, 22), 12);

    let values: List![bool, Item<0>, u16, char, u8, i8, i32, bool] =
        Retype::<Item<1>, _, _>::retype(values, false);
    // The inferred source type must be explicit when the output alone is ambiguous.
    let values: List![bool, Item<0>, u16, char, u8, i8, i32, bool] =
        Retype::<bool, In<0>, _>::retype(values, true);
    assert_eq!(At::<Next<In<1>>>::into_at(values), 22u16);
}

#[test]
fn duplicate_types_can_be_selected_by_position() {
    let values = list![0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32];
    assert_eq!(Lookup::<u32, Next<In<4>>>::get(&values), &5);
}

#[test]
fn pluck_moves_elements_across_multiple_boundaries() {
    let values = list![
        Item::<0>(0),
        Item::<1>(1),
        Item::<2>(2),
        Item::<3>(3),
        Item::<4>(4),
        Item::<5>(5),
        Item::<6>(6),
        Item::<7>(7),
        Item::<8>(8),
        Item::<9>(9),
        Item::<10>(10),
        Item::<11>(11),
        Item::<12>(12),
        Item::<13>(13),
        Item::<14>(14)
    ];
    let Removed {
        value: Item::<11>(chosen),
        rest,
    } = values.pluck();
    let owned: List![
        Item<0>,
        Item<1>,
        Item<2>,
        Item<3>,
        Item<4>,
        Item<5>,
        Item<6>,
        Item<7>,
        Item<8>,
        Item<9>,
        Item<10>,
        Item<12>,
        Item<13>,
        Item<14>
    ] = rest;
    let list_pat![
        Item(first),
        _,
        _,
        _,
        _,
        _,
        Item(left),
        Item(right),
        _,
        _,
        Item(before),
        Item(after),
        _,
        Item(last)
    ] = owned;
    assert_eq!(
        (chosen, first, left, right, before, after, last),
        (11, 0, 6, 7, 10, 12, 14)
    );
}

#[test]
fn sculptures_and_concatenations_share_shapes() {
    let left = list![Item::<0>(0), Item::<1>(1), Item::<2>(2)];
    let right = list![
        Item::<3>(3),
        Item::<4>(4),
        Item::<5>(5),
        Item::<6>(6),
        Item::<7>(7)
    ];
    let values = left + right;
    let Selection { selected, rest }: Selection<List![Item<7>, Item<3>, Item<0>], _> =
        values.sculpt();
    let list_pat![Item(last), Item(middle), Item(first)] = selected;
    assert_eq!((last, middle, first), (7, 3, 0));
    let expected: List![Item<1>, Item<2>, Item<4>, Item<5>, Item<6>] = rest;
    assert_eq!(expected, list![Item(1), Item(2), Item(4), Item(5), Item(6)]);
}

#[test]
fn shared_and_disjoint_mutable_borrows_preserve_shape() {
    let mut values = list![0u8, 1u8, false, 3u8, 4u8, 5u8, 6u8, 7u8];
    let list_pat![first, _, flag, _, _, _, _, end] = ToMut::to_mut(&mut values);
    *first += 10;
    *flag = true;
    *end += *first;

    let list_pat![first, _, flag, _, _, _, _, end] = ToRef::to_ref(&values);
    assert_eq!((*first, *flag, *end), (10, true, 17));
}

#[test]
fn visit_respects_sequence_order_across_segments() {
    struct Visitor(u64);
    impl<const N: u8> Handle<Item<N>> for Visitor {
        fn handle(&mut self, item: &Item<N>) {
            self.0 = self.0 * 10 + u64::from(item.0);
        }
    }
    let values = list![
        Item::<1>(1),
        Item::<2>(2),
        Item::<3>(3),
        Item::<4>(4),
        Item::<5>(5),
        Item::<6>(6),
        Item::<7>(7),
        Item::<8>(8)
    ];
    let mut visitor = Visitor(0);
    values.visit(&mut visitor);
    assert_eq!(visitor.0, 12345678);
}
