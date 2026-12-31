#![no_std]
#![forbid(unsafe_code)]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![doc = include_str!("../README.md")]

extern crate alloc;

mod as_buf;
mod join;
mod split;

pub use as_buf::{AsBuf, BytesCursor};
pub use join::Join;
pub use split::{SplitTo, SplitToError, read_array};
