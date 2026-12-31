# nitori_bytes

Borrow independent read cursors, join byte sequences, and take a prefix
as a fixed-size array or a piece of the source.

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

## Read a fixed-size field

[`read_array`] copies a field from any [`bytes::Buf`], even across chunk
boundaries. An integer conversion determines the field width and byte
order. If the field is short, [`SplitToError`] reports the requested and
available lengths and the cursor stays in place.

```rust
use bytes::Buf;
use nitori_bytes::read_array;

let mut input = b"\x00".as_slice().chain(b"\x03abc".as_slice());
let length = u16::from_be_bytes(read_array(&mut input).unwrap());
assert_eq!(length, 3);
assert_eq!(read_array::<3>(&mut input).unwrap(), *b"abc");
```

## Cut a prefix off a buffer

[`SplitTo`] cuts the first bytes of a buffer off as a piece of their own and
leaves the rest in the buffer, without copying. It is implemented for
[`bytes::Bytes`], whose pieces are read-only, for [`bytes::BytesMut`], whose
pieces are writable independently, and for `&[u8]`, whose pieces are
subslices. The trait does not require `AsRef<[u8]>` or `AsMut<[u8]>`; code
that reads the bytes or rewrites them in place adds the bound it needs.
Cutting more bytes than the buffer holds returns a [`SplitToError`] that
carries both numbers and leaves the buffer unchanged. A piece is one
contiguous buffer, which is what in-place header unprotection and AEAD need.

```rust
use nitori_bytes::SplitTo;

let mut datagram = &b"headbody"[..];
let head = datagram.split_to(4).unwrap();
assert_eq!((head, datagram), (&b"head"[..], &b"body"[..]));
```
