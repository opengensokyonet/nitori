# driver-wake-loom

Explores how the calls of `nitori_driver` wake it, with
[loom](https://github.com/tokio-rs/loom): calls are woken on other threads
while the driver is polled, each time with another outer waker or with the
same one.

The package compiles `crates/nitori_driver/src/driver/wake.rs` itself, with
loom's atomics in place of those of `core`. The `AtomicWaker` it uses comes
from `futures-core`, which has no loom support, so `src/atomic_waker.rs` is a
copy of it over loom's atomics and cell. A poll here does what
`Core::poll_round` begins with: it puts its outer waker in place, then takes
the marks. Handling the calls is not part of the models.

Loom treats `SeqCst` accesses as `AcqRel`, so the models do not rely on a
single order of all accesses.

This package has its own Cargo workspace and dependency graph.

## Running

Run from this directory. Rustup selects the toolchain of the repository root.

```sh
cargo test --release
```

## What the models check

Once the threads are done and the task that polled last has been polled for as
long as it was woken, the driver has seen every wake, with what the waking
thread wrote before it:

- of two calls of one node, and of two nodes, woken on two threads during a
  poll with another outer waker;
- of a call woken twice while the driver is polled with two more outer wakers;
- of the same with one outer waker for every poll.
