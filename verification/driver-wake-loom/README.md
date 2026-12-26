# driver-wake-loom

This package uses [loom](https://github.com/tokio-rs/loom) to explore how
calls wake `nitori_driver` and how the driver completes their `Settle` waits.
It compiles `driver/wake.rs` and `call/host.rs` from `crates/nitori_driver/src`
with loom's atomics in place of those of `core`. The driver uses
`AtomicWaker` from `futures-core`, which has no loom support.
`src/atomic_waker.rs` models its registration, take and wake operations
with loom's atomics and cell.

Loom treats `SeqCst` accesses as `AcqRel`, so the models do not rely on a
single order of all accesses.

This package has its own Cargo workspace and dependency graph.

## Running

Run from this directory. Rustup selects the toolchain of the repository root.

```sh
cargo test --release
```

## What the models check

### Calls waking the driver

Each poll registers the outer waker and takes the marks, as at the start
of `Core::poll_round`. Once the waking threads have finished and the last
task has polled for as long as it was woken, the driver must have seen
every wake and what the waking thread wrote before it.

- Two threads wake two calls of one node during a poll with a new outer waker.
- Two threads wake calls of separate nodes during such a poll.
- A call wakes twice while the driver polls with two more outer wakers.
- A call wakes twice while every poll uses the same outer waker.

### The driver completing a loan

The driver finishes the loan while another thread polls or drops a
`Settle`. A poll that returns ready must see the request handler's write.
A pending poll must leave its branch woken. The slot must release the
branch waker in either case.

- A wait moves to another thread before its first poll, with either the
  inline slot or a separate slot.
- A wait polled directly with the call's waker moves to a branch.
- A branch polls again with a different waker. A pending poll must get a
  wake through the new waker.
- A wait is dropped while the driver finishes its loan and claims a slot
  for the next loan. The new wait must complete with its own wake and priority.

A separate test makes the clone callback panic during registration.
The affected wait wakes itself on pending polls. The next wait of the same
call registers a branch that wakes only when its own loan ends.
