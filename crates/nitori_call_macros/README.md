# nitori_call_macros

Procedural macros backing `nitori_call` and `nitori_codec`. Import these macros
through `nitori_call` (`#[nitori_call::call]`, `#[nitori_call::capability]`)
and `nitori_codec` (`#[derive(nitori_codec::staged::MapIo)]`) rather than
depending on this crate directly.

## Provided macros

- `#[call]` — turns an `async fn` whose leading parameter(s) are receiver
  accesses into a reusable `Operation` struct plus `*Ext` (on accesses) and
  `*HostExt` (on `CallExecutor` hosts) convenience traits. Supports `sync`,
  `yields = Type`, and `module = name | self`.
- `#[capability]` — generates primitive operation structs and convenience
  traits for every `poll_*` method of a `ReceiverFamily` capability trait, as
  well as forwarding methods for its synchronous methods.
- `#[derive(MapIo)]` — derives `nitori_codec::staged::MapIo` for structs and
  enums carrying an I/O handle (`#[map_io(S)]` or `#[map_io(within = P)]`).

## Examples

### Defining a streaming lent-resource operation with `#[call]`

From `crates/nitori_call/examples/call_composition.rs`:

```rust,ignore
#![feature(impl_trait_in_assoc_type, yield_expr)]
use nitori_call::{ReceiverAccess, call};
use nitori_io::{Write, calls::{WriteAllError, WriteAllExt as _}};
use snafu::{ResultExt, Snafu};

#[call(sync, yields = usize)]
async fn write_line<F: Write<(), Report: nitori_io::Combine>, A: ReceiverAccess<Family = F>>(
    io: &mut A,
    line: &[u8],
) -> Result<usize, WriteLineError<F::Error>> {
    io.write_all(line, ()).await.context(LineSnafu)?;
    yield line.len();
    io.write_all(b"\n".as_slice(), ()).await.context(NewlineSnafu)?;
    Ok(line.len() + 1)
}
```

### Declaring a capability trait with `#[capability]`

From `crates/nitori_io/src/lib.rs`:

```rust,ignore
use core::{pin::Pin, task::{Context, Poll}};
use nitori_call::{ReceiverFamily, capability};

#[capability]
pub trait AtEnd: ReceiverFamily {
    type RemainderError;

    fn poll_at_end<'visit>(
        source: Pin<&mut Self::ReceiverView<'visit>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, Self::RemainderError>>
    where
        Self: 'visit;
}
```

### Deriving `MapIo` for staged codec values

From `crates/nitori_codec/tests/map_io.rs`:

```rust,ignore
use nitori_codec::staged::MapIo;

#[derive(MapIo)]
#[map_io(S)]
enum Event<S> {
    Header { source: S, kind: u8 },
    Payload(S, usize),
}

#[derive(MapIo)]
#[map_io(within = P)]
struct Envelope<P>(u16, P);
```
