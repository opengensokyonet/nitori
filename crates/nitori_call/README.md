# nitori_call

`nitori_call` runs operations written as ordinary async functions that ask
whoever polls them for what they work on. A request ends the poll in which it
is made, and the answer comes with the next poll: usually a view, a borrow of
the resource valid for that poll. An operation can await other operations and
ordinary futures, yield items, and return a final value. It is experimental
and requires the repository's pinned Rust nightly.

It builds without the standard library, with `alloc`. The default `std`
feature makes slots and accesses `Send`, checked against the thread polling
their call, and adds the executor of `std::sync::Mutex` and the receiver of
`std::io::Cursor`. Without it there is no thread to check against, so a slot
is not `Send`, and neither is a call whose operation keeps one across an
await.

## Requests and answers

A poll hands a future only a context with a waker, so a future holds what it
works on, or its way to reach it, from the moment it is constructed. A call
holds an operation but not what the operation works on, and each poll of the
call may lend it a view or none:

- When the operation uses the resource and a view is at hand, the access runs
  in place, within the same poll.
- Without a view, the access asks for one: the poll ends with
  `CallPoll::NeedsView`, and the caller answers by polling again with a view.
- `yield` hands out an item and ends the poll; the next poll continues after
  it.
- At a release point, `io.release_view().await`, an operation lent a
  releasable view offers it back: the poll ends with `CallPoll::Releasable`,
  and the next poll, without the view or with the same one, tells whether it
  was released.
- Waiting for anything else is an ordinary `Pending`.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{Call, CallPoll, Direct, Lend, Receiver, ReceiverAccess, call};
use nitori_io::prelude::*;
use std::{
    pin::{Pin, pin},
    task::{Context, Waker},
};

#[call]
async fn first_byte<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Option<u8> {
    let [byte] = io.read_array::<1>().await.ok()?.value;
    Some(byte)
}

fn main() {
    let mut input = b"ab".as_slice();
    let mut call = pin!(Call::<Direct<&[u8]>, _>::new(FirstByte::new()));
    let mut cx = Context::from_waker(Waker::noop());

    // Polled without a view, the operation asks for one.
    let poll = call.as_mut().poll_return_with(None, &mut cx);
    assert!(matches!(poll, CallPoll::NeedsView));

    // The next poll answers with a view of the input.
    let mut view = pin!(Pin::new(&mut input).view());
    let poll = call.as_mut().poll_return_with(Some(Lend::Fixed(view.as_mut())), &mut cx);
    assert!(matches!(poll, CallPoll::Ready(Some(b'a'))));
}
```

Code rarely polls a call by hand. An executor does it (see
[Executors](#executors)), and decides how each poll obtains its views: a
buffer in memory lends a view on every poll, a reference to a mutex locks at
the first access of a poll and unlocks when the poll ends, and a driver that
owns the state of a whole connection lends every view on every poll. The
operation is the same in each case.

### Relation to effect handlers

Readers who know algebraic effects and effect handlers, as in OCaml 5, Koka or
Effekt, can read a call as a restricted form of them built on `poll`. The
design did not start from effect handlers; the correspondence was noticed after
it was built, so the names here are its own.

| Effect handlers | `nitori_call` |
| --- | --- |
| Performing an operation | Accessing a view: in place with a view at hand, `CallPoll::NeedsView` without one |
| A handler | An executor, which decides how each poll obtains its views |
| Resuming the continuation with an answer | Polling the call again with the view |
| The continuation | The suspended call, the state machine the compiler generated for the operation |
| A generator effect | `yield` in `#[call(yields = T)]`: `poll_with` hands out each item, `poll_return_with` discards it and continues at once |
| Effect types in a signature | Capability bounds on families, such as `A: ReceiverAccess<Family = F>` with `F: Read` |
| Capabilities passed as arguments, as in Effekt | Slots and accesses passed to the operation, which their brand keeps inside the call |

The differences follow from building on futures:

- Whoever polls the call answers its requests; they are not looked up along
  the stack. Futures in between, such as `FuturesUnordered` or `join!`, pass
  them on.
- A call resumes at most once per suspension, since a future cannot be cloned.
  Dropping the call cancels its operation.
- The executor supplies the resource; what a capability method does is defined
  on its family. Receivers of one family share its capabilities and differ in
  how they obtain the view.
- Suspensions and items go past the executor: `Pending` to the task's waker,
  items to the reader of the execution. Each poll still returns through the
  executor, so an acquisition lasts from the first access after a suspension
  until the poll ends: the next `Pending`, item or release point.
- A request says which receiver needs a view (`views_needed`), not what the
  operation will do with it, so an executor cannot, for example, choose a read
  lock for an operation that only reads.

## Uses of calls

### One acquisition for each poll

Calls were designed for this case.

Consider a buffer shared with the task that delivers bytes into it, such as the
receive buffer of a QUIC stream implemented in user space, and a reader of
frames made of a one-byte type, a one-byte length and the payload. An ordinary
async reader cannot keep the buffer locked while it waits for bytes, since the
delivering task needs the lock to append them. Each leaf read therefore locks,
reads what has arrived and unlocks before it waits:

