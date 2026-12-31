# nitori_driver

A driver for the state of one connection, or of another protocol's
connection: a tree of nodes the code that uses it declares, the calls it
runs at the nodes by priority, and what it lends them. It is experimental
and builds without the standard library, with `alloc`, when its default
`std` feature is off; it needs the nightly toolchain the repository pins.
The `std` feature enables standard library support in `nitori_call`,
`nitori_sync` and `snafu`. The driver can then be sent between threads
when its stored components, calls, requests, keys, budget, clock and part
arguments can be sent.

This crate gives the mechanism without protocol meaning; the code that
uses it declares its structure, its parts, their components and calls,
and what each kind of node can be asked.

## Ownership and execution model

- **Tree-owned state**: `Driver<Q>` owns the entire node tree and its
  components, calls, clock, and part arguments. Calls keep only their own
  async state between polls (`nitori_call::LentCall`) and never store
  references or `RefCell` handles to connection state.
- **Minimal declared borrows (`Needs`)**: every component (`Build`,
  `Component`), call (`CallKind`), request handler (`HandleRequest`), and
  reaction (`Reaction`) declares the exact borrows it touches (`Ref`,
  `Mut`, `WakerOf`, `FromPart`, `Under`, `At`, `SequentialNeeds`, `Clock`,
  `Requests`, `Wakes`, `Defer`) with `#[export_needs]`. `composition!`
  resolves paths across parts and proves borrow safety statically at
  compile time.
- **Post-loan collaboration (`NodeRequest`, `Reaction`, `Wakes`)**: calls
  and components do not edit tree topology during a loan; they push typed
  `NodeRequest` values, enqueue component `Wakes`, or record deferred
  reaction points (`Defer`). After each loan ends, the driver runs
  deferred reactions, dispatches queued requests in submission order to
  each kind's `HandleRequest` (which edits only its own subtree via `Edit`
  and triggers `NodeStarted` / `NodeEnding` reactions), applies `Wakes`,
  and completes `Loan::settle` waits before polling the next highest
  priority ready item.
- **Borrow-free waking and deferred drops**: calls wake the driver through
  lock-free atomic node marks. When a `Driver` is held inside an enclosing
  lock or `RefCell`, declare an `OuterWake` outside the borrow and enter
  through `Driver::with_deferred_wake` so settle branch wakes, outer task
  `Waker::wake` calls, and replaced-waker drops execute only after the
  enclosing borrow is released; use `Driver::take_ended` to drop ended
  nodes outside the borrow as well.

## Hosting a connection

Use [`host::DriverHost`] to keep a tree and protocol state under one borrow.
Implement [`host::DriverLifecycle`] to record the terminal outcome and close
wait or turn queues. Use `()` if no protocol summary is needed. A host takes
any `MutState` wrapper, including `Exclusive` for ownership or a reference
to a `SharedState` for shared access. Claim the polling right once.

```rust
use core::cell::RefCell;
use nitori_driver::{call::Composition, driver::Driver,
    host::{Deferred, DriverHost, DriverLifecycle, Termination}};
use nitori_sync::WaitQueue;

#[derive(Default)]
struct Connection {
    outcome: Option<Termination>,
    readers: WaitQueue,
}

impl<Q: Composition> DriverLifecycle<Q> for Connection {
    fn terminated(&mut self, reason: Termination, deferred: &mut Deferred<'_, Q>) {
        self.outcome = Some(reason);
        self.readers.close(deferred.wakes());
    }
}

fn run<Q: Composition>(tree: Driver<Q>) {
    let state = RefCell::new(DriverHost::new(tree, Connection::default()));
    if let Ok(claim) = DriverHost::claim(&state) {
        DriverHost::transact(&state, |tx| {
            tx.update(|connection, deferred| connection.readers.wake_all(deferred.wakes()));
            tx.end();
        });
        drop(claim);
        assert_eq!(DriverHost::inspect(&state, |h| h.lifecycle().outcome),
                   Some(Termination::Ended));
    }
}
```

Poll the claim as a future or use `poll_with` for a custom responder.
Root completion, explicit end, dropping a live claim and unwinding through a
live transaction each publish a single terminal outcome. A stopped host
cannot be claimed again. `operate`, `lend_public`, `lend_authorized` and
`with_named_operations` work both as host functions and in a transaction.
The named callback is one entry for ended nodes. It returns
`Result<R, OperateError>` and is skipped on a stopped driver.

The host releases [`host::Deferred`] after the borrow. Callbacks run first,
then ended nodes, detached drivers, outer notifications and waiter actions.
Use `hold_wakes` to transfer waiter actions to an enclosing `HeldWakes`.

