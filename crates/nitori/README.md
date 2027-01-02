# nitori

Nitori is a `#![no_std]` suite of foundational Rust networking and systems
libraries built around two core ideas: **poll-scoped resource borrowing**
(`nitori_call` / `nitori_io`) and **compile-time-checked connection state
drivers** (`nitori_driver`), alongside byte buffers, codecs, TLV envelopes,
cryptography, and runtime adapters. Version `0.1.0-alpha.3` is experimental;
APIs may change between alpha releases. Use nightly Rust (tested with
`nightly-2027-01-02`).

The facade enables `std` by default. This forwards standard library support
to selected crates without enabling any modules or dependencies on its own.
For `no_std` targets, set `default-features = false` and select the modules
you need. This example selects three modules with standard library support.

```toml
[dependencies]
nitori = { version = "0.1.0-alpha.3", features = ["buffer", "io", "codec"] }
```

## Core architecture

### Borrowing and ownership model (`nitori_call` + `nitori_io`)

An ordinary Rust `Future` only receives a `Context` on `poll`, so it must hold
what it operates on—or an `Arc<Mutex<T>>` / `RefCell` handle to it—from
construction until completion. When a shared buffer or connection is accessed
concurrently, leaf futures face a trade-off: hold a lock across `.await`
(blocking other tasks or risking deadlocks) or acquire and release the lock on
every leaf operation even when data is already ready.

`nitori_call` separates an operation's state machine from resource ownership:

- **Poll-scoped loans**: an operation written with `#[call]` stores only its
  own local state, never the resource. On each poll, the caller lends a
  short-lived view (`ReceiverView<'view>` / `ViewLoan`) valid only for that
  poll. When the poll ends—at `Pending`, `yield`, `CallPoll::NeedsView`, or an
  explicit release point `io.release_view().await` (`CallPoll::Releasable`)—the
  borrow ends and the resource returns to its owner.
- **One operation across three execution models**: the exact same `#[call]`
  operation runs unchanged on:
  - **In-memory receivers** (`&[u8]`, `Vec<u8>`, `BytesMut`): lend a view on
    every poll, asynchronously or synchronously via `sync_*_unpin`.
  - **Locks** (`&std::sync::Mutex<T>`, `&tokio::sync::Mutex<T>`,
    `&futures::lock::Mutex<T>` via `Drive` / `drive_composed`): lock once on
    the first access of a poll, share that guard across all ready steps in the
    poll, and unlock before waiting or at a release point.
  - **Single-owner drivers** (`LentCall` + `LentAccess`): one owner holds all
    connection state and lends views to one call at a time with zero runtime
    borrow checks; `.await` and `yield` are the exact points where other work
    can run.
- **Compile-time safety boundaries**: Rust's borrow checker and trait bounds
  statically reject views escaping a poll or visit closure, concurrent mutable
  borrows of projected adapter state, and missing capability bounds. Because a
  `Call` stores no resource, it stays `Send` (with `std`) even when the
  underlying resource is `!Send`. See the boundary test suite in
  `examples/data-frame-codec/tests/ui/` in the repository.

Operations look like ordinary `async fn`s and can `yield` zero-copy chunks
directly to the caller. Because `#[call]` expands to `::nitori_call` paths,
depend on `nitori_call` and `nitori_io` directly when defining operations (from
`examples/data-frame-codec/src/current_codec.rs`; see also
`crates/nitori_call/README.md` and
`crates/nitori_call/examples/call_composition.rs`):

```rust,ignore
#![feature(impl_trait_in_assoc_type, yield_expr)]
use core::{num::NonZeroUsize, ops::ControlFlow, pin::pin};
use nitori_call::{ReceiverAccess, call};
use nitori_io::prelude::*;

#[call]
pub async fn read_varint<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Result<u64, ReadVarintError<F::Error>> {
    let [first] = io.read_array::<1>().await.context(FirstByteSnafu)?.value;
    let value = u64::from(first & 0x3f);
    Ok(match first >> 6 {
        0 => value,
        1 => extend(value, &io.read_array::<1>().await.context(RemainingBytesSnafu)?.value),
        2 => extend(value, &io.read_array::<3>().await.context(RemainingBytesSnafu)?.value),
        _ => extend(value, &io.read_array::<7>().await.context(RemainingBytesSnafu)?.value),
    })
}

#[call(sync, yields = F::Chunk)]
pub async fn read_data_frame<F: ReadChunk<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    chunk_size: NonZeroUsize,
) -> Result<usize, CodecError<F::Error>> {
    let frame_type = io.read_varint().await.context(FrameTypeSnafu)?;
    if let Some(actual) = NonDataFrameType::new(frame_type) {
        return WrongTypeSnafu { actual }.fail();
    }
    let length = usize::try_from(io.read_varint().await.context(FrameLengthSnafu)?)
        .context(LengthTooLargeSnafu)?;
    let mut chunks = pin!(io.read_chunks_exact(length, chunk_size));
    loop {
        match chunks.as_mut().step().await {
            ControlFlow::Continue(chunk) => yield chunk.chunk,
            ControlFlow::Break(result) => break result.context(PayloadSnafu)?,
        }
    }
    Ok(length)
}
```