```rust
# use std::io;
# use tokio::sync::Mutex;
# struct StreamBuffer;
# async fn read_array<const N: usize>(_: &Mutex<StreamBuffer>) -> io::Result<[u8; N]> {
#     Ok([0; N])
# }
# async fn read_exact(_: &Mutex<StreamBuffer>, _: &mut Vec<u8>, _: usize) -> io::Result<()> {
#     Ok(())
# }
// `read_array` and `read_exact` lock `stream`, read and unlock, and wait
// without the lock when the bytes have not arrived.
async fn read_frame(stream: &Mutex<StreamBuffer>, payload: &mut Vec<u8>) -> io::Result<u8> {
    let [kind, length] = read_array::<2>(stream).await?; // lock · read · unlock
    read_exact(stream, payload, usize::from(length)).await?; // lock · read · unlock
    Ok(kind)
}
# fn main() {}
```

When several frames have already arrived, one poll of the task runs through all
of them, and every leaf locks again. A leaf future can only choose between
holding the resource across waits and acquiring it on every poll, because only
the code that polls the composed operation knows where a poll begins and ends.
A call therefore receives the resource from its caller on each poll, and the
caller decides how long it stays acquired:

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    calls::{ReadArrayError, ReadExactError},
    prelude::*,
};
use snafu::{ResultExt, Snafu};
use std::sync::Mutex;

#[derive(Debug, Snafu)]
enum ReadFrameError<E> {
    Header { source: ReadArrayError<E> },
    Payload { source: ReadExactError<E> },
}

#[call(sync)]
async fn read_frame<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    payload: &mut Vec<u8>,
) -> Result<u8, ReadFrameError<F::Error>> {
    let [kind, length] = io.read_array::<2>().await.context(HeaderSnafu)?.value;
    io.read_exact(payload, usize::from(length))
        .await
        .context(PayloadSnafu)?;
    Ok(kind)
}

fn main() {
    let stream = Mutex::new(b"\x00\x03cat\x01\x00".as_slice());
    let mut payload = Vec::new();
    assert_eq!((&stream).sync_read_frame_unpin(&mut payload).unwrap(), 0);
    assert_eq!(payload, b"cat");
    assert_eq!(*stream.lock().unwrap(), b"\x01\x00"); // The next frame has not been read.
}
```

A reference to a mutex is an executor (see [Executors](#executors)): it locks
at the first read of a poll, and the reads of every frame ready in that poll
share the guard. When the bytes have not arrived, the poll ends and the lock is
released, so the delivering task can append them. Ordinary async remains
simpler when the operation owns its resource for its whole duration.

### Many operations borrowing one state

Consider a QUIC connection implemented in user space. Sending on each path,
receiving, and each timer run as loops of their own, each waiting for its own
events, and each of them reads or updates the connection's state. Futures that
each hold a mutable borrow of that state from construction cannot coexist. The
alternatives are to share the state with run-time borrow checks, as with
`RefCell`, or to take the waits out of the loops and write a state machine, or
one loop that selects over every event.

Since a call does not store what it works on, the state can stay with one
owner, which this README calls a driver. The driver keeps the calls next to
the state and lends each call it polls a view of the state. It polls one call
at a time, so each loan is exclusive and needs no run-time check. Operations
that take a `LentAccess` run in a `LentCall`, which is lent every view on every
poll (see [Synchronous access](#synchronous-access)), so their `.await`s wait
only for events and the code between two of them runs with no other call in
between. Here two calls of one operation stand in for the different loops:
each waits on an inbox of its own and adds to one total.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{
    Direct, DirectView, LentAccess, LentCall, Receiver, ReceiverFamily, call, capability,
};
use std::{
    collections::VecDeque,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};

#[capability]
pub trait Inbox: ReceiverFamily {
    fn poll_take<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>) -> Poll<u32>
    where
        Self: 'v;
}
#[capability]
pub trait Tally: ReceiverFamily {
    fn add<'v>(view: Pin<&mut Self::ReceiverView<'v>>, by: u32)
    where
        Self: 'v;
}

/// Adds each value that arrives in `inbox`, times `weight`, to `tally`.
#[call]
async fn accumulate<I: Inbox, T: Tally>(
    inbox: &mut impl LentAccess<Family = I>,
    tally: &mut impl LentAccess<Family = T>,
    weight: u32,
) {
    loop {
        let value = inbox.take().await; // Waits for this inbox only.
        tally.add(value * weight);
    }
}

// `Direct<T>` is the family whose view borrows a `T`. These inboxes are kept
// short: they register no waker.
impl Inbox for Direct<VecDeque<u32>> {
    fn poll_take<'v>(view: Pin<&mut DirectView<'v, VecDeque<u32>>>, _: &mut Context<'_>) -> Poll<u32>
    where
        Self: 'v,
    {
        let inbox = view.get_pin_mut().get_mut();
        inbox.pop_front().map_or(Poll::Pending, Poll::Ready)
    }
}
impl Tally for Direct<u32> {
    fn add<'v>(view: Pin<&mut DirectView<'v, u32>>, by: u32)
    where
        Self: 'v,
    {
        *view.get_pin_mut().get_mut() += by;
    }
}

type Accumulating = LentCall<(Direct<VecDeque<u32>>, Direct<u32>), Accumulate>;

fn main() {
    // The state, owned by the driver, and the calls next to it.
    let mut inboxes = [VecDeque::from([2]), VecDeque::from([3])];
    let mut total = 0_u32;
    let mut calls = [
        pin!(Accumulating::new(Accumulate::new(1))),
        pin!(Accumulating::new(Accumulate::new(10))),
    ];
    // One pass of the driver lends the total to each call in turn.
    let mut cx = Context::from_waker(Waker::noop());
    for (call, queue) in calls.iter_mut().zip(&mut inboxes) {
        let mut inbox = pin!(Pin::new(queue).view());
        let mut tally = pin!(Pin::new(&mut total).view());
        let poll = call.as_mut().poll_with_views((inbox.as_mut(), tally.as_mut()), &mut cx);
        assert!(poll.is_pending()); // Both wait for their inboxes again.
    }
    assert_eq!(total, 32); // 2 × 1 + 3 × 10
}
```

