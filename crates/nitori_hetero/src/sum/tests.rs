use super::{
    Dispatch, Handle, Sum, Sum0, Sum1, Sum2, Sum6, Sum7, Uninject, get, inject, take, uninject,
};
use crate::position::{In, Next};
use core::{cell::Cell, fmt::Debug};

#[derive(Debug, PartialEq, Eq)]
struct Item<const N: usize>(usize);

struct ReadItem;

impl<'a, const N: usize> Handle<'a, Item<N>, (usize, &'a usize)> for ReadItem {
    fn handle(&mut self, value: &'a Item<N>) -> (usize, &'a usize) {
        (N, &value.0)
    }
}

#[test]
fn type_macro_places_the_short_segment_first() {
    fn zero(value: Sum![]) -> Sum0 {
        value
    }

    fn seven(
        value: Sum![u8, u16, u32, u64, i8, i16, i32,],
    ) -> Sum7<u8, u16, u32, u64, i8, i16, i32> {
        value
    }

    let _: fn(Sum0) -> Sum0 = zero;
    assert_eq!(seven(Sum7::V6(-1)), Sum7::V6(-1));

    let eight: Sum![i64, u8, u16, u32, u64, i8, i16, i32] = Sum1::Next(Sum7::V6(-2));
    assert_eq!(get::<i32, Next<In<6>>, _>(&eight), Some(&-2));

    let nine: Sum![i128, i64, u8, u16, u32, u64, i8, i16, i32] = Sum2::V1(-3);
    assert_eq!(get::<i64, In<1>, _>(&nine), Some(&-3));

    let thirteen: Sum![
        i128, i64, bool, char, isize, usize, u8, u16, u32, u64, i8, i16, i32
    ] = Sum6::Next(Sum7::V3(4));
    assert_eq!(take::<u64, Next<In<3>>, _>(thirteen), Some(4));
}

#[test]
fn duplicate_types_have_distinct_positions() {
    type Choice = Sum![bool, u8, i8, u16, i16, u32, i32, usize, bool];
    type Rest = Sum![bool, u8, i8, u16, i16, u32, i32, usize];

    let choice: Choice = inject::<_, Next<In<6>>, _>(true);
    assert_eq!(get::<bool, In<0>, _>(&choice), None);
    assert_eq!(get::<bool, Next<In<6>>, _>(&choice), Some(&true));

    let result: Result<bool, Rest> = uninject::<bool, Next<In<6>>, _>(choice);
    assert_eq!(result, Ok(true));
}

#[test]
fn generic_head_operations_preserve_the_original_value() {
    fn roundtrip<S: Sum + Debug + PartialEq>(original: S, expected: S) {
        let head = 11_u8;
        assert_eq!(S::split_head::<&u8>(S::inject_head(&head)).unwrap(), &head);
        assert_eq!(
            S::split_head::<&u8>(original.inject_tail()).unwrap_err(),
            expected
        );
    }

    let item = 17;
    roundtrip(Sum1::V0::<_, Sum0>(&item), Sum1::V0(&item));
    roundtrip(
        Sum6::V5::<(), (), (), (), (), _, Sum0>(&item),
        Sum6::V5(&item),
    );
    type Full<'a> = Sum![(), (), (), (), (), (), &'a i32];
    roundtrip(Full::V6(&item), Full::V6(&item));
    roundtrip(
        Sum1::<(), Full<'_>>::Next(Full::V6(&item)),
        Sum1::Next(Full::V6(&item)),
    );

    let single = Sum0::inject_head(&item);
    assert_eq!(single.extract(), &item);
    assert_eq!(uninject::<_, In<0>, _>(Sum0::inject_head(&item)), Ok(&item));
}

#[test]
fn uninject_moves_the_active_value_into_the_canonical_remainder() {
    type All = Sum![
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
        Item<11>,
        Item<12>,
        Item<13>,
        Item<14>,
        Item<15>
    ];
    type NoFirst = Sum![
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
        Item<11>,
        Item<12>,
        Item<13>,
        Item<14>,
        Item<15>
    ];
    type NoMiddle = Sum![
        Item<0>,
        Item<1>,
        Item<2>,
        Item<3>,
        Item<4>,
        Item<5>,
        Item<6>,
        Item<7>,
        Item<9>,
        Item<10>,
        Item<11>,
        Item<12>,
        Item<13>,
        Item<14>,
        Item<15>
    ];
    type NoLast = Sum![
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
        Item<11>,
        Item<12>,
        Item<13>,
        Item<14>
    ];
    type Make = fn(usize) -> All;
    let cases: [Make; 16] = [
        |value| inject(Item::<0>(value)),
        |value| inject(Item::<1>(value)),
        |value| inject(Item::<2>(value)),
        |value| inject(Item::<3>(value)),
        |value| inject(Item::<4>(value)),
        |value| inject(Item::<5>(value)),
        |value| inject(Item::<6>(value)),
        |value| inject(Item::<7>(value)),
        |value| inject(Item::<8>(value)),
        |value| inject(Item::<9>(value)),
        |value| inject(Item::<10>(value)),
        |value| inject(Item::<11>(value)),
        |value| inject(Item::<12>(value)),
        |value| inject(Item::<13>(value)),
        |value| inject(Item::<14>(value)),
        |value| inject(Item::<15>(value)),
    ];

    fn check<R, I, const REMOVED: usize>(cases: &[Make])
    where
        All: Uninject<Item<REMOVED>, I, Rest = R>,
        for<'a> R: Dispatch<'a, ReadItem, (usize, &'a usize)>,
    {
        for (active, make) in cases.iter().enumerate() {
            let value = 100 + active;
            let original = make(value);
            assert_eq!(original.dispatch(&mut ReadItem), (active, &value));
            match uninject::<Item<REMOVED>, I, _>(original) {
                Ok(Item(taken)) => {
                    assert_eq!(active, REMOVED);
                    assert_eq!(taken, value);
                }
                Err(remaining) => {
                    assert_ne!(active, REMOVED);
                    assert_eq!(remaining.dispatch(&mut ReadItem), (active, &value));
                }
            }
        }
    }

    check::<NoFirst, In<0>, 0>(&cases);
    check::<NoMiddle, Next<In<6>>, 8>(&cases);
    check::<NoLast, Next<Next<In<6>>>, 15>(&cases);
}

#[test]
fn uninjecting_from_a_full_tail_can_remove_the_entire_short_head() {
    type Eight = Sum![
        Item<0>,
        Item<1>,
        Item<2>,
        Item<3>,
        Item<4>,
        Item<5>,
        Item<6>,
        Item<7>
    ];
    type Seven = Sum![
        Item<0>,
        Item<1>,
        Item<2>,
        Item<4>,
        Item<5>,
        Item<6>,
        Item<7>
    ];

    let first: Eight = inject(Item::<0>(10));
    let rest: Seven = uninject::<Item<3>, _, _>(first).unwrap_err();
    assert!(matches!(rest, Sum7::V0(Item(10))));

    let tail: Eight = inject(Item::<4>(14));
    let rest: Seven = uninject::<Item<3>, _, _>(tail).unwrap_err();
    assert!(matches!(rest, Sum7::V3(Item(14))));
}

#[test]
fn taking_an_inactive_alternative_drops_the_active_value() {
    struct OnDrop<'a>(&'a Cell<bool>);

    impl Drop for OnDrop<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    let dropped = Cell::new(false);
    let choice: Sum![bool, OnDrop<'_>] = inject(OnDrop(&dropped));
    assert_eq!(take::<bool, _, _>(choice), None);
    assert!(dropped.get());
}
