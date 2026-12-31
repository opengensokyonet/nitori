# nitori_codec

Experimental encoding and decoding of values on the sources and sinks of
`nitori_io`. Requires Rust nightly.

## Values on sources and sinks

Implement `DecodeOn<A>` to read a value and `EncodeOn<A>` to write it.
The parameter `A` is the access borrowed for the operation, `&mut S`
(`BorrowedIo`, whose `Owner` is `S`), so an implementation reads
`impl<'x, S: ReceiverAccess<…>> DecodeOn<&'x mut S> for X`. Implement them
for any `S: nitori_call::ReceiverAccess` whose family has the required IO
capabilities. This includes call slots and types that offer access through
`ProvideAccess`. The methods return the associated future types
`DecodingOn` and `EncodingOn`, written as `impl Future` with
`impl_trait_in_assoc_type`. The framework requires the implementation for
every lifetime of the borrow, so `Error`, `Decoded`, `Output` and `Encoded`
must not depend on it.

The framework supplies `DecodeFrom<S, How>` and `EncodeInto<S, How>` as
the entry points. Decode and encode fields through `decode` and `encode`
or their `DecodeFrom` and `EncodeInto` entry points.

Inside an operation, `Decode` and `Encode` borrow an access through
`io.decode::<V>()` and `io.encode(value)`. On an executor such as a
memory buffer, `DecodeHostExt` and `EncodeHostExt` run the codec as the whole
operation of a call, with `sync_` versions for executors that never wait.
Use `nitori_codec::prelude::*` to import the codec and extension traits.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_codec::prelude::*;
use nitori_io::{Read, calls::ReadArrayError};

#[call(sync)]
async fn swap<F: Read<Metadata = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    let [first] = io.decode::<[u8; 1]>().await?;
    let [second] = io.decode::<[u8; 1]>().await?;
    Ok([second, first])
}

let mut input = &b"abcd"[..];
assert_eq!(input.sync_swap_unpin().unwrap(), *b"ba");
assert_eq!(input.sync_decode_unpin::<[u8; 2]>().unwrap(), *b"cd");

let mut output = Vec::new();
output.sync_encode_unpin(*b"xy").unwrap();
output.sync_encode_unpin(&b"z"[..]).unwrap();
assert_eq!(output, b"xyz");
```

Byte arrays decode from a source and encode into a sink; slices and `Bytes`
encode. They write with the write options `()`, into sinks of
`Write<()>` (see [Write options](#write-options)). An encoding returns
the sink's reports of the bytes written, merged with `Combine`.

## Values that keep their IO

With `OnAccess`, the default mode, the framework takes an access by value
or as a mutable borrow. With `OnReceiver`, it owns the receiver for the call
that decodes the value or encodes its output. The compiler can infer the
mode from the IO argument.

`DecodeOn::Decoded` defaults to the value itself, and `EncodeOn::Encoded`
defaults to `EncodeOn::Output`. When the value keeps its source, set
`Decoded = KeepsIo<Self>`. When the output keeps its sink, set
`Encoded = KeepsIo<Self::Output>`. Build the value with `KeepsIo::new`,
which gives the closure a `Vacant` slot for the IO. The framework fills
the slot with the access or receiver once the value is decoded or encoded.

Implement `staged::MapIo` for the value that holds the IO. The derive
supports structs and enums. Use `#[map_io(S)]` when `S` is the IO type
parameter, or `#[map_io(within = P)]` when a field of type `P: MapIo`
holds it. Each variant keeps the IO in one field. `take_io(value)`
returns `IoParts { value, io }` with a `Vacant` slot in `value` and the
extracted IO in `io`.
`MapIo::map_io` can fill that slot with another IO object.

