//! Operations derived from the capabilities, with their operation-specific
//! failures. The primitive operations are generated in [`crate::read`],
//! [`crate::read_chunk`], [`crate::skip`], [`crate::at_end`], [`crate::exact_len`], [`crate::write`],
//! [`crate::flush`], [`crate::receive_item`] and [`crate::send_item`].
//!
//! Each `name` function is also an operation struct `Name` with conveniences:
//! `NameExt` on receiver accesses inside operations and `NameHostExt` on call
//! executors. The struct of [`send`](fn@send) is
//! [`send::Send`](struct@send::Send), in a module of its own. Constructing an operation only captures its arguments; all checks
//! and IO happen when it is polled. Derived operations preserve completed
//! prefixes on Pending, errors, and cancellation; they never roll back.

mod copy;
mod item;
mod read;
mod skip;
mod write;

pub use copy::*;
pub use item::*;
pub use read::*;
pub use skip::*;
pub use write::*;
