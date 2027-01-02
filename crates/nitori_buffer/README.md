# nitori_buffer

Byte storage primitives for network protocols (`#![no_std]` with `alloc`,
`#![deny(unsafe_code)]`).

- **`reassembly`** — accepts writes at arbitrary offsets (out of order or
  overlapping) and yields contiguous bytes in order without retaining the
  incoming buffers (`ReassemblyBuffer`, `PagedReassemblyBuffer`).
- **`record_queue`** — FIFO queues of byte records bounded by held memory,
  copying records in so original receive buffers can be released immediately
  (`BlockRecordQueue`, `BoxedRecordQueue`, `RingRecordQueue`).
- **`reclaimable`** — fixed-size initialized receive blocks sliced from the
  front and recycled whole without re-zeroing once all slices are dropped
  (`ReclaimableBlock`, `RetiringPool`).
- **`byte_quota`** — shared atomic byte budget across multiple queues or
  connections (`ByteQuota`, `ByteCharge`).

## Atomic support

The crate requires native pointer-sized atomics. On targets without native
64-bit atomics it uses the `portable-atomic` fallback for 64-bit counters.
Enable `critical-section` to forward `portable-atomic/critical-section`
when the application supplies a critical-section implementation.

## Out-of-order stream reassembly

```rust
use bytes::Buf;
use nitori_buffer::reassembly::{ReassemblyBuffer, paged::PagedReassemblyBuffer};

let mut buffer = PagedReassemblyBuffer::<u64, 4096>::new();
buffer.write(5, b" world").unwrap();
// Nothing is contiguous from offset 0 yet.
assert!(buffer.read_chunk(u64::MAX).is_none());

buffer.write(0, b"hello").unwrap();
let chunk = buffer.read_chunk(u64::MAX).unwrap();
assert_eq!(chunk.chunk(), b"hello world");
assert_eq!(buffer.read_end(), 11);
```

## Byte-bounded record queues

```rust
use bytes::Bytes;
use nitori_buffer::record_queue::{RecordQueue, ring::RingRecordQueue};

let mut queue = RingRecordQueue::new(1024);
let datagram = Bytes::from_static(b"hello");
// Bytes are copied into the queue, releasing any reference to the input buffer.
queue
    .push_with(7u32, datagram.len(), |writer| {
        writer.put(datagram.clone()).unwrap();
    })
    .unwrap();

let record = queue.pop_front().unwrap();
assert_eq!((record.meta, &record.bytes[..]), (7, &b"hello"[..]));
```

## Reclaimable receive blocks and pool

```rust
use nitori_buffer::reclaimable::{
    ReclaimableBuffer, ReclaimableBufferPool, block::ReclaimableBlock,
    retiring::RetiringPool,
};

let mut block = ReclaimableBlock::zeroed(4096);
block[..5].copy_from_slice(b"hello");
let slice = block.split_to(5).unwrap();
assert_eq!(&slice[..], b"hello");

// The block cannot be reclaimed while a non-empty slice is still live.
assert!(!block.try_reclaim());
drop(slice);
assert!(block.try_reclaim());
assert_eq!(block.len(), block.size());

// A pool hands out blocks with at least 1500 bytes of room and retires up to 2 used blocks.
let mut pool = RetiringPool::<ReclaimableBlock>::new(4096, 1500, 2).unwrap();
let room = pool.room();
room[..4].copy_from_slice(b"ping");
let datagram = room.split_to(4).unwrap();
assert_eq!(&datagram[..], b"ping");
```

## Shared byte quota

```rust
use nitori_buffer::byte_quota::ByteQuota;

let quota = ByteQuota::new(8);
let charge = quota.charge(8).unwrap();
assert_eq!(charge.bytes(), 8);
assert!(quota.charge(1).is_none());

// Dropping a ByteCharge automatically releases its reserved bytes.
drop(charge);
assert_eq!(quota.used(), 0);
assert!(quota.charge(8).is_some());
```
