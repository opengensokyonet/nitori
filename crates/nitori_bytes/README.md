# nitori_bytes

Byte buffers that need a step safe Rust cannot take, kept in one small crate
so that the crates using them can forbid unsafe code.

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
