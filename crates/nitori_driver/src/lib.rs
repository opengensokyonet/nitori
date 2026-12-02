#![no_std]
#![feature(associated_type_defaults, type_alias_impl_trait)]
#![cfg_attr(test, feature(impl_trait_in_assoc_type))]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

extern crate alloc;
extern crate self as nitori_driver;

/// The segmented types used by the driver and its generated code.
pub use nitori_hetero;

pub mod call;
pub mod capability;
pub mod component;
pub mod driver;
pub mod id;
pub mod need;
pub mod react;
pub mod request;
pub mod structure;
#[cfg(test)]
mod test_fixtures;

/// What the examples of the documentation prove needs with. Not for use;
/// nothing here is stable.
#[doc(hidden)]
pub mod __private;
