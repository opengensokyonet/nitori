# nitori_bytes

Borrow independent read cursors, join byte sequences, and reuse initialized
receive buffers.

## Read the same bytes more than once

[`AsBuf`] lets a parser inspect a sequence while another cursor reads it
from the same starting point. The implementations here borrow the bytes,
including both segments of a [`Chain`](bytes::buf::Chain).

```rust
use bytes::Buf;
use nitori_bytes::AsBuf;

let data = b"ab".as_slice().chain(b"cd".as_slice());
let mut first = data.as_buf();
let mut second = data.as_buf();
first.advance(2);
assert_eq!(first.chunk(), b"cd");
assert_eq!(second.get_u8(), b'a');
assert_eq!(data.remaining(), 4);
```

For [`bytes::Bytes`], [`AsBuf::as_buf`] returns a [`BytesCursor`]. Reading
borrows the source. Taking a non-empty range with
[`copy_to_bytes`](bytes::Buf::copy_to_bytes) shares the source bytes.
References forward this cursor, and a chain can share a range that falls
entirely within one such segment. A range spanning both segments is copied.

Code that previously required the cursor to be exactly `&[u8]` can instead
require `D::Buf<'a>: Into<&'a [u8]>` when it needs a contiguous slice.
The conversion borrows the unconsumed bytes for the source lifetime.

```rust
use bytes::{Buf, Bytes};
use nitori_bytes::AsBuf;

let source = Bytes::from_static(b"abcdef");
let mut cursor = source.as_buf();
cursor.advance(1);
let part = cursor.copy_to_bytes(2);
let rest: &[u8] = cursor.into();
assert_eq!(&part[..], b"bc");
assert_eq!(rest, b"def");
assert_eq!(&source[..], b"abcdef");
```

## Join byte sequences

[`Join`] consumes a first sequence and the remaining sequences in order.
The result has the same storage type. Both [`bytes::Bytes`] and
[`Vec<u8>`](alloc::vec::Vec) copy the separator, so it can be local to
the call. A segmented type can implement [`Join`] for separators that
live long enough to borrow in the result.

```rust
use bytes::Bytes;
use nitori_bytes::Join;

let first = Bytes::from_static(b"red");
let rest = [Bytes::new(), Bytes::from_static(b"blue")];
let joined = first.join(b", ", rest);
assert_eq!(&joined[..], b"red, , blue");
```

## Reuse a receive buffer

`ReclaimableBlock` is a block of bytes to read into again and again, such as
the buffer a socket is read into. Each read is split off the front of the
block as a `ReclaimableSlice`, and the block is reused whole once nothing
non-empty split off it is left. The block initializes all of its memory once,
when it is created, and `ReclaimableSlice` exposes only initialized `[u8]`
views (never spare capacity, shrinking methods, or the underlying
`bytes::BytesMut`), so a reused block is handed out without being zeroed
again: `bytes::BytesMut` treats the capacity it reclaims as uninitialized, and
only this crate's guarantee that callers can never uninitialize those bytes
makes the reclaimed memory readable again. A zero-length split (`split_to(0)`)
returns an empty `ReclaimableSlice` without sharing the block's allocation and
does not block reclamation.

```rust
use nitori_bytes::ReclaimableBlock;

let mut block = ReclaimableBlock::zeroed(4096);
block[..5].copy_from_slice(b"hello");
let read = block.split_to(5);
assert_eq!(&read[..], b"hello");
assert_eq!(block.len(), 4096 - 5);

// The block is not reused while a part of it is still held.
assert!(!block.try_reclaim());
drop(read);
assert!(block.try_reclaim());
assert_eq!(block.len(), block.size());
```
