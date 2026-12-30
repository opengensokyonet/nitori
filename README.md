# nitori

Foundational Rust tools for Open Gensokyo Network, administratively supported by Starspun Works.

Source: [opengensokyonet/nitori](https://github.com/opengensokyonet/nitori).

This repository contains the experimental `nitori_call` mechanism, `nitori_io` capabilities and operations for the IO of bytes and discrete items, `nitori_codec` the encoding and decoding of values on them, `nitori_tlv` for type-length-value envelopes, `nitori_crypto` cryptographic capabilities with ring and aws-lc-rs implementations, `nitori_driver` a driver for the state of one connection and its calls, `nitori_driver_timer` its timer component, `nitori_clock` a monotonic clock, `nitori_buffer` first-in first-out queues of byte records that copy them in instead of keeping the buffers they arrived in, reassembly of data written at any offset, blocks to read into again and again with a pool, and a byte quota, and a DATA frame codec prototype. The TLS 1.3 handshake package has moved to the kasen repository as `kasen_handshake`. The current APIs are experimental and are not stable production APIs.

The [`nitori` crate](crates/nitori/README.md) re-exports selected libraries under one name. It has no default dependencies. Enable individual modules or use `core` for all 15 `no_std` modules.

## Layout

Each package documents itself in its own README or crate documentation. Dependencies are those on other packages in this repository.

### Calls

- [`crates/nitori_call`](crates/nitori_call/README.md): operations written as ordinary async functions that run on a resource their caller lends one poll at a time. `AccessOperation` runs the same operation on an existing access or in a call on a receiver. Depends on `nitori_call_macros`.
- `crates/nitori_call_macros`: the `#[call]` and `#[capability]` macros of `nitori_call` and the `MapIo` derive of `nitori_codec`.
- [`crates/nitori_driver`](crates/nitori_driver/README.md): a driver for the state of one connection: the structure of nodes, the needs lent to calls and components, capabilities, reaction points, requests and their handlers, and the driver that runs the calls by priority; depends on `nitori_call`, `nitori_clock`, `nitori_hetero` and `nitori_driver_macros`.
- [`crates/nitori_iter`](crates/nitori_iter/src/lib.rs) lets an iterator lend an item for a single step and adapts ordinary iterators. It uses only `core`.
- [`crates/nitori_hetero`](crates/nitori_hetero/src/lib.rs): canonical heterogeneous lists, sums and short indices, and transparent errors for sums, using only `core`.
- [`crates/nitori_driver_timer`](crates/nitori_driver_timer/README.md): the timer component of `nitori_driver`, which wakes components at the instants they set, and the part that keeps it at the root; depends on `nitori_driver`, `nitori_call` and `nitori_clock`.
- [`verification/driver-wake-loom`](verification/driver-wake-loom/README.md) uses loom to check how calls wake `nitori_driver` and how it completes their `Settle` waits. It is a workspace of its own, which `scripts/check.sh` does not run.

### IO

- [`crates/nitori_io`](crates/nitori_io/README.md): capabilities for the IO of bytes and discrete items, their operations and conversion helpers; depends on `nitori_call`.
- [`crates/nitori_codec`](crates/nitori_codec/README.md): values encoded into sinks and decoded from sources of `nitori_io`. Staged values can keep their IO and use the same codec entry points on accesses and receivers. Depends on `nitori_call`, `nitori_call_macros`, and `nitori_io`.
- [`crates/nitori_tlv`](crates/nitori_tlv/src/lib.rs) reads and writes protocol-independent type-length-value envelopes. Decode a whole payload or keep a bounded source for later. Type registries can check for overlapping claims at compile time. Depends on `nitori_call`, `nitori_io`, `nitori_codec`, `nitori_hetero` and SNAFU.

### Buffers

- [`crates/nitori_bytes`](crates/nitori_bytes/README.md): independent read cursors over byte sequences, joining byte sequences, and cutting the first bytes off a buffer as a piece of their own; depends on `bytes` and `snafu` only.
- [`crates/nitori_buffer`](crates/nitori_buffer/src/lib.rs): first-in first-out storage for byte records, bounded by bytes, in blocks, in exact-size allocations or in a ring, storage that reassembles data written at any offset into pages, blocks to read into again and again that are reused once nothing cut from them is left, with a pool that hands them out, and a byte quota shared by several holders; depends on `nitori_bytes`.

### Synchronization

- [`crates/nitori_sync`](crates/nitori_sync/README.md): state shared one operation at a time, in a wrapper from a family the host chooses, and the ways a handle can be shared; no dependencies.

### Identity

- [`crates/nitori_id`](crates/nitori_id/README.md): identities unique within a process and never reused; no dependencies.

### Time

- [`crates/nitori_clock`](crates/nitori_clock/README.md): a monotonic clock and its timer as a trait; no dependencies.
- [`crates/nitori_clock_tokio`](crates/nitori_clock_tokio/README.md): the `nitori_clock` clock of a tokio runtime; depends on `nitori_clock` and tokio.

### Runtime

- [`crates/nitori_runtime`](crates/nitori_runtime/src/lib.rs) defines traits for spawning async tasks and offloading blocking work. The default `std` feature adds `TaskTracker` to wait for a group of tasks to exit. Depends on `nitori_clock` and SNAFU.
- [`crates/nitori_runtime_tokio`](crates/nitori_runtime_tokio/src/lib.rs) binds task spawning, blocking work and timers to an existing Tokio runtime. Depends on `nitori_runtime`, `nitori_clock`, `nitori_clock_tokio`, Tokio and SNAFU.

### Cryptography

- [`crates/nitori_crypto`](crates/nitori_crypto/README.md): cryptographic capabilities as traits, with the TLS code points that name their algorithms; no dependencies.
- [`crates/nitori_crypto_ring`](crates/nitori_crypto_ring/README.md): the `nitori_crypto` capabilities implemented with ring; depends on `nitori_crypto`.
- [`crates/nitori_crypto_aws_lc`](crates/nitori_crypto_aws_lc/README.md): the `nitori_crypto` capabilities implemented with aws-lc-rs, including P-521 and ML-KEM; depends on `nitori_crypto`.

### Examples and benchmarks

- `examples/data-frame-codec`: a QUIC VarInt and HTTP/3 DATA frame codec with tests, compiler boundary probes and macro expansion tooling; depends on `nitori_call` and `nitori_io`. See its crate documentation.
- `benches/call-bench`: HTTP/2 and HTTP/3 benchmarks that compare ordinary async, tokio-util codecs and `nitori_call`; depends on `nitori_call`. See its crate documentation.

## Development

Install [rustup](https://rustup.rs/) and Python 3; `nitori_crypto_aws_lc` also needs a C compiler and CMake. The repository pins `nightly-2026-12-22` with rustfmt, Clippy and the `x86_64-unknown-none` target in `rust-toolchain.toml` (rustc 1.103.0-nightly, bd0fb336e). Run commands from the repository root so rustup selects this toolchain. Nightly language features are required. The libraries target crates.io. The benchmark, example and driver fixtures are workspace-only packages. `nitori_id`, `nitori_clock`, `nitori_crypto`, `nitori_call`, `nitori_driver`, `nitori_driver_timer`, `nitori_io`, `nitori_codec`, `nitori_tlv`, `nitori_sync`, `nitori_bytes` and `nitori_buffer` build without the standard library, with `alloc`; the parts of `nitori_call`, `nitori_io` and `nitori_sync` that need it are behind their default `std` feature, and `nitori_driver`'s default `std` feature turns on `nitori_call`'s, so that a driver can be `Send`; `nitori_driver_timer`'s turns on `nitori_driver`'s and `nitori_codec`'s those of `nitori_call` and `nitori_io`. `nitori_hetero`, `nitori_iter` and `nitori_runtime` build with `core` alone when default features are disabled. These crates are checked on `x86_64-unknown-none`, a target without the standard library that has 64-bit atomics, one package at a time, since a workspace build unifies the `std` features of all packages.

The workspace uses [`nitori_snafu`](https://github.com/opengensokyonet/snafu) from crates.io under the name `snafu`. Its conditional diagnostic trait implementations and decoupled error construction are required. Cargo fetches this source automatically; no sibling checkout is needed.

```sh
git clone https://github.com/opengensokyonet/nitori.git
cd nitori
cargo fetch --locked
```

From the repository root:

```sh
scripts/check.sh
```

It checks locked dependency sources, formatting, Clippy on the workspace with default and all features, Clippy on `x86_64-unknown-none` without default features for every package whose `lib.rs` declares `no_std`, the tests and doctests of the workspace with default and all features, the `nitori_io` tests with `tokio` and with `futures`, the compiler boundary probes, and the examples. It runs every item even after a failure and exits 1 at the end if any failed. Cargo reads the usual environment variables, for example `CARGO_NET_OFFLINE=true`, `CARGO_BUILD_JOBS`, `RUST_TEST_THREADS` and `CARGO_TARGET_DIR`.

To list the packages checked on `x86_64-unknown-none` and reproduce the check for `nitori_runtime` alone, run these commands from the repository root.

```sh
python3 scripts/no_std_packages.py
cargo clippy --locked -p nitori_runtime --target x86_64-unknown-none --no-default-features -- -D warnings
```

The boundary probes run offline after Cargo has fetched workspace dependencies. Consumers of `#[call]` do not need a direct pin-projection dependency.

For local SNAFU development, an ignored `.cargo/config.toml` may patch both `nitori_snafu` and `nitori_snafu_derive` under `[patch.crates-io]` to a local checkout. Run `cargo metadata --format-version 1` to update the local lockfile and verify both manifest paths before using `--locked`. Keep that configuration and the resulting path-source lockfile changes out of commits.

## License

Software and code examples are licensed under either [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. Explanatory documentation is licensed under [CC BY 4.0](LICENSE-CC-BY). Contributors retain copyright in their contributions. Project names and logos are not licensed as trademarks by these licenses.