When a lock or outer borrow protects a [`host::DriverClaim`], create the
batch and clone the task waker before taking the guard. Use
`poll_deferred` or `poll_with_deferred` for polling and
`transact_deferred` for other operations. To stop a live claim under the
guard, call `stop_deferred` before dropping it. This publishes the outcome
immediately and leaves destruction and notifications in the batch.
Release the batch after the last guard. Avoid reentry from protocol callbacks.

```rust
use core::{cell::RefCell, task::{Context, Poll}};
use nitori_driver::{call::Composition, host::{Deferred, DriverClaim, DriverHost, DriverLifecycle}};
use nitori_sync::MutState;

fn poll_nested<Q, P, S>(
    slot: &RefCell<DriverClaim<S, Q, P>>,
    cx: &mut Context<'_>,
) -> Poll<()>
where
    Q: Composition,
    P: DriverLifecycle<Q>,
    S: MutState<State = DriverHost<Q, P>>,
{
    let mut deferred = Deferred::new();
    let task = cx.waker().clone();
    let poll = slot.borrow_mut().poll_deferred(task, &mut deferred);
    deferred.release();
    poll
}
```

An unwind through a deferred transaction propagates through the guards.
With `std` and an unwinding runtime, independent cleanup steps run even
after a panic. An operation panic takes precedence over cleanup failures,
and cleanup during unwind suppresses secondary panics. Without `std` a
panic can interrupt the sequence. Destructors inside one component or
node must themselves tolerate unwinding.

## Authorizing a capability

Implement [`driver::AuthorizedCapability`] to offer a capability through
`lend_public`. Its `proof` method takes a [`driver::AuthorizeToken<Self>`](driver::AuthorizeToken)
and returns the proof for its needs. The driver supplies the token and
checks the proof internally. Callers can borrow the assembled capability
without receiving the proof for a separate `lend_authorized` call.

## Modules

- `clock` supplies the sealed [`clock::ClockSlot`]. Use `NoClock` when
  nothing requests time. It stores no instant and budgets receive `()`.
  A `MonotonicClock` provides its real instant for budgeting and lending.
  A clock need or the timer part requires such a clock.
- `structure`: node kinds declare their children with `SlotVec<Key, Kind>`
  for keyed children and `AtMostOne<Kind>` for an optional child. Each kind
  also declares what a new node starts from, why it ends, and the request it
  handles. A kind is at one place of the structure only. A `part!`
  declaration lists its construction arguments and the components, calls
  and reactions it adds at each kind. Key addresses follow from the kinds
  alone.
- `need`: a callback's needs declare the shape of its borrowed inputs.
  A callback can take a scalar, a canonical list or a named structure.
  `#[export_needs]` lets a composition match a declared component type
  along the node's chain of ancestors. Use `FromPart<P, N>` to select a
  component contributed by part `P`. Use `Under` to borrow from a subtree,
  `At` to select a lend point, and `SequentialNeeds` to borrow overlapping
  fields in separate steps. External `WakerOf<T>` copies identity without
  borrowing data, even inside `Under`. It can accompany `Mut<T>` or `Ref<T>`.
  Use [`need::NeedPos`] with an inferred index to forward one need by
  type, or [`subset_pos!`] to pack several positions in a new order.
  Missing or ambiguous types fail inference across all list segments.
  Some combinations of `Under` and `At` with each other and with
  exclusive borrows are rejected when the composition is expanded, with
  an error that names the form; the rustdoc of `Under` and `At` gives
  typical examples.
- `component`: a `Build` runs when the node is added. An ordinary
  component list builds each component in order. A share can also list
  `Constructors<List![One<A>, Group<B>]>` to run single and grouped
  builds. A group returns a list whose members enter the share as
  independent components. Each `Component` declares its `wake` and
  `end` needs. A constructor gets its part's arguments and can find
  another part's with `part_args`.
- `capability` and `react`: capabilities put together from needs, or
  contributed by the parts, each part's contribution to a family listed
  in the part or in the composition; reaction points that the other parts react
  to where an action happens. A deferred point's reactions run once at the
  end of the driver's step for each node it was recorded at (`Defer`),
  before the step's requests. The driver's `NodeStarted` and `NodeEnding`
  both collect reactions from the node's own kind and its ancestors.
  When a node ends, its reactions run, then its components end and the
  node is removed from the tree. Its components and calls are dropped
  after the entry it ended in: by the caller that takes them
  (`Driver::take_ended`), or as the next entry begins.
  `Driver::end` ends the whole tree from outside and leaves it to take;
  dropping the driver ends and drops it.
