//! Byte storage that holds records without keeping the buffers they arrived
//! in, bounded by bytes.
//!
//! - [`record_queue`]: first-in first-out storage for byte records, bounded
//!   by the bytes it holds, with three implementations that keep the bytes
//!   differently.
//! - [`byte_quota`]: a count of bytes several holders share, bounded by a
//!   capacity.
#![no_std]
#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]

extern crate alloc;

pub mod byte_quota;
pub mod record_queue;
