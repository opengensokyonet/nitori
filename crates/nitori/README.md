# nitori

Nitori provides async calls, byte storage, I/O, connection drivers and runtime
adapters. Version `0.1.0-alpha.1` is experimental. APIs may change between
alpha releases. Use nightly Rust (tested with `nightly-2026-12-22`).

The crate is `#![no_std]`. With default features it has no dependencies and
exports no modules. Select the modules you use in your project's `Cargo.toml`.

```toml
[dependencies]
nitori = { version = "0.1.0-alpha.1", features = ["iter"] }
```

```rust
# #[cfg(feature = "iter")]
# {
use nitori::iter::{FromIter, LendNext};

let mut values = FromIter([1, 2].into_iter());
assert_eq!(values.lend_next(), Some(1));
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
| `core` | Enables all 15 modules above without `std`. Some require `alloc` or 64-bit atomics. |
| `std` | Enables standard library support in selected crates. Selects no modules on its own. |
| `tokio` | Enables `std`, `clock`, `runtime`, `clock_tokio` and `runtime_tokio`. |
| `aws-lc` | Enables `std`, `crypto` and `crypto_aws_lc`. Requires a C compiler and CMake. |
| `ring` | Enables `std`, `crypto` and `crypto_ring`. |
| `full` | Enables `core`, `tokio`, `aws-lc` and `ring` together. |

The modules are re-exports. For subcrate-specific features or macros that
refer to a crate by name, add that crate directly to your dependencies.
