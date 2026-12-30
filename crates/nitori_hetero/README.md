# nitori_hetero

Canonical heterogeneous lists, ordered sums, and transparent error sums using
only `core` (`#![no_std]`, `#![forbid(unsafe_code)]`).

Every sequence has one canonical segmented layout with up to seven elements per
full segment: the leading segment may be short (`List1`..`List6` /
`Sum1`..`Sum6`), and all subsequent segments are full (`List7` / `Sum7`) ending
in `List0` / `Sum0`. This keeps front insertion local and bounds trait-resolution
depth for indexed access and static dispatch.

## Heterogeneous lists

Construct, pattern-match, concatenate, and sculpt lists by type:

```rust
use nitori_hetero::list::{Concat, List, Sculpt, Selection, list, list_pat};

let values: List![u8, bool, char] = list![1u8, true].concat(list!['x']);
let Selection { selected, rest }: Selection<List![char, u8], _> = values.sculpt();
assert_eq!(selected, list!['x', 1]);

let list_pat![flag] = rest;
assert!(flag);
```

## Heterogeneous sums

Select unique alternatives by type, or supply a segment-local position
(`In<P>`, `Next<I>`) when a type appears more than once:

```rust
use nitori_hetero::{
    position::{In, Next},
    sum::{Sum, get, inject, take},
};

type Choice = Sum![u8, bool, char, u16, u32, u64, i32, u8];
let value: Choice = inject::<_, Next<In<6>>, _>(7_u8);
assert_eq!(get::<u8, In<0>, _>(&value), None);
assert_eq!(take::<u8, Next<In<6>>, _>(value), Some(7));
```

## Transparent error sums (`PartsError`)

`PartsError<C>` wraps any `ErrorSum` and delegates `Display` and
`core::error::Error::source` transparently to the active variant without
allocating or erasing the typed sum:

```rust
use core::{error::Error, fmt};
use nitori_hetero::{ErrorSum, PartsError, Sum, sum::inject};

type Errors = Sum![fmt::Error, core::num::ParseIntError];

let err = PartsError::<Errors>::new(inject("x".parse::<u8>().unwrap_err()));
assert!(err.get().as_error().is::<core::num::ParseIntError>());
assert!(err.source().is_none());
```

For defining custom traits over arbitrary-length lists or sums, see
`for_list_shapes!`, `for_sum_shapes!`, and `for_list_sum_shapes!`.