### Composable connection driver (`nitori_driver`)

Built directly on `nitori_call`'s `LentCall`, `nitori_driver` owns the entire
state of a protocol connection—such as streams, timers, flow control, and
independent async loops—and drives its calls and components by priority without
`RefCell` or protocol coupling:

- **Typed node tree (`NodeKind`, `KeyAddress`)**: the connection is declared as
  a tree of node kinds with keyed (`SlotVec<Key, Kind>`) and optional
  (`AtMostOne<Kind>`) children. Addresses (`KeyAddress<Root, Kind>`) follow
  from node kinds alone, independent of which parts attach state to them.
- **Minimal declared borrows (`Needs`, `#[export_needs]`, `ViewField`)**: every
  component (`Build`, `Component`), `CallKind`, `HandleRequest`, and `Reaction`
  declares the exact borrows it needs (`Ref<T>`, `Mut<T>`, `FromPart<P, N>`,
  `OwnKey<K>`, `Under<A, T>`, `At<B, T>`, `SequentialNeeds`, `Clock<C>`,
  `Requests<R>`, `Wakes<Pr>`, `Defer<P>`). `composition!` resolves and
  borrow-checks every loan at compile time. External callers borrow a node's
  view via `Driver::operate` (using `ViewField<T>`), `Driver::operate_named`,
  or `Driver::lend`.
- **Cross-crate static assembly (`part!`, `composition!`)**: independent
  protocol features—even from separate crates like
  `nitori_driver_timer::Part<Q>`—declare their components, calls, and reactions
  with `part!` (and `#[reexport_declarations]`) and compose statically into one
  `Driver<Q>`.
- **Structural requests and reactions (`NodeRequest`, `HandleRequest`, `Edit`,
  `Reaction`)**: calls and components never mutate tree topology while
  borrowing it. Instead, they enqueue typed `NodeRequest<Root, Kind>` values,
  component `Wakes`, or deferred reaction points (`Defer`). After each loan
  ends, the driver runs deferred reactions, dispatches queued requests in
  submission order to each kind's `HandleRequest` (which edits only its own
  subtree through `Edit` and fires `NodeStarted` / `NodeEnding` reactions),
  applies `Wakes`, and completes `Loan::settle` waits before polling the next
  highest-priority item.
- **Borrow-free waking and deferred drops (`OuterWake`,
  `Driver::with_deferred_wake`, `Driver::take_ended`)**: calls wake the driver
  through lock-free atomic node marks (model-checked with loom in
  `verification/driver-wake-loom`). When a `Driver` sits inside an enclosing
  lock or `RefCell`, declare an `OuterWake` **outside** the guard and enter via
  `Driver::with_deferred_wake(&mut slot)`: settle branch wakes, outer task
  `Waker::wake` calls, and replaced-waker drops are held until the borrow ends
  and `slot.notify()` runs, avoiding re-entrant deadlocks and borrow panics.
  `Driver::take_ended` similarly lets callers drop ended nodes outside the
  enclosing lock.

Depend on `nitori_driver` directly when invoking `#[derive(Numbered)]`,
`#[export_needs]`, `part!`, and `composition!` (see
`crates/nitori_driver/README.md`, `crates/nitori_driver/tests/walkthrough.rs`,
and `crates/nitori_driver_timer/src/lib.rs` in the repository for complete
runnable examples):