```rust
#![feature(impl_trait_in_assoc_type)]
use core::future::Future;
use nitori_call::ReceiverAccess;
use nitori_codec::{prelude::*, staged::{IoParts, KeepsIo, MapIo, take_io}};
use nitori_io::{Read, calls::ReadArrayError};

#[derive(MapIo)]
#[map_io(S)]
struct Tagged<S> {
    tag: u8,
    source: S,
}

impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()>>> DecodeOn<&'x mut S> for Tagged<S> {
    type Error = ReadArrayError<<S::Family as Read>::Error>;

    type Decoded = KeepsIo<Self>;

    type DecodingOn = impl Future<Output = Result<Self::Decoded, Self::Error>>;

    fn decode_on(source: &'x mut S) -> Self::DecodingOn {
        async move {
            let [tag] = source.decode::<[u8; 1]>().await?;
            Ok(KeepsIo::new(|source| Tagged { tag, source }))
        }
    }
}

async fn read_tag() {
    let tagged = Tagged::decode_from(b"abc".as_slice()).await.unwrap();
    let IoParts { value: tagged, io: mut source } = take_io(tagged);
    assert_eq!(tagged.tag, b'a');
    assert_eq!(source.sync_decode_unpin::<[u8; 2]>().unwrap(), *b"bc");
}
# nitori_call::__private::run_sync(read_tag());
```

For an enum where only some variants keep IO, implement
`staged::MaybeMapIo` and use `MaybeKeepsIo<Self>` as `Decoded`. Build
the variant with `MaybeKeepsIo::new`. The mapping function runs once
when the variant holds IO and is dropped unused otherwise. The same
decoder works inside `Option`. Only values that always keep their IO
can use `take_io`.

## Bounded payloads

`BoundedPayload<S, L>` reads a declared number of bytes in the length type
`L: nitori_io::ByteLength` (default `usize`). Use `decode` for a single
value, `decode_to_end` to reject trailing bytes, or `finish` to skip to
the boundary. The payload tracks interrupted values independently of its
source. A premature EOF reports the positive number of missing bytes.
Each skip is bounded by both the caller's `usize` maximum and the
remaining payload length. Only the payload deducts the returned count.
A borrowed `PayloadLimit` keeps its full width and can resume a cancelled
`finish` without revisiting previously skipped bytes. If a transfer unwinds before
the limit can account for it, even `finish` returns `PayloadError::Failed`
to avoid skipping into the next payload.
On write, `payload::encode_payload` limits the sink to the declared length
and reports a `ShortPayloadError` if the encoder finishes early.

## Optional values at the end of a source

`Option<T>` decodes from a source whose family implements `nitori_io::AtEnd`.
It queries the source without consuming a byte, returns `None` at the end,
and otherwise decodes `T` as a nested value. A source ending during `T`
is handled by `T`'s decoder. `option::DecodeOptionError` carries the
query error in `AtEnd { source }` or the decoder's error in
`Value { source }`.

On an access, a `T` that keeps its IO keeps it inside `Some`. When the
result is `None`, the access passed to the decoder is dropped. For a staged
`T` that keeps an owned receiver, use `T::decode_from` with `OnReceiver`.

```rust
use nitori_codec::prelude::*;

let mut input = b"x".as_slice();
assert_eq!(input.sync_decode_unpin::<Option<[u8; 1]>>().unwrap(), Some(*b"x"));
assert_eq!(input.sync_decode_unpin::<Option<[u8; 1]>>().unwrap(), None);
```

## Observing byte transfers

Use `progress::Progress::borrowing(io, &mut tracker)` on a receiver or
access to observe one operation without allocating a whole-value identity.
A `bool` records whether any bytes may have moved. Implement
`progress::TrackProgress` for a protocol state to receive one notification
per transfer. The callback can run during unwind and must never panic.

Reads, chunk reads, skips, writes and loans arm a guard before entering
the host. A zero skip, EOF, a rejected or empty loan, `Pending` and a
normal error leave the tracker unchanged. A committed transfer or unwind
calls `progressed`. Length queries and flushes pass through. The caller
decides whether the operation can resume.

```rust
use nitori_codec::progress::Progress;
use nitori_io::prelude::*;

let mut moved = false;
let mut input = b"abc".as_slice();
Progress::borrowing(&mut input, &mut moved)
    .sync_skip_exact_unpin(2u64).unwrap();
assert!(moved);
assert_eq!(input, b"c");
```

## Values that must not stop midway