A `LentCall` never waits for a view, so its operation sees the waker the call
is polled with. A driver can therefore give each call a waker of its own and
poll only the calls whose events woke them.

This use was found after the design: a QUIC connection, whose sending,
receiving and timers all borrow the connection state, turned out to fit it.
[`nitori_driver`](../nitori_driver/README.md) builds a driver for the state of
one connection on it.

### One operation on different resources

The following operation reads a one-byte length and appends exactly that
payload. It uses the `nitori_io` capabilities, so the same code works with a
memory slice or an asynchronous IO bridge.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    calls::{ReadArrayError, ReadExactError},
    prelude::*,
};
use snafu::{ResultExt, Snafu};

#[derive(Debug, Snafu)]
enum ReadRecordError<E> {
    Length { source: ReadArrayError<E> },
    Payload { source: ReadExactError<E> },
}

#[call(sync)]
async fn read_record<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    output: &mut Vec<u8>,
) -> Result<usize, ReadRecordError<F::Error>> {
    let [length] = io.read_array::<1>().await.context(LengthSnafu)?.value;
    io.read_exact(output, usize::from(length))
        .await
        .context(PayloadSnafu)?;
    Ok(usize::from(length))
}

fn main() {
    let mut input = b"\x03cat\x03dog".as_slice();
    let mut output = Vec::new();
    assert_eq!(input.sync_read_record_unpin(&mut output).unwrap(), 3);
    assert_eq!(output, b"cat");
    assert_eq!(input, b"\x03dog"); // The next record has not been read.
}
```

## Operations

An operation is an async function with `#[call]`, as `read_record` above. Its
first parameter is the access, `&mut A` with `A: ReceiverAccess<Family = F>`
or `&mut impl ReceiverAccess<Family = F>`, where the type parameter `F` is
bounded by the capabilities the operation needs; the operation is defined for
every family with those bounds. The output and the items can then write an
associated type of a capability as `F::Error`; arguments and where clauses
name it with its trait, as `<F as Write<()>>::Error`. The access can also
bound its family directly, as `ReceiverAccess<Family: Write<()>>`, and
write `<A::Family as Write<()>>::Error`. Arguments, outputs and items may mention the
access only through its family. Crates that define operations enable
`impl_trait_in_assoc_type`.

The access may have other trait bounds besides its family's, as in
`A: ReceiverAccess<Family = F> + Labelled` or
`&mut (impl ReceiverAccess<Family = F> + Labelled)`, for a trait `Labelled`
that a crate built on accesses gives some of them. The methods on accesses
run the operation on `&mut Self`, so such a trait is implemented for `&mut A`
whenever it is for `A`. Such a trait is not a subtrait of `ReceiverAccess`:
the compiler would prefer the bound it implies over the framework's
implementation for a call's slot, and lose the slot's family. These bounds
mention neither the access nor the family. The operation then runs on the accesses and the executors
whose slots satisfy them. An operation on several accesses bounds each only
by its family.

`#[call]` keeps the function and generates:

- the operation struct `ReadRecord`, named after the function, with the other
  arguments as public fields and a `new` constructor; an argument written as a
  pattern, such as `(start, end): (u8, u8)`, is destructured by the function
  and its field is named `argument_N` after its position, counting the access
  as 0. When an argument's type mentions the family, the struct takes the
  family as a last type parameter, named `F` as in the function, or `Family`
  when the access bounds its family directly, and is an operation of that
  family only. Built directly rather than through the generated methods, it needs
  the family named, as in `Call::<F, _>::new(..)`;
- `ReadRecordExt`, with the method `io.read_record(..)` on receiver accesses
  inside other operations;
- `ReadRecordHostExt`, with `read_record` on a pinned executor and
  `read_record_unpin` on `&mut` to one that is `Unpin`. With `sync`, also
  `sync_read_record` and `sync_read_record_unpin`, which return the final value
  and panic if the operation waits.

Import the generated traits like other extension traits. `module = name` puts
the struct in a new module `name`. The function can also be called directly,
as `read_record(io, output)`, from another operation.

Bodies are ordinary async Rust: awaits, `join!`, `select!` and other macros
work as usual. An operation that needs a value from its caller once takes it as
an argument; a one-off root operation is an async function with `#[call]`
declared inside a block, whose generated items stay in that block.

## Receivers and families

A `ReceiverFamily` names the type of view lent for one poll,
`ReceiverView<'view>`. Views may own guards, be invariant or `!Unpin`; neither
views nor resources need `Send` or `Sync`. Capability traits, such as
`nitori_io::Read`, are implemented on families and take a pinned view.

A `Receiver` is a resource that constructs its view synchronously. `Direct<T>`
is the family whose view, `DirectView<'view, T>`, holds `Pin<&'view mut T>`;
standard containers implement `Receiver` with it, and the `bytes` feature adds
`Bytes` and `BytesMut`. `direct_receiver!(impl [generics] for Local)` associates
a local type with `Direct<Local>`; `family_receiver!(impl [generics] for Local)`
makes the local type its own family, with `BorrowedReceiver<'view, Local>` as
its view, so a downstream crate can implement a capability on it.