```rust,ignore
use core::task::{Context, Poll};
use std::cell::RefCell;
use nitori_driver::{
    composition,
    driver::{Driver, OuterWake, ViewField},
    structure::KeyAddress,
};
use nitori_driver_timer::TimerTable;

composition! {
    impl for Conn: ConnRoot, SysClock, ConnPriority;
    parts [Base, nitori_driver_timer::Part<Conn>];
    views { ConnView for ConnRoot; }
}

// Schedule a component timer through the node's borrowed view.
let mut driver = Driver::<Conn>::new(clock, (), list![(), ()], ConnPriority::Normal);
driver
    .operate(&KeyAddress::here(), |mut view| {
        let at = view.clock.checked_add(view.clock.now(), Duration::from_secs(30)).unwrap();
        let waker = ViewField::<Idle>::waker(&view);
        ViewField::<TimerTable<SysClock, ConnPriority>>::field_mut(&mut view)
            .set(at, &waker, ConnPriority::High);
    })
    .unwrap()
    .unwrap();

// Borrow-free waking when `Driver` lives inside a `RefCell` or lock:
// declare `OuterWake` outside the borrow so `Waker::wake` runs after release.
fn poll_shared(cell: &RefCell<Driver<Conn>>, cx: &Context<'_>) -> Poll<()> {
    let mut slot = OuterWake::new();
    let waker = cx.waker().clone();
    let result = cell.borrow_mut().with_deferred_wake(&mut slot).poll(waker);
    slot.notify();
    result
}
```

## Runnable examples

### Out-of-order stream reassembly and framed I/O

Reassemble out-of-order segments into contiguous bytes with `nitori::buffer`,
then decode and encode values directly over the resulting cursor with
`nitori::io` and `nitori::codec`:

```rust
# #[cfg(all(feature = "buffer", feature = "io", feature = "codec"))]
# {
use nitori::buffer::reassembly::{ReassemblyBuffer, paged::PagedReassemblyBuffer};
use nitori::codec::prelude::*;
use nitori::io::prelude::*;

// Reassemble out-of-order stream segments into contiguous bytes.
let mut reassembly = PagedReassemblyBuffer::<u64, 4096>::new();
reassembly.write(2, b"ok").unwrap();
assert!(reassembly.read_chunk(u64::MAX).is_none());
reassembly.write(0, &[0x00, 0x02]).unwrap();

let mut wire = Vec::new();
reassembly.read_into(u64::MAX, &mut wire);

// Read a 2-byte big-endian length prefix and payload from the reassembled bytes.
let mut input = wire.as_slice();
let len = input.sync_read_be_unpin::<u16>().unwrap().value as usize;
let mut payload = vec![0; len];
let mut dst = payload.as_mut_slice();
input.sync_read_exact_unpin(&mut dst, len).unwrap();
assert_eq!(payload, b"ok");

// Encode fixed-size values back through the codec host entry points.
let mut out = Vec::new();
out.sync_encode_unpin(*b"ok").unwrap();
assert_eq!(out, b"ok");
# }
```

### Zero-allocation compile-time composition (`nitori::hetero`)

`nitori::hetero` provides canonical segmented heterogeneous lists and sums
(`core`-only) used across the workspace to compose capabilities, components,
and error sums statically:

```rust
# #[cfg(feature = "hetero")]
# {
use nitori::hetero::{
    List, Sum,
    list::{Sculpt, Selection, list},
    sum::{inject, take},
};

let Selection { selected, rest }: Selection<List![char, u8], _> =
    list![1u8, true, 'x'].sculpt();
assert_eq!(selected, list!['x', 1]);
assert_eq!(rest, list![true]);

let choice: Sum![u8, bool, &str] = inject("ready");
assert_eq!(take::<&str, _, _>(choice), Some("ready"));
# }
```

## Features

Each of these features re-exports the corresponding crate under the same
module name. For example, `io` exposes `nitori_io` as `nitori::io`.

- `buffer`, `bytes`, `codec`, `io`, `tlv`
- `call`, `clock`, `driver`, `driver_timer`, `runtime`, `sync`
- `crypto`, `hetero`, `id`, `iter`

| Feature | Effect |
| --- | --- |
| `core` | Enables all 15 modules above. Disable default features for `no_std`. Some require `alloc` or 64-bit atomics. |
| `std` | Enabled by default. Forwards standard library support to selected crates. Selects no modules on its own. |
| `tokio` | Enables `std`, `clock`, `runtime`, `clock_tokio` and `runtime_tokio`. |
| `aws-lc` | Enables `std`, `crypto` and `crypto_aws_lc`. Requires a C compiler and CMake. |
| `ring` | Enables `std`, `crypto` and `crypto_ring`. |
| `full` | Enables `core`, `tokio`, `aws-lc` and `ring` together. |

The modules are re-exports. For subcrate-specific features or macros that
refer to a crate by name, add that crate directly to your dependencies.