A value can fail, or its future can be dropped, after it read or wrote
some of its bytes. The resource then no longer lines up with values: the
next value would start inside this one. `Whole<T>` decodes or encodes its
`T` on a `whole::TrackedAccess` over the access it borrowed, whose
capability calls tell the resource which value they belong to. Once a
call of the value moves bytes, the resource records the value as midway
and refuses every call that is not the value's own
(`PoisonError::Midway`), until the value completes. A value that fails
after it moved bytes interrupts the resource for good
(`PoisonError::Interrupted`). A tracked call that unwinds also interrupts
the resource because it may have moved bytes before panicking. An error
returned before the first byte, such as at the end of the source, leaves
the resource as it was. A call that
does not go through a `Whole` value belongs to no value; the calls of a
non-`Whole` field inside a `Whole` value belong to the value around it.

Wrap the receiver or access in `Poisonable::new(io)` to keep one
`PoisonState` across values. Reads, skips, length queries, writes, loans
and flushes all check this state before calling the host. Calls preserve
metadata, chunks, write options and reports. `PoisonableError::Host`
retains the inner failure and `PoisonableError::Refused` identifies an
interrupted or unfinished value. An unwind during a forwarded poll
interrupts the resource even outside `Whole`. A successful standalone
write leaves the resource available for the next operation.

The resource, such as the payload of a frame, does three things: it holds
a `PoisonState`; its family implements `Poison`, whose one method gives
that state to a visitor; and each of its capabilities calls
`PoisonState::check` first and fails with the refusal, queries such as
`AtEnd` and `ExactLen` included. The state hands out the identities: the
outermost `Whole` value takes a new one, and a `Whole` value inside takes
the one of the value around it. While a `Whole` value is midway, its access
must keep reaching the same resource, and the resource must keep its state:
a state replaced, or another resource, can hand out the value's identity
again, and two values then interleave without a refusal. To start over, as
for the next frame, replace the state only while `PoisonState::check`
succeeds outside a capability call, when no value is midway. A resource that
is an access over another one gives its own state, so a value on it marks
only it. `Lent` and the adapters of `nitori_io` pass the visit on to what
they wrap.

A value that completes, or fails after it moved bytes, waits for a view of
the resource to say so. A value that is dropped, at any point, does
nothing: it stays midway, and the resource refuses everyone else from then
on. A value that completes while a `Whole` value inside it was dropped
midway interrupts the resource. Between two `Whole` values the resource is
in line, so a structure whose fields are `Whole` can stop between them; a
structure that must not is itself `Whole`. A `#[call]` operation bounds
only the family, as in `F: Read + Poison` with
`io: &mut impl ReceiverAccess<Family = F>`.

`whole::Tracked<F>` implements the byte capabilities of `nitori_io`: a read, a
skip or a write that gives something moved bytes (a skip that gives
`Some(0)` does not), as does a loan whose bytes the sink kept. Queries and
flushes accept no new bytes of this value. It does not receive or send items, which move no bytes
of a value. A crate that defines another capability implements it
for `Tracked<F>` with `TrackedView::track`, which makes the call as the
value's and records whether it moved bytes.

## Metadata

A source's reads carry metadata, such as whether the bytes arrived in
0-RTT, and decoded values keep it by their structure:

- A base value reads its own bytes and decodes no part through another
  value, such as a byte array here, or a variable-length or fixed-width
  integer of a protocol crate. It decodes only from sources without
  metadata (`Metadata = ()`). A value that holds nothing of its own, such
  as a marker whose value is a constant, counts as a base value even when
  it reads through another value's decoding, since it has no place for the
  metadata.
- `nitori_io::Value<V, M>` decodes `V` from a source with
  metadata `M` and holds `{ value, metadata }`, the merged metadata of the
  bytes `V` read. `V` reads through a `nitori_io::adapters::MergedMetadata`,
  which reports no metadata to it.
- A composite value decodes each part through that part's own decoding and
  reads no bytes itself. It takes the metadata type as a parameter `M`,
  `()` by default, and decodes from sources whose metadata is `M`. Each
  base field is a `Value<Field, M>`; a composite field takes the same
  `M` and is not wrapped again; a part kept to be read in stages, such as a
  payload over the source, reports the metadata of each later read itself.

