# nitori_tlv

Protocol-independent type-length-value (TLV) envelopes and compile-time
checked type registries built on `nitori_call`, `nitori_io`, `nitori_codec`,
and `nitori_hetero` (`#![no_std]`, `#![forbid(unsafe_code)]`, requires nightly
Rust).

## Design

- **`TlvHeader<T, L>`** decodes both raw wire fields before interpreting the
  type via `TypeField`, so an unknown or invalid type still reports the raw
  header and length.
- **`PayloadLen`** extracts the logical payload byte count from any length
  codec (fixed-width integers, variable-length integers, etc.).
- **Two payload modes on decode**:
  - Whole value (`Tlv<T, L, V>`): decodes `V` as a `Whole` payload and fails
    if bytes remain unread.
  - Staged (`Tlv<T, L, BoundedPayload<S, ...>>`): keeps the bounded source so
    the caller can stream or skip the payload before decoding the next
    envelope.
- **Bounded writes**: encodes header fields with their own options, limits the
  payload sink to the declared length, and returns `TlvOutput { header, payload }`.
- **Compile-time type registries** check that distinct parts claim disjoint
  ranges. Use `ClosedType` to reject unknown tags or `OpenType` to keep them.

## Examples

### Compile-time non-overlapping type registries (`TypePart` / `TypeSet`)

Implement `TypePart` on each field so the canonical sum can check its own
claims. If a separate marker contributes the field, forward the field's
claims from the marker. Built-in unsigned fields and fixed byte arrays
claim every value of their raw type. Reading `TypeSet::CLAIMED` rejects overlaps at
compile time. Encoding or decoding the sum independently enforces the
same rule, including across seven-slot segments. A type alias alone does
not trigger evaluation. `CLAIMS_VALID` lets you inspect a candidate list.

```rust
use nitori_hetero::List;
use nitori_tlv::{ClaimedValues, OpenType, TypeField, TypePart, TypeSet};

#[derive(Debug, PartialEq)]
struct Tag<const N: u16>;

impl<const N: u16> TypeField for Tag<N> {
    type Raw = u16;
    type Error = ();
    fn to_raw(&self) -> u16 { N }
    fn try_from_raw(raw: u16) -> Result<Self, ()> {
        if raw == N { Ok(Self) } else { Err(()) }
    }
}

impl<const N: u16> TypePart<u16> for Tag<N> {
    type Type = Self;
    const CLAIMED: ClaimedValues<u16> =
        ClaimedValues::new(&[core::ops::RangeInclusive::new(N, N)]);
}

type Set = List![Tag<1>, Tag<2>, Tag<3>];
const _: ClaimedValues<u16> = Set::CLAIMED;
const _: () = assert!(!<List![Tag<1>, Tag<1>] as TypeSet<u16>>::CLAIMS_VALID);

type Closed = <Set as TypeSet<u16>>::Type;
type Open = OpenType<Closed, u16>;

let known = Closed::try_from_raw(2).unwrap();
assert_eq!(known.to_raw(), 2);
assert_eq!(Open::try_from_raw(9), Ok(OpenType::Unknown(9)));
```

### Whole vs. staged TLV decoding and bounded encoding

From `crates/nitori_tlv/tests/envelope.rs` (where `Kind` implements
`TypeField` for `[u8; 1]` and `Size(u16)` implements `PayloadLen` +
`DecodeOn`/`EncodeOn`):

```rust,ignore
use nitori_call::DirectAccess;
use nitori_codec::{BoundedPayload, prelude::*, staged::MapIo};
use nitori_tlv::{Tlv, TlvOutput};

let bytes = &b"\x01\0\x03abc!"[..];

// 1. Decode a whole fixed-size payload; trailing byte `'!'` stays in the source.
let mut source = DirectAccess(bytes);
let value = Tlv::<Kind, Size, [u8; 3]>::decode_from(&mut source).await.unwrap();
assert_eq!(source.0, b"!");

// 2. Or decode staged, keeping a bounded payload reader to consume incrementally.
let staged = Tlv::<Kind, Size, BoundedPayload<_, u16>>::decode_from(DirectAccess(bytes))
    .await
    .unwrap();
let mut body = staged.map_io(|io| io.0).payload;
assert_eq!(body.remaining(), 3);
assert_eq!(body.decode::<[u8; 1], _>().await.unwrap(), [b'a']);
assert_eq!(body.finish().await.unwrap(), source.0);

// 3. Re-encode the envelope into a sink, enforcing the declared payload length.
let mut output = DirectAccess(Vec::new());
assert_eq!(
    value.encode_into(&mut output).await.unwrap(),
    TlvOutput { header: (), payload: () }
);
assert_eq!(output.0, &bytes[..6]);
```
