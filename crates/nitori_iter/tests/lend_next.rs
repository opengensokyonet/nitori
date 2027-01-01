//! Integration tests for `LendNext` and `FromIter`.
#![no_std]

use core::{iter::from_fn, slice::Iter};
use nitori_iter::{FromIter, LendNext};

#[test]
fn ordinary_items_keep_their_source_borrow() {
    let mut values = [1, 2];
    let (first, second) = {
        let mut iter = FromIter(values.iter_mut());
        let first = iter.lend_next().unwrap();
        let second = iter.lend_next().unwrap();
        assert!(iter.lend_next().is_none());
        (first, second)
    };

    *first += 10;
    *second += 20;
    assert_eq!(values, [11, 22]);
}

struct Scratch<'a> {
    input: Iter<'a, u8>,
    buffer: [u8; 2],
}

impl<'a> LendNext for &'a mut Scratch<'_> {
    type Item = &'a [u8];

    fn lend_next(self) -> Option<Self::Item> {
        let &byte = self.input.next()?;
        self.buffer = [byte, byte.wrapping_add(1)];
        Some(&self.buffer)
    }
}

fn assert_lent_items<I>(iter: &mut I, expected: &[[u8; 2]])
where
    for<'a> &'a mut I: LendNext<Item: AsRef<[u8]>>,
{
    for expected in expected {
        let item = (&mut *iter).lend_next().unwrap();
        assert_eq!(item.as_ref(), expected.as_slice());
    }
    assert!(iter.lend_next().is_none());
}

#[test]
fn a_generic_consumer_reads_items_lent_from_reused_storage() {
    let input = [4, 7, 11];
    let mut iter = Scratch {
        input: input.iter(),
        buffer: [0; 2],
    };
    assert_lent_items(&mut iter, &[[4, 5], [7, 8], [11, 12]]);
}

#[test]
fn the_adapter_can_return_items_after_none() {
    let mut steps = [Some(1), None, Some(2)].into_iter();
    let mut iter = FromIter(from_fn(|| steps.next().flatten()));

    assert_eq!(iter.lend_next(), Some(1));
    assert_eq!(iter.lend_next(), None);
    assert_eq!(iter.lend_next(), Some(2));
    assert_eq!(iter.lend_next(), None);
}