## Capabilities

`#[capability]` on a capability trait turns each `poll_name` method into a
primitive operation `Name`, which is also its future, and generates `{Trait}Ext`
and `{Trait}HostExt` the same way `#[call]` does. The structs go into a module
named after the trait in snake case, `module = name` or `module = self` choose
another. Type and const parameters of the trait become parameters of the
structs and of the traits; lifetime parameters are not supported. A poll method
whose arguments mention `Self`, such as `item: &Self::Item`, gives its struct a
`Family` parameter, as with `#[call]`. Every by-value parameter of a `poll_`
method (any parameter other than a top-level `&T` or `&mut T`) must implement
`Clone` and is cloned once on each poll; pass non-`Clone` or expensive-to-clone
values by `&T` or `&mut T` (or `&mut Option<T>` to transfer ownership).

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverFamily, capability};
use std::{pin::Pin, task::{Context, Poll}};

#[capability(sync)]
pub trait Fill: ReceiverFamily {
    fn poll_fill<'view>(
        view: Pin<&mut Self::ReceiverView<'view>>,
        cx: &mut Context<'_>,
        value: u8,
    ) -> Poll<usize>
    where
        Self: 'view;
}
# fn main() {}
```

Associated types of a supertrait are written `<Self as Supertrait>::Name` in
the poll methods.

## Items and the final value

`#[call(yields = Item)]` makes each `yield value` written directly in the body
emit an item; the return value is the final value. `yield` inside closures
(including coroutines), async blocks, nested items and macro arguments keeps its
own meaning. The defining crate also enables `yield_expr`.

Every execution is both a `Future` of the final value and a `Stream` of
`ControlFlow` events: `Continue(item)` for each item, then `Break(final)`,
then the end. Awaiting it drops each item where it is emitted, without waiting
or waking. An execution may switch between the two between polls.

Inside an operation, the method of an emitting operation returns a `Child`,
which is the same pair of future and stream on the parent's access; await it to
keep only the final value, or pin it and call `step` to handle the
items. `step` gives each item, then the final value; as a `Stream`,
through `next`, the child also ends with `None` afterwards:

```rust
#![feature(impl_trait_in_assoc_type, yield_expr)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{calls::ReadChunksError, prelude::*};
use std::{num::NonZeroUsize, ops::ControlFlow, pin::pin};

#[call(yields = usize)]
async fn count_chunks<F: ReadChunk, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    length: usize,
) -> Result<usize, ReadChunksError<F::Error>> {
    let mut chunks = pin!(io.read_chunks(length, NonZeroUsize::new(4).unwrap()));
    let mut count = 0;
    loop {
        match chunks.as_mut().step().await {
            ControlFlow::Continue(segment) => {
                count += 1;
                yield bytes::Buf::remaining(&segment.chunk);
            }
            ControlFlow::Break(result) => return result.map(|_| count),
        }
    }
}
# fn main() {}
```

The [DATA parser](../../examples/data-frame-codec/src/current_codec.rs) yields
bounded payload chunks this way, and the
[write example](examples/call_composition.rs) reports progress before its final
byte count:

```sh
cargo run --locked -p nitori_call --example call_composition
cargo run --locked --example macro_demo
cargo run --locked -p nitori_io --example limited_read
```

Crates that only store, await or stream executions need no features.

## Composition: keep a child parser inside its record

Suppose a record contains a one-byte length followed by a two-byte word. If a
malformed record declares only one payload byte, an unrestricted word parser
would consume the next record's length as its second byte.
`nitori_io::adapters::ReadLimit` wraps the access with a byte quota and returns
EOF at the record boundary. The [complete example](../nitori_io/examples/limited_read/main.rs)
also tests the boundary across Pending and cancellation.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{adapters::ReadLimit, calls::ReadArrayError, prelude::*};
use snafu::{ResultExt, Snafu};

#[call(sync)]
async fn read_word<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Result<[u8; 2], ReadArrayError<F::Error>> {
    Ok(io.read_array::<2>().await?.value)
}

#[derive(Debug, Snafu)]
enum ReadRecordError<E> {
    #[snafu(display("could not read the record length"))]
    Length { source: ReadArrayError<E> },
    #[snafu(display("could not read the record word"))]
    Word { source: ReadArrayError<E> },
}

#[call(sync)]
async fn read_record<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Result<[u8; 2], ReadRecordError<F::Error>> {
    let [length] = io.read_array::<1>().await.context(LengthSnafu)?.value;
    ReadLimit::new(io, usize::from(length))
        .read_word()
        .await
        .context(WordSnafu)
}

fn main() {
    // Without the boundary, a two-byte parser consumes the next record's length.
    let mut payload = b"A\x02BC".as_slice();
    assert_eq!(payload.sync_read_word_unpin().unwrap(), *b"A\x02");

    // The malformed first record has only one byte; the next record stays readable.
    let mut input = b"\x01A\x02BC".as_slice();
    let Err(ReadRecordError::Word { source }) = input.sync_read_record_unpin() else {
        panic!("expected the word to be cut short");
    };
    assert_eq!(source.completed(), 1);
    assert_eq!(input, b"\x02BC");
    assert_eq!(input.sync_read_record_unpin().unwrap(), *b"BC");
}
```

A wrapper can hold a receiver, an access, or a view. A wrapper around a
receiver lends a child view made from the inner view and its own state. The
state stays with the wrapper across calls, including cancellation.

For a wrapper around an access, implement `ProvideAccess` and return the plan
from `project_access`. A `ViewProjection<Lent<F>>` builds the child view from a
`ViewLoan<'view, F>` and a mutable borrow of the wrapper's state. The plan
borrows the parent access and the state for its lifetime and inherits the
parent's lentness. Use `loan.with(|access| ..)` to use the parent view for one
capability call or `loan.project(|access| ..)` to obtain a pinned borrow from
it. The [read limit implementation](../nitori_io/src/adapters/read_limit.rs)
uses the same wrapper for the child view and for the outer access or receiver.

