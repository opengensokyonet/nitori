# nitori_io

Experimental IO of bytes and of discrete items built on `nitori_call`. Requires Rust nightly; the toolchain this
repository builds and tests with is pinned in the root `rust-toolchain.toml`.

## Capabilities and operations

`Read`, `ReadChunk`, `Skip`, `AtEnd`, `ExactLen`, `Write`, `WriteLent`, `Flush`, `ReceiveItem`, and
`SendItem` are capabilities on `ReceiverFamily` types.
Each method accepts a pinned `Self::ReceiverView<'visit>` for any valid visit lifetime;
errors, chunks and items are stable associated types independent of that visit.
`Read` fills any `BufMut`; `ReadChunk: Read` additionally returns owned `Buf`
chunks from the same cursor, and `Skip: Read` advances that cursor without
delivering the bytes (see [Skipping](#skipping)). `AtEnd` and `ExactLen`
query the source cursor without consuming bytes (see [Source end](#source-end)
and [Exact remaining length](#exact-remaining-length)). `Write<O>` accepts any `Buf`
and writes it with the write options `O`, `()` for a sink that takes none;
`WriteLent<O>: Write<O>` lends the sink's own storage to be filled in place (see
[Lending storage](#lending-storage)). Acceptance does not imply flushing:
`Flush` hands every byte a sink layer accepted on to the layer below it and
flushes that layer too (see [Writing in units](#writing-in-units)).
`ReceiveItem` and `SendItem<Item, O>` move whole owned items, such as
datagrams, instead of bytes (see [Items](#items)). Reads report their bytes in segments with
metadata and writes with a report (see [Metadata and reports](#metadata-and-reports)),
and each segment is written with its options (see [Write options](#write-options)). Buffer generics belong
to the methods. Neither hosts nor buffers require `Send`, `Sync`, `Unpin`, or
`'static`. These traits are not dyn-compatible; buffer arguments can be unsized.

`#[capability(sync)]` generates a primitive operation for each poll method: `read::Read`,
`read_chunk::ReadChunk`, `skip::Skip`, `at_end::AtEnd`, `exact_len::RemainingLen`,
`write::Write`, `flush::Flush`,
`receive_item::ReceiveItem` and `send_item::SendItem`. Each borrows its buffer or slot, if it has one, and completes
with the poll's result. `WriteLent` has none: its fill runs within one poll and
is dropped on `Pending`, so an operation that lends calls `poll_write_lent`
inside the sink access's `poll_access`, as `calls::copy_into_lent` does. The operations derived from them live in `calls`,
together with their errors. Import the generated extension traits to call them:
`ReadExt`, `ReadChunkExt`, `SkipExt`, `AtEndExt`, `ExactLenExt`, `WriteExt`, `FlushExt`, `ReceiveItemExt`,
`SendItemExt` and `calls::{Name}Ext` on receiver
accesses inside operations, and `ReadHostExt`, `ReadChunkHostExt`, `SkipHostExt`,
`AtEndHostExt`, `ExactLenHostExt`, `WriteHostExt`, `FlushHostExt`, `ReceiveItemHostExt`, `SendItemHostExt` and
`calls::{Name}HostExt` on executors such as memory buffers and bridges.
`use nitori_io::prelude::*` imports all of them anonymously, together with the
capabilities.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    calls::{ReadArrayError, ReadExactError},
    prelude::*,
};
use snafu::{ResultExt, Snafu};

#[derive(Debug, Snafu)]
enum HeaderError<E> {
    Tag { source: ReadArrayError<E> },
    Body { source: ReadExactError<E> },
}

#[call(sync)]
async fn header<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Result<[u8; 3], HeaderError<F::Error>> {
    let [tag] = io.read_array::<1>().await.context(TagSnafu)?.value;
    let mut bytes = [0; 2];
    let mut destination = bytes.as_mut_slice();
    io.read_exact(&mut destination, 2)
        .await
        .context(BodySnafu)?;
    Ok([tag, bytes[0], bytes[1]])
}

fn main() {
    let mut input = b"abcd".as_slice();
    assert_eq!(input.sync_header_unpin().unwrap(), *b"abc");
}
```

Crates that define operations enable `impl_trait_in_assoc_type`; using the
generated host methods needs no features. Local buffers and their cursor views
may stay borrowed across Pending.

In the table `M` is `F::Metadata` and `L: ByteLength` is the type of the length
given to `SkipExact`. For writes with options of type `O`,
`R` is `<F as Write<O>>::Report` and `F::Error` is `<F as Write<O>>::Error`;
for sends they are those of `F as SendItem<Item, O>`.

| Operation | Final value |
| --- | --- |
| `read::Read::new(&mut destination)` | `Result<Option<ReadSegment<M>>, F::Error>` |
| `read_chunk::ReadChunk::new(nonzero_maximum)` | `Result<Option<ChunkSegment<F::Chunk, M>>, F::Error>` |
| `skip::Skip::new(maximum)` | `Result<Option<usize>, F::Error>` |
| `at_end::AtEnd::new()` | `Result<bool, F::RemainderError>` |
| `exact_len::RemainingLen::new()` | `Result<F::Length, F::RemainderError>` |
| `write::Write::new(&mut input, &options)` | `Result<Option<WriteSegment<R>>, F::Error>` |
| `receive_item::ReceiveItem::new()` | `Result<Option<Value<F::Item, M>>, F::Error>` |
| `send_item::SendItem::new(&mut slot)` | `Result<Option<R>, F::Error>` |
| `ReadExact::new(&mut destination, length)` | `Result<M, ReadExactError<F::Error>>` |
| `ReadToEnd::new(&mut destination)` | `Result<ReadTotal<M>, ReadToEndError<F::Error>>` |
| `ReadChunks::new(maximum, nonzero_chunk_maximum)` | yields `ChunkSegment`s; `Result<usize, ReadChunksError<F::Error>>` |
| `ReadChunksExact::new(length, nonzero_chunk_maximum)` | yields `ChunkSegment`s; `Result<(), ReadChunksExactError<F::Error>>` |
| `SkipExact::new(length)` | `Result<(), SkipExactError<F::Error, L>>` |
| `SkipToEnd::new()` | `Result<(), F::Error>` |
| `WriteAll::new(input, options)` | `Result<R, WriteAllError<F::Error>>` |
| `ReadArray::<LENGTH>::new()` | `Result<Value<[u8; LENGTH], M>, ReadArrayError<F::Error>>` |
| `ReadLe::<T>::new()` | `Result<Value<T, M>, ReadLeError<F::Error>>` |
| `ReadBe::<T>::new()` | `Result<Value<T, M>, ReadBeError<F::Error>>` |
| `WriteArray::<LENGTH>::new(bytes, options)` | `Result<R, WriteArrayError<F::Error>>` |
| `WriteLe::new(value, options)`, `WriteBe::new(value, options)` | `Result<R, WriteLeError<F::Error>>`, `Result<R, WriteBeError<F::Error>>` |
| `calls::send::Send::new(item, options)` | `Result<R, SendError<F::Error>>` |

The operations that combine segments need `M: Combine` or `R: Combine`. The
writes take their options by value, keep them across Pending and lend each
segment's poll `&options`; call `io.write_all(input, ())` on a sink without
options. `Value { value, metadata }`, at the crate root, is a value with the
metadata of its bytes, or an item with its own. The copies, which take a source and a sink, are listed
under [Copying](#copying).

The derived operations are also functions, such as `calls::read_exact(io,
destination, length)`, for use inside other operations.

Numeric operations support all integer primitives (including `usize`/`isize`)
and `f32`/`f64`, preserving floating-point bits. They read a `size_of::<T>()` array
before synchronous decoding. Pointer-sized encodings depend on the target width.

Host methods have pinned and `_unpin` entries, plus `sync_` entries for
resources that never wait. The `sync_` methods panic on `Pending`, including
from nested adapters. They do not roll back completed work. To poll once
and handle `Pending` directly, use `PollReadExt` for reads and `poll_skip`,
`PollWriteExt` for writes including `poll_write_lent`, `PollFlushExt` for
`poll_flush` and `PollAtEndExt` for `poll_at_end` and `poll_remaining_len`.
Access methods work on the root access and on wrapped accesses.
A local resource can use
`nitori_call::family_receiver!` and implement the capability on itself; custom
wrapper families define their own views. Host methods also work on custom
`CallExecutor` implementations.

## Built-in hosts and bridges

| Receiver | Read | Write | Native ReadChunk | Native Skip | WriteLent |
| --- | --- | --- | --- | --- | --- |
| `&[u8]` | yes | — | borrowed subslice | advance | — |
| `&mut [u8]` | — | bounded | — | — | the unwritten rest |
| `Bytes` | yes | — | zero-copy split | advance | — |
| `BytesMut` | yes | append | zero-copy split | advance | spare capacity, split off |
| `Vec<u8>` | — | append | — | — | spare capacity, `VecSpareCapacity` |
| `VecDeque<u8>` | consume front | append | — | consume front | — |
| `std::io::Cursor<T>` | when `T: AsRef<[u8]> + Unpin` | when the cursor implements `std::io::Write` and `T: Unpin` | — | when `T: AsRef<[u8]> + Unpin` | — |

None of these hosts, nor the bridges below, sends or receives items.
Memory hosts take no write options and have no metadata and no report:
they write with `Write<()>` and `WriteLent<()>`, and the rest are `()`. Memory
operations use `!`, except cursor writes which preserve
`std::io::Error`. A full slice writer accepts nothing, `None`. A cursor write offers one
contiguous input segment; `WriteAll` handles the remaining segments. Use a
cursor for reading a Vec without removing its prefix. Borrowed slice chunks
retain the slice's original lifetime and need not be `'static`. A lending
`BytesMut` splits its spare capacity off and lends it as an empty buffer; a
lending `Vec<u8>` lends its spare capacity as a `VecSpareCapacity`, which
counts what is put into it and becomes part of the vector only when kept.
Either way the fill cannot reach the bytes written before, and nothing is
copied or zeroed.

`&mut T` and `Box<T>` forward supported capabilities when `T: Unpin`.
`Pin<P>` forwards when `P: DerefMut + Unpin`, without requiring its target to
be `Unpin`; this includes `Pin<&mut T>` and `Pin<Box<T>>`.

The `bridge` module adapts external IO **into** nitori capabilities:

- `bridge::Std<T>` accepts `std::io::Read` / `Write`, with the default `std`
  feature.
  It executes synchronously and may block. `WouldBlock` and `Interrupted` remain
  their original errors; no readiness registration or retry loop is invented.
- `bridge::Tokio<T>` accepts `tokio::io::AsyncRead` / `AsyncWrite` with feature
  `tokio`. It does not enable a Tokio runtime.
- `bridge::Futures<T>` accepts the traits re-exported by `futures::io` with
  feature `futures`, depending only on `futures-io`.

In the other direction, `bridge::ReadAccess<A, M>` wraps a receiver access inside
an operation and implements `tokio::io::AsyncRead` and `futures_io::AsyncRead`
with the corresponding feature, so codecs written for those traits can run
inside an operation. It reads through the access on each poll, buffers nothing,
and converts the family's read errors into `std::io::Error`. The async reader
traits carry no metadata, so it keeps the family's: `metadata()` is the
metadata of every segment read, merged with `Combine`, and `take_metadata()`
hands it over, for example once per decoded message. Writing is not yet
adapted, since close is not a capability.

The default feature is `std`, which adds the `bridge` module and the
`std::io::Cursor` hosts; `tokio` and `futures` enable it. Without it the crate
builds without the standard library, with `alloc`. Both optional features may
be enabled together. Async bridges
support pinned, borrowed, and non-Send hosts. Each wrapper provides `new`,
`From<T>`, `get_ref`, `get_mut`, and `into_inner`; async wrappers additionally
provide `get_pin_mut`, preserving the pinning of a `!Unpin` async host.

Bridge reads use an initialized stack buffer of at most 8 KiB, then copy only
successful bytes to the caller's arbitrary `BufMut`. This preserves the buffer
on Pending and errors without unsafe code. They retain no unread bytes or
per-poll buffer pointers. Writes pass one contiguous input segment directly to
the host; the adapted writers take no options, so the bridges write with
`Write<()>`. Empty requests still reach the host. The Tokio and futures
bridges implement `Flush` with the writer's `poll_flush`; `bridge::Std` does
not. Close and seek remain explicit operations on the underlying object, and
no bridge flushes implicitly, not even when dropped.
The bridged sources do not implement `AtEnd`, so `calls::copy_into_lent` does
not take them; copy them with `calls::copy_buffered`.

`adapters::Chunked<T>` adds copying `ReadChunk` to a host whose family implements `Read`, including a bridge,
with an explicit nonzero chunk capacity. It caps each read by both that capacity
and the requested maximum, retains empty allocated storage across Pending, and
returns owned `Bytes` on success, with the metadata of the read that filled it.
Even on a short read, the delivered `Bytes` still holds the whole underlying
allocation (up to `min(maximum, chunk_capacity)`, or the larger capacity retained
from an earlier pending request); callers retaining small chunks long-term
should copy them or lower the requested `maximum`. A larger subsequent request replaces scratch
storage if necessary instead of growing it geometrically beyond the limit. Ordinary Read and Write calls pass through to
the same host. It does not prefetch, and cancellation cannot lose an unread tail.
Allocation uses `BytesMut`'s infallible allocation policy; the allocator may round
capacity up. Native chunk hosts do not need this adapter.

```rust
# #[cfg(feature = "std")]
# {
use nitori_io::{adapters::Chunked, bridge::Std, ChunkSegment, PollReadExt};
use std::{io::Cursor, num::NonZeroUsize, pin::Pin, task::{Context, Poll, Waker}};

let mut io = Chunked::new(
    Std::new(Cursor::new(b"hello")),
    NonZeroUsize::new(1024).unwrap(),
);
let mut cx = Context::from_waker(Waker::noop());
let Poll::Ready(Ok(Some(ChunkSegment { chunk, .. }))) = Pin::new(&mut io)
    .poll_read_chunk(&mut cx, NonZeroUsize::new(3).unwrap())
else { panic!("synchronous memory IO completes immediately") };
assert_eq!(chunk, &b"hel"[..]);
assert_eq!(io.into_inner().into_inner().position(), 3);
# }
```

## Source end

A family implementing `AtEnd` can tell whether the source has reached
normal EOF at its current cursor. The query takes no bytes and waits until
the next byte is available or the source has ended. A QUIC stream can
answer before the peer sends FIN, while its exact remaining length is
still unknown. Inside an operation, `at_end()` awaits `poll_at_end`.

## Known encoded length

`KnownLen` gives the encoded byte count of a value without waiting.
Byte arrays, `&[u8]`, `&mut [u8]`, `Box<[u8]>`, `Vec<u8>`, `VecDeque<u8>`,
`Bytes` and `BytesMut` report their current length as `usize`, including
without `std`. For a slice writer this is the unwritten suffix.
A `DirectAccess<T>` makes it available through `remaining_len()` when
`T: Unpin + KnownLen` and `T::Length: From<u8> + PartialEq`.
The query keeps the value's length type and cannot fail. The access
answers `at_end()` by comparing the count to zero. Neither query needs
a read capability.

## Exact remaining length

`ExactLen` extends `AtEnd` and reports the exact byte length from the
current cursor to normal EOF without reading. Its associated `Length` is
chosen by the source. Memory readers report `usize`. A source that never
reaches normal EOF may report the zero-sized `Infinite`. A subsequent IO
failure can still end a read early. Ordinary readers need only implement
the capabilities they provide.

The query is `poll_remaining_len`, which can wait: a received stream knows
its final size only once the peer sends it. It fails with the source's
`RemainderError` when the length cannot be known, such as after a reset.
Both queries share this error type, which is `!` for memory sources.
Inside an operation, `remaining_len()` awaits the length query.
On an always-ready host, use `sync_at_end()` and `sync_remaining_len()`
or their `_unpin` forms.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{adapters::ReadLimit, prelude::*};

#[call(sync)]
async fn bounded_len<F: ExactLen<Length = usize>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<u8, <F as AtEnd>::RemainderError> {
    ReadLimit::new(io, 4u8).remaining_len().await
}
let mut input = &b"abc"[..];
assert_eq!(input.sync_at_end_unpin(), Ok(false));
assert_eq!(input.sync_remaining_len_unpin(), Ok(3usize));
assert_eq!(input.sync_bounded_len_unpin(), Ok(3u8));
assert_eq!(input, b"abc");
```

Slices, `Bytes`, `BytesMut`, `VecDeque<u8>`, and the standard-library
`Cursor` over byte arrays, slices, vectors, boxed slices, `Bytes`, or
`BytesMut` support both queries. A cursor positioned past its end reports
EOF and zero remaining bytes. `Chunked` forwards both queries to its inner
source.

## Byte budgets

`ReadLimit::new(io, quota)` and `WriteLimit::new(io, budget)` wrap a source
or sink. Call them with an access inside an operation or with a receiver
outside it. At zero, a read reports EOF and a write accepts no bytes,
which `write_all` reports as zero progress, and an `AtEnd` query on a read
quota answers the end. Both answer at the boundary without polling the inner
view. The budget survives Pending and
cancellation. `into_parts` returns `io` and the remaining `quota` or `budget` in a
struct. `borrowing(io, &mut budget)` updates a budget stored by the caller.
Each adapter of this crate forwards the capabilities it does not change: a
read budget writes, a write budget reads, a metadata merger writes and an
options mapping reads, as the wrapped IO does. Both budgets count bytes only:
items pass through them uncounted, at a spent budget too.

`ReadLimit<IO, L = usize, B = L>` and `WriteLimit<IO, L = usize, B = L>`
use a logical byte budget of type `L: ByteLength`. All
unsigned integer widths, `Infinite`, and custom quotas are supported. A
single transfer is bounded by `usize`. An early EOF can leave unused quota.
Exact length reports the minimum of the remaining quota and the inner
source's exact length. A write budget supports `Write` and `WriteLent`,
lending at most what remains.

`Min<Rhs>` takes both operands by value and has an associated `Output`.
For the built-in lengths, a finite right operand selects the result type and
`Infinite` on the right preserves the left type. A source's length alone
needs no arithmetic bounds. A custom `ByteLength` limits one request with
`limit(maximum)` and deducts the accepted byte count with `deduct(count)`.
Both counts are `usize`. The budget retains its full width across calls.
Querying a limited source additionally
requires `F::Length: Min<L>`. Querying the original source needs none of
these quota bounds.

For example, a write budget can check a bounded payload:

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{adapters::WriteLimit, calls::WriteAllError, prelude::*};

/// Write `payload` only if it fits in `room` bytes; report what is left.
#[call(sync)]
async fn write_bounded<F: Write<(), Report = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    payload: &[u8],
    room: usize,
) -> (usize, Result<(), WriteAllError<F::Error>>) {
    let mut bounded = WriteLimit::new(io, room);
    let result = bounded.write_all(payload, ()).await;
    (bounded.into_parts().budget, result)
}

fn main() {
    let mut output = Vec::new();
    let (left, result) = output.sync_write_bounded_unpin(b"abc", 2);
    assert_eq!((left, output.as_slice()), (0, &b"ab"[..]));
    assert_eq!(result.unwrap_err().completed(), 2);
}
```

## Forwarding capabilities

A wrapper family can declare its complete set of capabilities with
`nitori_io::declare_capabilities!`. Use `pass` for transparent forwarding,
`with(helper)` for a checked or adjusted call, `own` for an independent
implementation and `none` for an unavailable capability. When a helper
maps errors, `Read`, `AtEnd`, `Write` and `Flush` can specify the resulting
type with `=> ErrorType`. Their sub-capabilities inherit that type.
The macro is intended for adapter authors and its syntax is unstable.

## Skipping

`Skip` advances the read cursor without delivering bytes. The maximum and
the count returned by one `poll_skip` are both `usize`. A positive maximum
yields `Some(n)` for one to that many bytes, or `None` at EOF. A zero
maximum still reaches the host. It can report `Some(0)` for no progress,
`None` at EOF, or a terminal error. `Pending` and `Err` consume nothing.

A loan of a view and `Chunked` forward `Skip` to the same cursor.
`ReadLimit` bounds each request by its remaining `ByteLength` quota,
deducts only the bytes consumed and answers EOF without polling the
parent once the quota is spent. Cancelling a skip leaves the quota in
step with the source.

Wrap a reader with `ReadSkip::new(io)` to skip by reading up to 8 KiB into
a stack buffer on each poll and dropping the bytes. `ReadChunkSkip::new(io)`
takes a chunk of at most the maximum and drops it without copying. Both
wrappers forward the inner family's other capabilities.

`calls::skip_exact(io, length)` accepts a budget of any `L: ByteLength`.
Use a typed length such as `4u64` when the width is otherwise unknown.
Each poll requests at most `usize::MAX` bytes and never more than the
remainder. A zero length succeeds without polling. On early EOF or host
failure, `SkipExactError` reports the unspent length in the original type.
`calls::skip_to_end(io)` requests `usize::MAX` bytes per poll until EOF,
without accumulating a total. Only a host error can make it fail.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    adapters::ReadLimit,
    calls::SkipExactError,
    prelude::*,
};

/// Skip the first `header` bytes of a frame of `length`, then the rest.
#[call(sync)]
async fn skip_frame<F: Skip>(
    io: &mut impl ReceiverAccess<Family = F>,
    length: u64,
    header: u64,
) -> (Result<(), SkipExactError<F::Error, u64>>, Result<(), F::Error>) {
    let mut frame = ReadLimit::new(io, length);
    let header = frame.skip_exact(header).await;
    (header, frame.skip_to_end().await)
}

let mut input = &b"framenext"[..];
let (header, rest) = input.sync_skip_frame_unpin(5, 2);
assert!(header.is_ok() && rest.is_ok());
assert_eq!(input, b"next");

// With the std feature, a bridged reader can skip by reading.
# #[cfg(feature = "std")]
# {
use nitori_io::{adapters::ReadSkip, bridge::Std};
use std::io::Cursor;
let mut reader = ReadSkip::new(Std::new(Cursor::new(b"abcdef")));
assert_eq!(reader.sync_skip_unpin(4).unwrap(), Some(4usize));
# }
```

## Reading across segments

A source whose reads stop at the end of each segment, such as the payload of
one frame, reads as one stream when its family implements
`nitori_call::Segmented`: an operation moves it into its next segment,
skipping what does not belong to the stream, or records the end or a failure
in the source's state. `adapters::SegmentJoin` runs that operation when the
current segment is used up, before each read, chunk read, skip and end query,
and then lets the source answer. The errors are the source's, which take the
error of moving into the next segment with `From`. Exact remaining lengths,
writes and items are not offered.

The running operation stays in a `nitori_call::CallSlot` across cancellation.
`SegmentJoin::new(io)` holds the slot inline, which makes the wrapper
`!Unpin`: pin it with `pin!` or `Box::pin`. `SegmentJoin::borrowing(io,
slot)` uses a slot already pinned by its holder, such as a field of a pinned
reader, so that an operation cut short continues when the reader lends the
stream again. Neither allocates.

## Writing in units

A sink that writes a payload as one unit, such as one frame whose length is
the payload's, implements `WriteUnit`: its operation `WritePayload` writes the
payload that each poll lends it in the view of the family `WithPayload<F>`,
next to the sink's own view. The operation reads the payload's length on its
first poll and the bytes on each poll, since an operation kept across polls
cannot hold a borrow of them.

An empty byte write goes to `WriteUnit::poll_write_empty`. Its default uses
`poll_flush` for sinks where that only checks write status. Sinks whose
flush has side effects or misses terminal write errors must override it.

`adapters::UnitWriteBuffer::new(sink, storage)` collects writes into storage
the application gives, any `B: AsRef<[u8]> + AsMut<[u8]>` such as `[u8; N]`
or `Box<[u8]>`, and refuses empty storage with `ZeroCapacityError`, which
hands both back. The storage's length is the most a unit holds, and the
buffer never allocates. It is a sink of `Write<()>` and `Flush`, with the
errors of the sink's `Flush`. A nonempty write copies what fits into the free
room, writing out a full buffer as one unit first. An empty write reaches
`WriteUnit::poll_write_empty` so the sink can report a terminal error without
starting a new unit or flushing. A flush writes out what the storage holds,
if anything, and then flushes the sink.

The unit being written runs in a `nitori_call::CallSlot` held inline, so the
buffer is `!Unpin`: pin it with `pin!` or `Box::pin`. A write or flush cut
short leaves the unit running, and the next write or flush finishes it
before anything else; the storage does not change meanwhile. A failed unit
write returns its error and leaves the storage as it was, so the next nonempty
write or flush writes the same bytes again as a new unit, which the sink may
refuse after a failure. Dropping the buffer discards what the storage holds,
so flush first; a unit still being written is dropped with it, which cancels
it as the sink's operation defines.

## Metadata and reports

Each `poll_read` reports one `ReadSegment { count, metadata }`: the bytes it
put into the destination and the `Read::Metadata` they share, such as whether
they arrived in 0-RTT. A segment has one metadata value, so a fill stops where
the attributes of the source's bytes change, leaving the destination short;
a chunk of `ReadChunk` likewise ends there, in a `ChunkSegment { chunk,
metadata }`. Each `poll_write` reports one `WriteSegment { count, report }`,
with what accepting the bytes produced as `Write::Report`; how the caller
wants the bytes written is the write options it passes (see
[Write options](#write-options)). `None` is no segment: EOF or no progress for reads, nothing accepted for
writes.

The associated types have no defaults. A host without attributes writes
`type Metadata = ()` or `type Report = ()`, and an adapter that forwards a
host names the host's types, so a forgotten forward fails to compile instead
of dropping the attributes. The operations made of several segments return
the segments' values merged with `Combine`, whose `Default` value is what
no segments merge to; `()` implements it. The chunk sequences yield each
`ChunkSegment` instead.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{Combine, calls::ReadExactError, prelude::*};

/// Whether some bytes arrived early.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Early(bool);
impl Combine for Early {
    fn combine(self, next: Self) -> Self {
        Early(self.0 || next.0)
    }
}

/// A request's bytes and whether some of them arrived early.
struct Received {
    bytes: [u8; 4],
    early: Early,
}

#[call(sync)]
async fn request<F: Read<Metadata = Early>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Received, ReadExactError<F::Error>> {
    let mut bytes = [0; 4];
    let early = io.read_exact(&mut bytes.as_mut_slice(), 4).await?;
    Ok(Received { bytes, early })
}
```

`MergedMetadata::new(io, accumulator)` presents a source with
`Metadata = ()` and combines successful reads' metadata into the
accumulator. This includes chunk reads and received items. Skipping, end queries and length
queries pass through. The accumulator persists across calls on a wrapped receiver.
Use `into_parts` to recover it or `MergedMetadata::borrowing(io, &mut accumulator)`
to update a caller-owned value.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    Combine,
    adapters::MergedMetadata,
    Value,
    calls::ReadArrayError,
    prelude::*,
};

/// Whether some bytes arrived early.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Early(bool);
impl Combine for Early {
    fn combine(self, next: Self) -> Self {
        Early(self.0 || next.0)
    }
}

/// Reads from sources without metadata only.
#[call(sync)]
async fn pair<F: Read<Metadata = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    Ok(io.read_array::<2>().await?.value)
}

#[call(sync)]
async fn early_pair<F: Read<Metadata = Early>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Value<[u8; 2], Early>, ReadArrayError<F::Error>> {
    let mut merging = MergedMetadata::new(io, Early::default());
    let value = pair(&mut merging).await?;
    Ok(Value {
        value,
        metadata: merging.into_parts().merged,
    })
}
```

## Write options

`Write<O>` is generic over the write options `O`: what the caller wants
done with a segment's bytes, such as the priority of a send or the path it
takes. Each `poll_write` borrows the segment's `&O`, and `Error`, `Report`
and, for lending, `Buffer` are chosen for each `O`, so a sink can implement
several options types, for example `Write<()>` beside `Write<O>` when `O`
has a default. Memory sinks and bridges take none: `Write<()>`. An adapter
that forwards a sink, such as a loan of a view, `Chunked`, a write budget
or `ReadSkip`, forwards every options type of the sink.

An item is sent with options in the same way (see [Items](#items)).

A written value carries its options as a `Value { value, metadata }`,
whose `metadata` is the options of its bytes, as it is the metadata of
the bytes a value was read from.

`adapters::MappedOptions::new(sink, map)` wraps a sink
of `Write<O>` with other options: for a `map` that implements
`adapters::MapOptions<M, Options = O>`, it gives each segment the options
`map.map_options(&m)` lends for the `m` it is written with, making a sink of
`Write<M>`; a copy from a source with metadata `M` then chooses the options
of each segment from its metadata. The mapping lends options it keeps, so it
chooses among a few ready ones, as below, or lends a part of what it is
given; one that computes the options keeps the result in itself and lends
it.

```rust
#![feature(impl_trait_in_assoc_type)]
use bytes::Buf;
use nitori_call::family_receiver;
use nitori_io::{WriteSegment, adapters::{MapOptions, MappedOptions}, prelude::*};
use std::{num::NonZeroUsize, pin::Pin, task::{Context, Poll}};

/// How urgently bytes are to be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Priority(u8);

/// A sink that records each segment with its priority.
#[derive(Default)]
struct Sent(Vec<(Vec<u8>, Priority)>);
family_receiver!(impl [] for Sent);
impl Write<Priority> for Sent {
    type Error = !;
    type Report = ();
    fn poll_write<'v, B: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut B,
        priority: &Priority,
    ) -> Poll<Result<Option<WriteSegment<()>>, !>>
    where
        Self: 'v,
    {
        let bytes = input.copy_to_bytes(input.remaining()).to_vec();
        let count = NonZeroUsize::new(bytes.len());
        host.get_pin_mut().get_mut().0.push((bytes, *priority));
        Poll::Ready(Ok(count.map(|count| WriteSegment { count, report: () })))
    }
}

/// Whether bytes arrived early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Early(bool);

/// Lends one of two priorities by whether bytes arrived early.
struct ByArrival {
    early: Priority,
    late: Priority,
}
impl MapOptions<Early> for ByArrival {
    type Options = Priority;
    fn map_options<'a>(&'a mut self, early: &'a Early) -> &'a Priority {
        if early.0 { &self.early } else { &self.late }
    }
}

// Early bytes are sent first.
let urgency = ByArrival { early: Priority(0), late: Priority(7) };
let mut sink = MappedOptions::new(Sent::default(), urgency);
sink.sync_write_all_unpin(&b"ab"[..], Early(true)).unwrap();
sink.sync_write_all_unpin(&b"c"[..], Early(false)).unwrap();
let sent = sink.into_parts().io;
assert_eq!(sent.0, [(b"ab".to_vec(), Priority(0)), (b"c".to_vec(), Priority(7))]);
```

`MappedOptions::new(sink, FixedOptions(o))` gives every segment the sink
options `o`, so the wrapped sink implements `Write<M>` for every `M`,
including `()`. `MappedOptions` can own its mapping or borrow it mutably
and can wrap a view, receiver, or access. It supports `Write`, `WriteLent` and `SendItem` when the sink does. The mapping is called on every write of a segment, a write that
waits included; a fill's options are mapped when it returns `Filled`, not
when it gives up, and the sink
gets a clone of the options the mapping lends, so lending needs
`Options: Clone`. For an item the mapping is called on every poll that offers
one, a poll that waits included, and its options are lent, not cloned.

```rust
#![feature(impl_trait_in_assoc_type)]
# use bytes::Buf;
# use nitori_call::family_receiver;
# use nitori_io::WriteSegment;
# use std::{num::NonZeroUsize, pin::Pin, task::{Context, Poll}};
# #[derive(Clone, Copy, Debug, PartialEq, Eq)]
# struct Priority(u8);
# #[derive(Default)]
# struct Sent(Vec<(Vec<u8>, Priority)>);
# family_receiver!(impl [] for Sent);
# impl Write<Priority> for Sent {
#     type Error = !;
#     type Report = ();
#     fn poll_write<'v, B: Buf + ?Sized>(
#         host: Pin<&mut Self::ReceiverView<'v>>,
#         _: &mut Context<'_>,
#         input: &mut B,
#         priority: &Priority,
#     ) -> Poll<Result<Option<WriteSegment<()>>, !>>
#     where
#         Self: 'v,
#     {
#         let bytes = input.copy_to_bytes(input.remaining()).to_vec();
#         let count = NonZeroUsize::new(bytes.len());
#         host.get_pin_mut().get_mut().0.push((bytes, *priority));
#         Poll::Ready(Ok(count.map(|count| WriteSegment { count, report: () })))
#     }
# }
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    adapters::{FixedOptions, MappedOptions},
    calls::WriteAllError,
    prelude::*,
};

/// Writes only to sinks without options.
#[call(sync)]
async fn greet<F: Write<(), Report = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<(), WriteAllError<F::Error>> {
    io.write_all(&b"hello"[..], ()).await
}

#[call(sync)]
async fn urgent_greeting<F: Write<Priority, Report = (), Error = !>>(
    io: &mut impl ReceiverAccess<Family = F>,
) {
    greet(&mut MappedOptions::new(&mut *io, FixedOptions(Priority(0)))).await.unwrap();
}

let mut sink = Sent::default();
sink.sync_urgent_greeting_unpin();
assert_eq!(sink.0, [(b"hello".to_vec(), Priority(0))]);
```

## Items

`ReceiveItem` and `SendItem<Item, O>` move discrete items, such as datagrams.
An item keeps its boundaries: one poll delivers or accepts a whole owned
item, or none. They are independent of `Read` and `Write`.

`receive_item()` completes with `Some(Value { value, metadata })`, an item and
its `ReceiveItem::Metadata`, or with `None` once the source has ended normally;
it answers `None` from then on. A source that never ends normally answers no
`None`. Waiting and failing consume no item, so dropping an operation that
waits loses none.

`calls::send(io, item, options)` sends an item the operation owns and
returns the sink's `SendItem::Report`. When it fails or is dropped before it
completes, an item the sink did not accept is dropped with it. A sink that
answers that it accepts nothing is a `SendError::SendZero`. To keep the item
instead, hold it in a slot, an `Option<Value<Item, &O>>` whose `metadata`
borrows the options, and call `send_item(&mut slot)`: the slot is empty once
the item is accepted, and still holds it after waiting, a failure, `None` or a
cancellation. An empty slot still reaches the host, which can report its
terminal error or answer `None`.

A sink may implement `SendItem` for several item and options types, each with
its own `Report` and `Error`. `()` is no options. Acceptance does not imply
flushing or remote delivery; a sink that keeps items hands them on with
`Flush`.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call, family_receiver};
use nitori_io::{Value, calls::SendError, prelude::*};
use std::{collections::VecDeque, pin::Pin, task::{Context, Poll}};

/// Receives the items it was made with, and sends at most two.
struct Endpoint {
    incoming: VecDeque<String>,
    sent: Vec<String>,
}
family_receiver!(impl [] for Endpoint);

impl ReceiveItem for Endpoint {
    type Item = String;
    type Metadata = ();
    type Error = !;
    fn poll_receive_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<Option<Value<String, ()>>, !>>
    where
        Self: 'v,
    {
        // No item is added later: empty is the end, and there is no waiting.
        let item = host.get_pin_mut().get_mut().incoming.pop_front();
        Poll::Ready(Ok(item.map(|value| Value { value, metadata: () })))
    }
}

impl SendItem<String, ()> for Endpoint {
    /// How many items were sent, this one included.
    type Report = usize;
    type Error = !;
    fn poll_send_item<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        value: &mut Option<Value<String, &()>>,
    ) -> Poll<Result<Option<usize>, !>>
    where
        Self: 'v,
    {
        let sent = &mut host.get_pin_mut().get_mut().sent;
        if sent.len() == 2 {
            return Poll::Ready(Ok(None));
        }
        Poll::Ready(Ok(value.take().map(|Value { value, .. }| {
            sent.push(value);
            sent.len()
        })))
    }
}

/// Receive one item and send it back in upper case.
#[call(sync)]
async fn shout<F>(io: &mut impl ReceiverAccess<Family = F>)
where
    F: ReceiveItem<Item = String, Error = !> + SendItem<String, (), Error = !>,
{
    if let Ok(Some(item)) = io.receive_item().await {
        io.send(item.value.to_uppercase(), ()).await.unwrap();
    }
}

let mut io = Endpoint { incoming: ["a".to_owned()].into(), sent: Vec::new() };
io.sync_shout_unpin();
assert_eq!(io.sent, ["A"]);
assert_eq!(io.sync_receive_item_unpin(), Ok(None));
assert_eq!(io.sync_send_unpin("b".to_owned(), ()).unwrap(), 2);

// It sends no more: `send` drops the item, a slot keeps it.
let refused = io.sync_send_unpin("c".to_owned(), ());
assert!(matches!(refused, Err(SendError::SendZero)));
let mut slot = Some(Value { value: "c".to_owned(), metadata: &() });
assert_eq!(io.sync_send_item_unpin(&mut slot), Ok(None));
assert_eq!(slot.unwrap().value, "c");
```

The adapters pass items through as they pass bytes they do not change:
a loan of a view, `Chunked`, both budgets and both skipping wrappers forward
both capabilities, `MergedMetadata` merges the metadata of the received
items and forwards sends, and `MappedOptions` maps the options of the sent
items and forwards receives. `SegmentJoin` and `UnitWriteBuffer`, which make a
stream of bytes, offer neither.

## Lending storage

A sink that implements `WriteLent<O>` lends its own storage, so a source can
produce bytes straight into it. In one poll `poll_write_lent` grants between
one and `wanted` bytes and calls the fill with a `&mut LentBuffer` that holds
at most the granted count. The fill puts a prefix into `buffer()`, a
`bytes::buf::Limit` it can pass to `Read::poll_read`, and returns
`Filled { value, options }`: its value and the write options of the
bytes it put, which the sink writes them with if it keeps them. The grant
therefore does not depend on the options. The fill can also give up with
its own error, which writes nothing. The sink then counts
what it keeps from its own storage, not from what the fill reports, and
answers a `LentOutcome`: `Kept(LentSegment { count, report, value })` with at
least one byte, `NotKept(value)` when no byte was put or the loan was broken
by bypassing the limit, or `GaveUp(error)`. `None` means the sink accepts no
byte, like a full slice or a write budget at its boundary. The fill runs at
most once per poll and not at all on `Pending`; it cannot await, so a source
it reads from polls synchronously.

A sink lends with `LentBuffer::new` on storage that has room for the grant,
and takes the storage back with `into_storage` if it counts through it. A
sink that lends also implements `Write` with the same options; neither is
derived from the other.

```rust
use bytes::BufMut;
use nitori_io::{Filled, LentOutcome, LentSegment, PollWriteExt};
use std::{num::NonZeroUsize, pin::Pin, task::{Context, Poll, Waker}};

let mut sink = bytes::BytesMut::new();
let mut cx = Context::from_waker(Waker::noop());
let Poll::Ready(Ok(Some(LentOutcome::Kept(LentSegment { count, .. })))) = Pin::new(&mut sink)
    .poll_write_lent(&mut cx, NonZeroUsize::new(8).unwrap(), |lent| {
        lent.buffer().put_slice(b"abc");
        Ok::<_, !>(Filled { value: (), options: () })
    })
else { panic!("a memory sink lends at once") };
assert_eq!((count.get(), &sink[..]), (3, &b"abc"[..]));
```

## Copying

Three operations copy from a source to a sink until the source ends, chosen by
what the two implement, with no specialization:

- `calls::copy_chunks(source, sink, chunk_maximum)` takes chunks from a
  `ReadChunk` source and writes each completely; owned chunks such as `Bytes`
  can reach the sink without a copy.
- `calls::copy_into_lent(source, sink, chunk_maximum)` reads from a source
  with `Read` and `AtEnd` straight into the storage a `WriteLent` sink lends,
  in the same poll. A source that has to wait gives the loan up, so
  cancellation during the wait loses nothing. When the sink lends no
  storage, the copy checks for EOF without consuming bytes. It succeeds
  at EOF, reports zero progress if a byte is available, or returns
  `CopyIntoLentError::AtEnd` if the query fails.
- `calls::copy_buffered(source, sink, buffer)` reads into a buffer of the
  caller's and writes it out, for a source and a sink with only `Read` and
  `Write`. An empty buffer is an `InsufficientCapacityError` before any IO.

A copy writes each segment with the metadata it was read with as its write
options: the source has `Metadata = M`, the sink implements `Write<M>`
(`WriteLent<M>` for `copy_into_lent`, which also needs `M: Clone` to merge
the metadata it gives the sink), and the copy takes no options of its
own. `copy_buffered` writes a segment completely before reading the next, so
bytes of different metadata are never written together. A copy from a
source without metadata into a sink without options is `()` to `()`. For
a sink that takes other options, wrap it in `adapters::MappedOptions`,
with a `MapOptions` mapping to choose them from each segment's metadata, or
with `FixedOptions` to write the whole copy with one (see [Write options](#write-options)).

Each returns a `CopyTotal { count, metadata, report }` with the count as a
`u64` and the segments' metadata and reports merged with `Combine`. Their
errors carry the bytes copied before the failure; a sink that accepts nothing
is a `WriteZeroError<u64>`. A single copy must transfer at most `u64::MAX`
bytes. For a larger transfer, use successive `ReadLimit` regions. If the
sink accepts more than this limit, the checked total panics and accepted
bytes remain in the sink. To copy exactly `n` bytes, wrap the source with
`ReadLimit::new(source, n)` and compare the count with `n`. Dropping
`copy_chunks` or `copy_buffered` while it writes loses the bytes it has taken
from the source and the sink has not accepted, and so does a write failure or
zero progress, which reports only the count.

They take two accesses, so they are called as functions inside operations or
through their `{Name}HostExt` on a pair of receivers.

## Progress, errors, and cancellation

Basic polls report a completed prefix before a later error. `Pending` and `Err`
consume no new input and do not advance buffer cursors. Hosts register wakeups
before Pending and may not retain pointers into a poll's temporary buffer borrow.
Resource registration and its cleanup remain the host's responsibility.
The host is not told when a waiting operation is dropped, so the waker of that
wait can stay registered. A host of items keeps at most one for each receiver
or sender, that of its latest wait: the next poll replaces it, and a poll that
answers or dropping the receiver or sender withdraws it. An event that several
of them wait for, such as an arrival, a close or the end of the layer below,
wakes them all, since a single wake-up could go to a wait that no longer
exists.

`ReadExact` checks full destination capacity on its first poll, before touching
the source, and limits subsequent reads to the remaining length. `ReadToEnd`
reports only newly appended bytes. If its destination fills before EOF is
confirmed, it reports a `DestinationFullError`, even for an exactly fitting source; it
does not consume a probe byte.

Each derived operation has its own error type in `calls`, defined alongside
the operation and containing only failures that operation can produce.
`IncompleteError`, `InsufficientCapacityError`, `DestinationFullError`, and
`WriteZeroError` are reusable error primitives in `error`. `IncompleteError` and
`InsufficientCapacityError` keep their fields private so that the completed count
is always below the expected one and the available room below the required one;
`IncompleteError::new` checks the former. Match operation error variants directly to recover their structured
fields; `completed()` reports prior progress and
`host_error()` borrows the original host failure. `ReadChunksError` always
contains a host error, so its accessor returns `&E`; enum accessors return
`Option<&E>`.

All operation errors derive SNAFU. Construction and progress access impose no
diagnostic bounds on host errors, including borrowed payloads without `Debug`
or `Display`. Standard `Error` and the original source chain are available
when the host error implements `Error + 'static`. Primitive variants delegate
diagnostics transparently; host variants retain the original source directly.
Array/numeric failures report progress but do not return the partial array.

`write::Write` borrows its input cursor and its options, and advances the
cursor by the accepted count.
`WriteAll` takes any `Buf` by value; pass `&mut buffer` to keep the cursor,
which after a failure or cancellation holds the unaccepted tail. Its errors
report the total accepted bytes. A write that accepts nothing of nonempty input,
`None`, is a `WriteZeroError` failure. Accepted bytes do not imply flushing or remote delivery.

Derived operations retain progress across Pending. Dropping a call does not
roll back earlier successful reads or writes. External borrowed cursors retain
their progress; owned inputs, partial arrays, and undelivered owned storage are
dropped with their owner. Cancellation has no ordinary completion result.

Empty basic Read/Write requests still reach the host, allowing terminal errors
to take precedence. Zero-length Exact/Array/Chunks and an empty WriteAll complete
locally without checking the host, with the default metadata or report. ReadToEnd with zero destination capacity
fails locally. Empty basic reads do not establish EOF.

## Chunks and conversion helpers

Chunk sequences yield one nonempty bounded chunk per poll and never collect
the whole sequence. Read an execution as a Stream to receive
`ControlFlow::Continue(segment)` for each `ChunkSegment`, then one `Break` with the final
value; awaiting it drops the chunks. Inside an operation, pin the child and
await `child.as_mut().next()` to relay its chunks and observe its final value.

`helpers::poll_read_from_chunk` copies a single bounded chunk into the destination,
reporting the chunk's metadata.
The host must perform its terminal-error checks before delegating, especially
for an empty destination. `helpers::poll_chunk_from_read` takes explicit
`&mut Option<Storage>`, creation, and finalization arguments. It retains empty
storage across Pending, caps each read to the current request, and moves storage
to finalization on success. The finalizer exposes exactly the new bytes. Use a
bounded BufMut view when limiting allocation: growable Vec/BytesMut capacity is
not a hard `remaining_mut()` limit. Fallible allocation and allocation-error
mapping belong to the caller, which can prepare storage in advance. Neither
helper adds blanket impls or recursive defaults.

Flush/Close contracts, dynamic host adaptation, and higher-level codecs
remain outside this first implementation.

## Verification

From the repository root, run the checks listed in the root README. The focused
suite is `cargo test --locked -p nitori_io`; it includes execution on hosts,
operations written with `#[call]`, Pending/wakeup behavior, typed errors, buffer
ownership, cancellation, conversion helpers, and numeric decoding.

For the optional bridges, also run `cargo test --locked -p nitori_io --features tokio`, `cargo test --locked -p nitori_io --features futures`,
and `cargo test --locked -p nitori_io --all-features`. The bridge tests
exercise pinned non-Send hosts, wakeups, error identity, partial progress,
segmented buffers, cancellation followed by a different chunk maximum, and
codecs for the async reader traits running inside an operation.
