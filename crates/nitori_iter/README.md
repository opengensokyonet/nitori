# nitori_iter

Lending iteration with `core` alone (`#![no_std]`, `#![forbid(unsafe_code)]`).

Implement `LendNext` for `&'a mut I` when each yielded item needs to borrow
reusable storage owned by the iterator until the next step. Use `FromIter` to
adapt any standard `Iterator` without changing its item type.

## Lending items backed by reusable storage

Because `LendNext` is implemented on `&'a mut I` rather than `I`, a consumer
can bound items with a higher-ranked trait bound (`for<'a> &'a mut I: LendNext<...>`)
while the borrow checker enforces that each lent item is dropped before the
next step:

```rust
use nitori_iter::LendNext;

struct Pairs<'input> {
    bytes: &'input [u8],
    pair: [u8; 2],
}

impl<'a> LendNext for &'a mut Pairs<'_> {
    type Item = &'a [u8; 2];

    fn lend_next(self) -> Option<Self::Item> {
        let (pair, rest) = self.bytes.split_first_chunk::<2>()?;
        self.pair = *pair;
        self.bytes = rest;
        Some(&self.pair)
    }
}

fn byte_count<I>(mut iter: I) -> usize
where
    for<'a> &'a mut I: LendNext<Item: AsRef<[u8]>>,
{
    let mut total = 0;
    while let Some(pair) = iter.lend_next() {
        total += pair.as_ref().len();
    }
    total
}

let input = [1, 2, 3, 4];
assert_eq!(byte_count(Pairs { bytes: &input, pair: [0; 2] }), 4);
```

## Adapting an ordinary `Iterator`

Items that borrow from an external source rather than the iterator itself can
remain live across steps when adapted with `FromIter`:

```rust
use nitori_iter::{FromIter, LendNext};

let input = [10, 20];
let mut iter = FromIter(input.iter());
let first = iter.lend_next().unwrap();
let second = iter.lend_next().unwrap();
assert_eq!((*first, *second), (10, 20));
```