## Receiver access

`ReceiverAccess` is implemented by the framework for every `ProvideAccess`,
including call slots, wrappers, and mutable borrows of accesses.
Each use borrows the access mutably, so two operations cannot use it at the
same time. A slot and every access derived from it stay within the
operation. With the `std` feature, a slot is `Send` and only the thread
polling the call may use its view. Without `std` a slot is neither
`Send` nor `Sync`.

A type that holds an access can implement `ProvideAccess` by forwarding its
stored access's `access_plan` or by calling `project_access` with a
`ViewProjection`. The framework-issued plan carries the family and whether
the view is at hand (`AtHand`) or lent on demand (`OnPoll`). The framework
gives `LentAccess` to types that provide `AtHand` plans. A wrapper can
expose its adapted access while keeping its parent and state private.

An entry that consumes its input can take `P: IntoReceiverAccess` and
require the capabilities it uses on the family of `P::Access`. Calling
`into_receiver_access()` returns an existing access unchanged. For a byte
slice, it returns a `DirectAccess` that borrows the slice in place on
each visit. The slice itself remains a receiver.

Hand-written leaf operations call `poll_access`, which lends the current view
to a callback:

```rust
use nitori_call::{Direct, ReceiverAccess};
use std::{future::poll_fn, task::Poll};

async fn increment(io: &mut impl ReceiverAccess<Family = Direct<usize>>) -> usize {
    poll_fn(|cx| {
        io.poll_access(cx, |access, _| {
            let mut value = access.into_pin().get_pin_mut();
            *value += 1;
            Poll::Ready(*value)
        })
    })
    .await
}
# fn main() {}
```

When the call is polled without a view, the first access records a request
and the poll ends with `CallPoll::NeedsView`; polls that touch no resource need
no view.

## Operations on an access or a receiver

Use `AccessOperation<S>` for an operation written on an access that can
also run as a call on a receiver. A type such as a stream parser can hold
its IO separately from its parsing state. The operation borrows both
through the same method inside and outside a call. The compiler infers
`OnAccess` or `OnReceiver`, the two forms of `AccessMode`.

`run_on` takes the access by value and returns the future `RunningOn`,
written as `impl Future` with `impl_trait_in_assoc_type`. A caller that
keeps its access passes `&mut a`, and a call gives its slot by value, so
the operation is written for every access, `impl<A: ReceiverAccess<…>>
AccessOperation<A> for Op`. A caller bounds it `Op: AccessOperation<&'a mut
I, …>`, or `for<'x> Op: AccessOperation<&'x mut I, …>` when it borrows a
local. An operation that borrows the access again for a nested step can hit
[rust#100013](https://github.com/rust-lang/rust/issues/100013); wrap the
access it was given instead.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{AccessMode, AccessOperation, ReceiverAccess, call};
use nitori_io::prelude::*;
# use std::{future::Future, pin::pin, task::{Context, Poll, Waker}};
# fn ready<T>(future: impl Future<Output = T>) -> T {
#     match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
#         Poll::Ready(value) => value,
#         Poll::Pending => unreachable!(),
#     }
# }

struct Counting<I> {
    io: I,
    count: usize,
}

struct NextByte<'a>(&'a mut usize);

impl<A: ReceiverAccess<Family: Read<Metadata = ()>>> AccessOperation<A> for NextByte<'_> {
    type Output = Option<u8>;
    type RunningOn = impl Future<Output = Option<u8>>;

    fn run_on(self, mut io: A) -> Self::RunningOn {
        async move {
            let [byte] = io.read_array::<1>().await.ok()?.value;
            *self.0 += 1;
            Some(byte)
        }
    }
}

impl<I> Counting<I> {
    fn next_byte<'a, How: AccessMode>(&'a mut self) -> impl Future<Output = Option<u8>>
    where
        NextByte<'a>: AccessOperation<&'a mut I, How, Output = Option<u8>>,
    {
        NextByte(&mut self.count).run_on(&mut self.io)
    }
}

#[call(sync)]
async fn first_two<A: ReceiverAccess<Family: Read<Metadata = ()>>>(io: &mut A) -> [Option<u8>; 2] {
    let mut counting = Counting { io, count: 0 };
    [counting.next_byte().await, counting.next_byte().await]
}

let mut input = b"ab".as_slice();
assert_eq!(input.sync_first_two_unpin(), [Some(b'a'), Some(b'b')]);