```rust
#![feature(impl_trait_in_assoc_type)]
use core::future::Future;
use nitori_call::{ReceiverAccess, call};
use nitori_codec::prelude::*;
use nitori_io::{Combine, Read, Value, calls::ReadArrayError};

/// A composite value of two base fields.
struct Header<M = ()> {
    kind: Value<[u8; 1], M>,
    length: Value<[u8; 2], M>,
}
impl<'x, S, M> DecodeOn<&'x mut S> for Header<M>
where
    S: ReceiverAccess<Family: Read<Metadata = M>>,
    M: Combine + Unpin,
{
    type Error = ReadArrayError<<S::Family as Read>::Error>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            Ok(Header {
                kind: io.decode::<Value<[u8; 1], M>>().await?,
                length: io.decode::<Value<[u8; 2], M>>().await?,
            })
        }
    }
}

let mut input = &b"\x01\x00\x05"[..];
let header = input.sync_decode_unpin::<Header>().unwrap();
assert_eq!((header.kind.value, header.length.value), ([1], [0, 5]));
```

A base value does not decode from a source with metadata, which would drop
it:

```compile_fail,E0277
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_codec::prelude::*;
use nitori_io::{Read, calls::ReadArrayError};

#[derive(Default)]
struct Early(bool);
impl nitori_io::Combine for Early {
    fn combine(self, next: Self) -> Self {
        Early(self.0 || next.0)
    }
}

#[call(sync)]
async fn drops<F: Read<Metadata = Early>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    io.decode::<[u8; 2]>().await
}
```

## Write options

A sink's writes take options, the `O` of `nitori_io::Write<O>`, such as
how urgently the bytes are to be sent, and encoded values give them by the
same structure as metadata:

- A base value writes with the options `()`, into sinks of `Write<()>`.
- `Value<V, O>` encodes `V` into a sink of `Write<O>` with `metadata` as the
  options of every byte `V` writes. A sink wrapped with
  `nitori_io::adapters::MappedOptions::new(sink, FixedOptions(metadata))`
  accepts any options from `V` and passes the fixed options to the sink.
- A composite value takes the options type as its parameter `O` and
  encodes into sinks of `Write<O>`, each base field a `Value<Field, O>`, so
  the bytes of each field are written with that field's options.

A value decoded from a source with metadata `M` holds `M` where it would
hold options. Written into a sink that takes other options, or none,
wrap the sink in `nitori_io::adapters::MappedOptions`, whose
mapping, a `MapOptions`, lends the sink's options for each segment's, or
`FixedOptions` for one set for every segment. The encoded length
of a `Value` is its value's.

```rust
#![feature(impl_trait_in_assoc_type)]
use core::future::Future;
use nitori_call::ReceiverAccess;
use nitori_codec::prelude::*;
use nitori_io::{
    Combine, Value, Write,
    adapters::{FixedOptions, MappedOptions},
    calls::WriteArrayError,
};

/// A composite value of two base fields.
struct Header<O = ()> {
    kind: Value<[u8; 1], O>,
    length: Value<[u8; 2], O>,
}
impl<'x, S, O> EncodeOn<&'x mut S> for Header<O>
where
    S: ReceiverAccess<Family: Write<O, Report: Combine>>,
    O: Unpin,
{
    type Output = <S::Family as Write<O>>::Report;
    type Error = WriteArrayError<<S::Family as Write<O>>::Error>;
    type EncodingOn = impl Future<Output = Result<Self::Output, Self::Error>>;
    fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
        async move {
            let kind = io.encode(self.kind).await?;
            Ok(kind.combine(io.encode(self.length).await?))
        }
    }
}

/// How urgently bytes are to be sent.
#[derive(Clone, Copy)]
struct Priority(u8);

let header = Header {
    kind: Value { value: [1], metadata: Priority(0) },
    length: Value { value: [0, 5], metadata: Priority(3) },
};
// A vector takes no options: give it `()` for every segment.
let mut output = MappedOptions::new(Vec::new(), FixedOptions(()));
output.sync_encode_unpin(header).unwrap();
assert_eq!(output.into_parts().io, b"\x01\x00\x05");
```

## Encoded length

`nitori_io::KnownLen` reports the byte length of a value at once, as its associated
type `Length`. Byte arrays, byte slices and `Bytes` use `usize`.
`Value<V, M>` and `Whole<T>` use their inner value's length and implement
`KnownLen` when it does.

A length that can wait or fail is the exact remaining length of a source,
`nitori_io::ExactLen`, asked through an access: a source can wait to learn
its final size, or return an error when it cannot tell. A value that
writes a source out, such as `payload::Chunks`, tells it through the
access it provides (see below); it does not implement `KnownLen`.