- `call`: kinds of calls (`CallKind`, written with `nitori_call`'s
  `#[call]`). A call sets the priority its standard waker wakes it at
  and uses `settle` to wait for the requests it submitted.
  A composition (`composition!`) names a root kind, the parts, a
  clock, a priority type and the views of its node kinds. The composition
  checks the loans for calls, components, constructors, handlers and
  reactions. External operations access components through `ViewField<T>`
  or take several at once with `view.into_fields::<List![A, B]>()`. Use
  `parent` to reach an ancestor's view explicitly.
- `request`: a request names its node by key address; the node's kind
  names its handler (`HandleRequest`), which gets an edit handle
  (`Edit`) that adds, ends, replaces and moves nodes in the node's own
  subtree and lends the handler's needs at the node. When the address has
  no live node, or the driver is dropped or told to end, the handler
  receives the address, request and reason through `undelivered`. New calls first run
  at the priority of the current item, or at the initial priority passed to
  `Driver::new` during an external operation. Use `add_at` or `replace_at`
  to give the new calls another priority. Addition reports an occupied
  key and replacement reports a missing child. The internal 64-bit serial
  counter checks every increment to prevent reuse.
- `driver`: `Driver::new` builds the root.
  The driver is a future that handles what was woken, the highest priority
  first, until the root ended. After each lending it handles the requests put in, in order,
  before anything else runs. A poll gives way after 128 ready items by
  default. A composition can use `budget [Type]` to decide between items
  using the next priority, the clock and the work already done.
  A composition can also declare `service [Type]` for calls that need
  a synchronous answer during a loan. `Driver::poll_with` borrows a
  responder for one poll. Ordinary polls use the composition's service.
  The call resumes in the same loan to take the answer or recover an
  unanswered input. These immediate resumptions must finish in a finite
  number of steps and together count as one scheduled item.
  `Driver::operate` borrows the selected node's view, which provides its
  components, clock, wake and request boxes, and component wakers. Use
  `parent` to reach an ancestor's view. `Driver::operate_named` gives
  access to the methods declared in `composition!`'s `scoped` block.
  Code generic over the composition can use `Driver::lend` at a key address
  with a `Lend<K, Needs>` bound for the supported need expressions.
  When a driver lives inside an enclosing lock or `RefCell`, pass an
  `OuterWake` declared outside the guard to `Driver::with_deferred_wake`
  so external `Waker::wake` notifications and replaced-waker drops run
  only after the guard is released.
  Dropping the driver ends every node, the nodes below first; after a
  panic through it, no component's operation runs again.
- `id`: the type-level numbers (`#[derive(Numbered)]`) of components,
  node kinds, parts and families of contributed capabilities, used to find shares, contributions and arguments.
  The composition checks that every part has one.

The crate re-exports `nitori_hetero` for canonical lists, sums and positions.

## Example

Declare a root node kind, a component with its exported needs, a `part!`, and
a `composition!`, then wake and drive the component through `Driver`:

```rust
#![feature(impl_trait_in_assoc_type)]
use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};

use nitori_driver::{
    clock::NoClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, ViewField},
    export_needs,
    id::Numbered,
    need::{Mut, Pos, View, WakerOf, Wakes},
    nitori_hetero::{List, list, list::List0, list_pat},
    part,
    structure::{KeyAddress, NodeKind},
};


#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Priority(u8);

#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List0;
}

#[derive(Numbered)]
struct Counter(u32);

#[export_needs]
impl<L: PartList<L>> Build<Base, L, Conn> for Counter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
        Counter(0)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Base, L, Conn> for Counter {
    type Needs = List![Mut<Self>];

    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        let list_pat![counter] = view;
        counter.0 += 1;
    }
}

#[derive(Numbered)]
struct Base;
part! {
    impl<L> Part<L> for Base {
        type Args = ();
        components [Conn: [Counter]];
    }
}

struct Q;
composition! {
    impl for Q: Conn, NoClock, Priority;
    parts [Base];
    views { ConnView for Conn; }
}

fn main() {
    let mut driver = Driver::<Q>::new(NoClock, (), list![()], Priority(0));

    // Schedule `Counter::wake` from an external operation.
    driver
        .lend::<Conn, List![WakerOf<Counter>, Wakes<Priority>], _>(
            &KeyAddress::here(),
            |list_pat![waker, wakes]| wakes.wake(&waker, Priority(1)),
        )
        .unwrap()
        .unwrap();

    // Poll the driver to run ready items by priority.
    let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop()));

    let value = driver
        .operate(&KeyAddress::here(), |view| ViewField::<Counter>::field(&view).0)
        .unwrap()
        .unwrap();
    assert_eq!(value, 1);
}
```

For a complete multi-part connection walkthrough with keyed child streams,
request handlers, lifecycle reactions, and scoped operations, see
`tests/walkthrough.rs` in this crate.