let mut counting = Counting { io: b"xyz".as_slice(), count: 0 };
assert_eq!(ready(counting.next_byte()), Some(b'x'));
assert_eq!(ready(counting.next_byte()), Some(b'y'));
assert_eq!((counting.count, counting.io), (2, b"z".as_slice()));
```

On a receiver each operation opens one call, which lends one view for each
poll. The state remains in the parser when an operation is cancelled, so
the parser can keep track of partial progress. A receiver passed directly
must be `Unpin`; a pinned stack or box pointer also works.

## Calls

`Call<F, Op>` holds an operation and is polled with an optional view, lent as
`Lend::Fixed` or `Lend::Releasable` (see release points below): `poll_with`
delivers each event, `poll_return_with` only the final value. Its
type can be named, so a call can be a field of a connection that lends another
of its fields on each poll; successive polls may lend views of different
resources. With the `std` feature, a call is `Send` when everything its operation keeps
apart from the access is `Send`, even if the resource is not. `DynCall` is its dyn-compatible
form. `is_terminated` tells whether the call has delivered its final value.

`CallSlot<F, Op>` keeps at most one running call across polls, inline: its
holder pins it, as a field of a pinned value or with `pin!`, so it is
`!Unpin`, and it allocates nothing. `poll_with` advances the running call with
a fixed view, or, when none runs, asks a closure for an operation to start;
`|_| None` only advances a running call. Since the slot outlives each view, a
call cut short when the operation polling it is dropped continues with the
next view. A family that implements `Segmented` reads one segment at a time,
such as the payload of one frame, and names the operation that moves it into
its next segment or records that it has ended.
`Segmented::next_segment` answers from the view's state, without polling,
whether that operation is due, and `Segmented::poll_ready` runs the due ones
in a slot. `nitori_io::adapters::SegmentJoin` calls it before each read.

A call over several receivers, `Call<(F1, F2), Op>`, gives its operation a
tuple of slots, one for each family, and runs operations implementing
`Start<'s, (A1, A2)>`. `poll_with_views` takes a view for each slot, lent as a
`ViewLoan` or not at all: each slot asks for its own view and offers its own
back, `views_needed` and `views_offered` tell which, and a lent view wakes only
the branches waiting for that slot. A `Child` likewise runs over a tuple of
accesses. The tuple has 2 to 12 elements and can nest.

`#[call]` makes such an operation of a function whose leading parameters are
several accesses. Accesses can share a family parameter: two accesses written
`ReceiverAccess<Family = F>` make `Operation<(F, F)>`, two receivers of one
family. Accesses come first, and every later parameter bounded by
`ReceiverAccess` or `LentAccess` must be one of them, so an access cannot pass
as an ordinary argument. Inside another operation, call the function itself; an
executor over the receivers, such as a tuple of them, gets host methods:

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::prelude::*;
use std::pin::pin;

/// Copies up to `length` bytes, one at a time.
#[call(sync)]
async fn copy_bytes<F: Read<Metadata = ()>, G: Write<(), Report = ()>>(
    source: &mut impl ReceiverAccess<Family = F>,
    sink: &mut impl ReceiverAccess<Family = G>,
    length: usize,
) -> usize {
    let mut copied = 0;
    while copied < length {
        let Ok(read) = source.read_array::<1>().await else { break };
        let [byte] = read.value;
        if sink.write_all(&[byte][..], ()).await.is_err() {
            break;
        }
        copied += 1;
    }
    copied
}

fn main() {
    let mut hosts = pin!((b"abc".as_slice(), Vec::new()));
    assert_eq!(hosts.as_mut().sync_copy_bytes(2), 2);
    assert_eq!(hosts.1, b"ab");
}
```

With the `fn-operation` feature, which needs nightly, `fn_operation` makes an
operation of an async closure over the slots, `async |(a, b)| ..`, without
naming it. The closure accepts slots of every brand, so it can neither return
a slot nor hand one to a thread scope outside its future.

## Synchronous access

A caller that holds its resources, and lends all of them on every poll, gives
an operation more than `poll_access` promises: the view is always there. With
`ReceiverAccess`, an `.await` can mean waiting for a view as much as waiting
for an event, so the source does not show where other work can run between two
steps. `LentCall<R, Op>` states the promise in its type. It wraps a `Call`,
`poll_with_views` takes a view of every receiver, and the result is a plain
`Poll`, since no request for a view or release point can happen.

The operation takes `LentAccess`, which adds synchronous access to
`ReceiverAccess`. `.await` and `yield` are then all the points where other work
can run, and the code between them is atomic with respect to it. `io.with`
lends the view to a closure. `(&mut a, &mut b).with(|(a, b)| ..)`, with
`LentAccesses` imported, lends several views to one closure. The tuple has 2 to
12 elements, each an access or another tuple. A closure opens one level: an
inner tuple reaches it unopened, for a `with` of its own, so
`(&mut a, (&mut b, &mut c)).with(|(a, rest)| rest.with(|(b, c)| ..))` holds all
three views in the innermost closure, and nesting reaches any number of
accesses. The closure cannot wait and keeps no view.

```rust
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{
    Direct, DirectView, LentAccess, LentAccesses, LentCall, Receiver, ReceiverFamily, call,
    capability, direct_receiver,
};
use std::{
    collections::VecDeque,
    ops::ControlFlow,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};

#[capability]
pub trait Queue: ReceiverFamily {
    fn poll_pop<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>) -> Poll<u32>
    where
        Self: 'v;
    /// A method without a context is synchronous.
    fn remaining<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> u32
    where
        Self: 'v;
}
#[capability]
pub trait Counter: ReceiverFamily {
    fn add<'v>(view: Pin<&mut Self::ReceiverView<'v>>, by: u32) -> u32
    where
        Self: 'v;
}

