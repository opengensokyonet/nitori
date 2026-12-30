# nitori_driver_macros

Procedural macros backing `nitori_driver`. Import these macros through
`nitori_driver` rather than depending on this crate directly.

## Provided macros

- `#[derive(Numbered)]` — assigns a deterministic 64-bit type-level identifier
  (`nitori_driver::id::Numbered`) and `AtTarget` marker to components, node
  kinds, parts, reaction points, and contribution families.
- `#[export_needs]` / `#[export_needs(export)]` — preserves a trait `impl`
  (`Build`, `Component`, `CallKind`, `Reaction`, `HandleRequest`, `Capability`,
  or `Contribute`) and exports its `Needs` / `BuildNeeds` declarations for
  compile-time loan checking in `composition!`.
- `#[reexport_declarations(...)]` — re-exports hidden declaration callbacks
  alongside a `pub use` or `type` alias so downstream crates can reference
  components, parts, calls, or handlers by their re-exported path.
- `part!` — declares a composable part's `Args`, `components`, `constructors`,
  `calls`, and `reactions` per node kind.
- `composition!` — assembles concrete parts, node views, request handlers,
  `locators`, `scoped` external operations, and optional `budget` / `service`
  into a `Composition` with statically verified borrow plans.

## Examples

### Declaring node kinds, parts, and exported needs

From `crates/nitori_driver/tests/walkthrough.rs`:

```rust,ignore
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeEnding, NodeStarted},
    structure::{NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List![SlotVec<u32, Stream>];
    type Request = ConnAsk;
    type Handler = ConnHandler;
}

#[derive(Numbered)]
struct Hub { asked: u32, ended: u32 }

#[export_needs]
impl<L: PartList<L>> Component<Core, L, Conn> for Hub {
    type Needs = Ref<Self>;
    fn end<P: Pos>(view: View<'_, Self::Needs, P>, _cause: EndCause<'_, ()>) {
        let _ = view.ended;
    }
}

#[derive(Numbered)]
struct Core;
part! {
    impl<L> Part<L> for Core {
        type Args = CoreArgs;
        components [Conn: [Hub], Stream: [Flow]];
        calls [Conn: [Opener]];
        reactions [Conn: [NodeStarted<Conn> => ConnStarted, NodeEnding<Stream> => StreamEnding]];
    }
}
```

### Re-exporting declarations from a facade crate

From `crates/nitori_driver_timer/src/lib.rs`:

```rust,ignore
#[nitori_driver::reexport_declarations(CallKind)]
pub use fire::FireTimers;
#[nitori_driver::reexport_declarations(part)]
pub use part::Part;
#[nitori_driver::reexport_declarations(Build, Component)]
pub use table::TimerTable;
```