When a pair of constructors needs an encoded length, use the plain name
such as `new` or `raw` for the synchronous constructor taking a
`KnownLen` value. Use the `_async` suffix for the constructor taking an
access whose family implements `ExactLen`; it waits for the access's
`remaining_len`.

An entry that accepts both sources wrapped as payloads and values in
memory can take `P: nitori_call::IntoReceiverAccess`. Convert the input once
with `into_receiver_access()`, then ask that access for its length and
encode it. A byte slice becomes a `DirectAccess`. A `Chunks` payload is
already an access and keeps its source's length query and error type.

For a composite value, choose a length type that covers the format's range
and use `Widen` to convert field lengths into it without losing bits.
For example, `usize` field lengths can widen to `u64` on a 32-bit target
that needs to represent lengths larger than `usize`. Add the widened
lengths with saturation so the enclosing constructor can reject a result
above its format's limit.

```rust
use nitori_codec::Widen;
use nitori_io::KnownLen;

let value = b"abc".as_slice();
let len: u64 = Widen::widen(value.known_len());
assert_eq!(len, 3);
```

## Sources as payloads

`payload` writes a source out as the bytes of a value, one wrapper for each
pairing of capabilities, as the copies of `nitori_io::calls` pair them:

- `Chunks { source, chunk_maximum }`: the source hands out owned chunks
  (`ReadChunk`) and the sink accepts bytes (`Write`); shared chunks such as
  `Bytes` reach the sink without being copied.
- `Fill { source, chunk_maximum }`: the sink lends its storage
  (`WriteLent`) and the source reads into it (`Read`). When the sink
  lends no storage, the source checks for EOF without consuming bytes
  (`AtEnd`).
- `Buffered { source, buffer }`: both only read and accept bytes, through
  the caller's buffer; an empty buffer fails.

Each copies until the source ends, writing every segment with the metadata
it was read with as its write options, so the sink takes the source's
metadata type, `()` for a source without metadata. Wrap a sink that takes
other options in `MappedOptions` with a `MapOptions` mapping or `FixedOptions`. Each returns the
copy's total: the count,
the merged metadata of what it read and the merged report of what the sink
accepted. Bound the source to the bytes it is to contribute, such as with
`ReadLimit`. Each wrapper also provides an access to its source, of the
family `payload::Measurable`, that tells only the source's end (`AtEnd`)
and exact remaining length (`ExactLen`), in the source's own length type
and with its `RemainderError`; asking consumes no bytes. The access reads
nothing, so a wrapper is not a source. Ask a wrapper its length through
`remaining_len`, even when the source is in memory. Choose an explicit
wrapper to encode a bare source using the capabilities of the source and
sink.

```compile_fail,E0277
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_codec::prelude::*;
use nitori_io::{Read, Write};

#[call(sync)]
async fn write_bare_source<F: Read<Metadata = ()>, G: Write<()>>(
    source: &mut impl ReceiverAccess<Family = F>,
    sink: &mut impl ReceiverAccess<Family = G>,
) {
    let _ = sink.encode(source).await;
}
```

```rust
#![feature(impl_trait_in_assoc_type)]
use core::num::NonZeroUsize;
use nitori_call::{ReceiverAccess, call};
use nitori_codec::{payload::Chunks, prelude::*};
use nitori_io::{ReadChunk, Write, adapters::ReadLimit};

#[call(sync)]
async fn write_bounded<F, G>(
    source: &mut impl ReceiverAccess<Family = F>,
    output: &mut impl ReceiverAccess<Family = G>,
) -> u64
where
    F: ReadChunk<Metadata = (), Error = !>,
    G: Write<(), Report = (), Error = !>,
{
    output.encode(Chunks {
        source: ReadLimit::new(source, 7u8),
        chunk_maximum: NonZeroUsize::new(4).unwrap(),
    }).await.unwrap().count
}

let mut source = &b"payload and more"[..];
let mut output = Vec::new();
let count = (&mut source, &mut output).sync_write_bounded_unpin();
assert_eq!((count, &output[..]), (7, &b"payload"[..]));
assert_eq!(source, b" and more");
```