#[call]
async fn sum<Q: Queue, C: Counter>(
    queue: &mut impl LentAccess<Family = Q>,
    counter: &mut impl LentAccess<Family = C>,
    items: usize,
) -> u32 {
    let mut total = 0;
    for _ in 0..items {
        let item = queue.pop().await; // Other work can run here.
        counter.add(item); // Nothing else runs from here to the next `.await`.
        total = (&mut *queue, &mut *counter)
            .with(|(mut queue, mut counter)| counter.add(queue.remaining()));
    }
    total
}

#[derive(Default)]
pub struct Items(VecDeque<u32>);
direct_receiver!(impl [] for Items);
impl Queue for Direct<Items> {
    fn poll_pop<'v>(view: Pin<&mut DirectView<'v, Items>>, _: &mut Context<'_>) -> Poll<u32>
    where
        Self: 'v,
    {
        let items = view.get_pin_mut().get_mut();
        items.0.pop_front().map_or(Poll::Pending, Poll::Ready)
    }
    fn remaining<'v>(view: Pin<&mut DirectView<'v, Items>>) -> u32
    where
        Self: 'v,
    {
        view.get_pin_mut().0.len() as u32
    }
}
#[derive(Default)]
pub struct Total(u32);
direct_receiver!(impl [] for Total);
impl Counter for Direct<Total> {
    fn add<'v>(view: Pin<&mut DirectView<'v, Total>>, by: u32) -> u32
    where
        Self: 'v,
    {
        let total = view.get_pin_mut().get_mut();
        total.0 += by;
        total.0
    }
}

fn main() {
    let (mut items, mut total) = (Items(VecDeque::from([1, 2])), Total::default());
    let mut call = pin!(LentCall::<(Direct<Items>, Direct<Total>), _>::new(Sum::new(2)));
    let mut queue = pin!(Pin::new(&mut items).view());
    let mut counter = pin!(Pin::new(&mut total).view());
    let poll = call.as_mut().poll_with_views(
        (queue.as_mut(), counter.as_mut()),
        &mut Context::from_waker(Waker::noop()),
    );
    assert!(matches!(poll, Poll::Ready(ControlFlow::Break(4))));
}
```

`#[capability]` treats a method that takes a view and is not a `poll_` method as
synchronous, and a trait may have only such methods. Each one becomes a method
of `{Trait}Ext` for lent accesses, `counter.add(1)`, and of `{Trait}ViewExt` for
the `Access` a closure receives, `view.add(1)`. The second works in any closure
that holds an `Access`, including `poll_access`. A method exists on the view
alone when its signature ties anything to the view's lifetimes, as one
returning a value that borrows the view does, or when it returns `impl Trait`,
which captures them: an access keeps its view inside a closure.

`#[call]` recognizes `LentAccess` as it does `ReceiverAccess`, by the last
segment of the bound's path, so a renamed import is not seen. An operation
written for a lent access runs only in a `LentCall`: it has `{Op}Ext` for lent
accesses but no `{Op}HostExt`, since no executor promises a view on every poll,
and `sync` is an error. Every other operation works on a lent access.

An operation over several accesses can mix both kinds. One `LentAccess` is
enough to confine it to a `LentCall`, which lends every receiver on every poll,
the plain ones included. An access declared `ReceiverAccess` keeps that
interface in the body: it has no `with`, its `.await`s can still wait for
events, and it cannot join a tuple `with`. The bound says what the body uses,
not how the view arrives.

A view is lent as a `Pin<&mut _>`, and the views of several receivers as a tuple
of the same shape. A `ViewLoan` can stand in for any of them.
`poll_return_with_views` delivers only the final value. A driver can lend one
pinned view to several calls in one poll, through `view.as_mut()`, and the calls
hold no resource between polls.

An operation's destructor can run outside a poll, when the call is dropped, and
there is no view then. `with` panics in that case. A destructor uses `try_with`,
which returns `None` there, on one access or on a tuple.

## Executors

`CallExecutor` decides how an operation runs on a value. Every `Receiver` is an
executor whose execution, `BoundCall`, lends a fresh view on each poll; this is
what the generated host methods use for memory buffers and bridges.

An executor that can only acquire views, such as a reader of a connection behind
`tokio::sync::Mutex`, returns `drive(acquisition, operation)`. `Drive` polls the
operation without a view and acquires one only when the operation asks for it,
through a `ViewAcquisition` such as `AcquisitionState`, which keeps a pending
acquisition across polls. The view stays acquired until the end of that poll.
Waiting for anything else holds nothing: on polls where the operation does not
ask, `Drive` only advances a pending acquisition with `advance_unrequested`,
and releases a view granted meanwhile at once. The
[driver tests](tests/driver.rs) implement such a reader, and the
[executor tests](tests/executor.rs) lend one acquired view to several calls in
one pass.

Each poll of an execution is separate, so reading one as a stream releases the
view after every item: the reader may wait for something else before it asks
for the next one. To let the items that are ready in one poll share an
acquisition, read them inside an operation, which keeps the view for its whole
poll:

```rust
#![feature(impl_trait_in_assoc_type, yield_expr)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{
    calls::{ReadArrayError, ReadExactError},
    prelude::*,
};
use snafu::{ResultExt, Snafu};
use std::{ops::ControlFlow, pin::pin};

#[derive(Debug, Snafu)]
enum ReadRecordsError<E> {
    #[snafu(display("could not read the length of record {index}"))]
    Length {
        index: usize,
        source: ReadArrayError<E>,
    },
    #[snafu(display("could not read record {index}"))]
    Record {
        index: usize,
        source: ReadExactError<E>,
    },
}

/// Length-prefixed records, until an empty one.
#[call(yields = Vec<u8>)]
async fn read_records<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
) -> Result<(), ReadRecordsError<F::Error>> {
    for index in 0usize.. {
        let [length] = io
            .read_array::<1>()
            .await
            .context(LengthSnafu { index })?
            .value;
        if length == 0 {
            break;
        }
        let mut record = Vec::new();
        io.read_exact(&mut record, usize::from(length))
            .await
            .context(RecordSnafu { index })?;
        yield record;
    }
    Ok(())
}

#[call(sync)]
async fn collect_records<F: Read<Metadata = ()>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    records: &mut Vec<Vec<u8>>,
) -> Result<(), ReadRecordsError<F::Error>> {
    let mut items = pin!(io.read_records());
    loop {
        match items.as_mut().step().await {
            ControlFlow::Continue(record) => records.push(record),
            ControlFlow::Break(result) => return result,
        }
    }
}

fn main() {
    let mut input = b"\x01a\x02bc\x00".as_slice();
    let mut records = Vec::new();
    input.sync_collect_records_unpin(&mut records).unwrap();
    assert_eq!(records, [b"a".to_vec(), b"bc".to_vec()]);
}
```

Within one poll, an operation that alternates IO with computation also holds
the view while it computes. `io.release_view().await` marks a release point:
what follows does not need the view for a while. Whether releasing pays off
depends on the resource, so both sides opt in. An acquisition that delivers
`Lend::Releasable` views, such as `AcquisitionState::releasable`, lets `Drive`
release the view there, and `ViewAcquisition::should_release` decides at each
release point, for example only while others wait for the lock. `Drive` then
continues the operation at once without the view and acquires a new one at the
next access; the task is not suspended, so others can take the resource while
the operation computes on another thread. With a fixed view, as from every
`Receiver`, or without one, a release point completes at once.

`drive_composed(acquisition, state, operation)` projects each acquired view
before lending it. Pass `Guarded` to lend the value behind a lock or
`ProjectionState::<P, _>::new(state)` to lend the view defined by a
`ViewProjection<Lent<F>>` on the acquired family `F`. A projected view
borrows its acquired view while lent and inherits its releasability.
`drive` lends the acquired views directly.

Locks are executors built this way. `Lock` describes a lock whose guard is
acquired by a future, `Locked<L>` is the family whose view is that guard, and
`LockAcquisition` locks on demand and delivers releasable guards. `Guarded`
composes a guard into the view of the value behind it, so `&Mutex<T>` runs
operations on `T`'s own family, with all of its capabilities, locking only on
polls that use `T` and releasing the lock at the end of each and at release
points:

```rust
use nitori_io::prelude::*;
use std::sync::Mutex;

fn main() {
    let output = Mutex::new(Vec::new());
    (&output).sync_write_all_unpin(&b"PING"[..], ()).unwrap();
    assert_eq!(*output.lock().unwrap(), b"PING");
}
```

With the `std` feature, `&std::sync::Mutex<T>` is an executor whenever `T` is
an `Unpin` receiver; it blocks the polling thread while another thread holds
the lock and panics when the lock is poisoned. A thread that polls a call on
such an executor must not hold the lock already: holding its own guard,
taking the same lock twice in one acquisition of `drive_composed`, or
advancing an executor on a lock inside a call that holds it deadlocks, as
locking a `std::sync::Mutex` twice on one thread does. The `tokio-sync`
feature adds
`&tokio::sync::Mutex<T>`, which needs nightly for its lock future, and the
`futures-lock` feature adds `&futures::lock::Mutex<T>`. Other lock types
implement `Lock` and use `drive_composed` in an executor of their own. A projection
can reach a part of the locked value, such as one stream of
a connection; when that part is gone, its view reports it, as in the
[lock tests](tests/locks.rs).

An operation over several receivers runs on executors over all of them, each
receiver one element of a flat tuple of 2 to 12. A tuple of receivers lends a
view of each on every poll. `drive` takes a tuple of acquisitions and acquires
each receiver only when its slot asks, on its own;
a `Constructed` receiver in the tuple lends a view on every poll instead.
`drive_composed` takes a tuple of states, one for each acquisition, so
`drive_composed((LockAcquisition::new(&a), LockAcquisition::new(&b)), (Guarded,
Guarded), operation)` runs an operation on the values behind two locks. No view
is held while the task waits: a view acquired for one slot is released at the
end of the poll even when another slot's acquisition is pending. An
acquisition that blocks, such as one of `std::sync::Mutex`, still blocks while
the poll holds the views acquired before it, so operations that lock the same
blocking locks must ask for them in the same order; asynchronous locks have no
such constraint.

An operation that needs two resources behind separate locks can also use one
family whose view holds both guards, which acquires them together in a fixed
order and lends both for the same polls, or run a nested
`drive(acquisition, operation)` for the second resource, which acquires it
only for the polls that use it; the first resource is not held while the
nested operation waits. The [driver tests](tests/driver.rs) show both, and the
[lock tests](tests/locks.rs) show operations over several receivers.

`BoundCall`, `Drive` and `Child` implement `FusedFuture` and `FusedStream`, as
`futures::select!` requires. Dropping a call cancels it without rolling back
completed IO.
