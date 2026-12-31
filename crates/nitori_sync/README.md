# nitori_sync

Small synchronization primitives for synchronous state changes and async
waiters. The crate uses `alloc` and supports `no_std` with
`default-features = false`. The default `std` feature adds mutex support
and panic isolation on unwinding runtimes.

## Choosing state access

Use `MutState` for an operation that has a mutable handle. `Exclusive<T>`
stores the state inline with the layout of `T`. Use `SharedState` for
serialized access through a shared reference. Neither trait requires
`Clone`. Import `MutState` for `with_mut` and `SharedState` for `with`.

```rust
use nitori_sync::{Exclusive, MutState, RefCellSynchronization, SharedState, Synchronization};

fn increment(state: &mut impl MutState<State = u32>) {
    state.with_mut(|n| *n += 1);
}

let mut owned = Exclusive::new(0);
increment(&mut owned);
let shared = RefCellSynchronization::share(owned.into_inner());
increment(&mut shared.clone());
assert_eq!(shared.with(|n| *n), 2);
```

`&mut S` and `Box<S>` forward mutable access. `&S`, `Rc<S>` and `Arc<S>`
need shared access even for `with_mut`. All five forward shared access.
`RefCell<T>` and, with `std`, `Mutex<T>` bypass dynamic checks through
an exclusive reference. A poisoned mutex yields its inner state.

For new shared sub-states, a host chooses a `Synchronization` family.
Its `SharedState<T>` is cloneable. `RefCellSynchronization` builds
`Rc<RefCell<T>>`, and `MutexSynchronization` builds `Arc<Mutex<T>>`.

## Releasing work outside the borrow

Keep each borrow synchronous. Reentry can panic or deadlock. Clone the
task waker before entry, move obsolete wakers into `Wakes::discard` and
schedule notifications with `Wakes::wake`. A single `transact` runs
`Later` callbacks in registration order, then wakes and releases in enqueue
order after the borrow ends. Each callback is boxed. The first two waker
actions fit inline and larger batches use a reusable vector. For a known
broadcast size, create `Wakes::with_capacity` before borrowing the queue.

With `std`, `unwinding::catch` catches an operation panic inside the borrow
so it can resume outside the lock. `Steps` and `WakeBatch` isolate each
action, finish the batch and resume the first panic. A panic already
unwinding takes precedence. Without `std` panics propagate directly.
Operations must maintain their own invariants on panic.

For nested borrows, create a `HeldWakes` token outside the outermost borrow
and pass its destination explicitly to inner operations.

```rust
use core::cell::RefCell;
use nitori_sync::{SharedState, WaitQueue, wakes::HeldWakes};

let inner = RefCell::new(WaitQueue::new());
let outer = RefCell::new(());
let mut held = HeldWakes::new();
outer.with(|_| inner.with(|queue| queue.wake_all(held.wakes())));
held.release();
```

## Waiting and writing

`WaitQueue` selects the oldest waiter or broadcasts in FIFO order.
Use `Wait::poll_if` to check a condition and register under one borrow.
`TurnQueue` serializes messages. A cancelled writer passes its grant on
even if it never ran after selection.

```rust
use core::{future::Future, pin::pin};
use nitori_sync::{SharedState, Turn, TurnQueue};

struct Writer {
    turns: TurnQueue,
}

async fn send<S: SharedState<State = Writer>>(state: &S, write: impl Future<Output = ()>) {
    let mut turn = pin!(Turn::new(state, |s| &mut s.turns));
    if let Some(grant) = turn.as_mut().acquire().await {
        write.await;
        grant.finish();
    }
}
```

Queue heads are movable. Nodes live inside pinned operations, with no
queue allocation. Enqueue and head selection take constant time. To
defend against a projection returning another queue, cancellation and
refresh can scan the list. Keep the same logical queue reachable through
the projection and drop operations outside the state borrow. If a node
cannot detach during destruction the process aborts to prevent dangling
links. Call `close` with an outer wake destination to wake sleepers before
teardown. Dropping the queue alone detaches nodes silently and leaves
their wakers for the owning operations to release.

## Counting ownership

Keep a `holder::Sole<T>` token private to a newly issued handle. It starts
inline and cannot be cloned. `IntoShared<LocalShare>` creates an
`RcCounted<T>`. `SendShare` and `SyncShare` use `ArcCounted<T>` for
thread-safe metadata. `SatisfiesShare<R>` enforces the corresponding
`Clone`, `Clone + Send` or `Clone + Send + Sync` bound. The synchronization
family suggests a requirement through `DefaultShare`.

```rust
use nitori_sync::{Holder, IntoShared, IsExclusive, LocalShare, holder::Sole};

let owner = IntoShared::<LocalShare>::into_shared(Sole::new(7));
let copy = owner.clone();
assert!(!owner.is_exclusive());
assert!(!copy.let_go());
assert!(owner.is_exclusive());
assert_eq!(owner.into_last(), Some(7));
```

Use `Holder::let_go` or `Holder::into_last` for every release so exactly
one caller observes the last one. `IsExclusive` counts independent holders
in this family. An adapter must also preserve the exclusivity of any
underlying capability. Check again when taking ownership.
