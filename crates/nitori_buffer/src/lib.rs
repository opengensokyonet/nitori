//! Byte storage that holds records without keeping the buffers they arrived
//! in, bounded by bytes, and that reassembles data written at any offset.
//!
//! - [`record_queue`]: first-in first-out storage for byte records, bounded
//!   by the bytes it holds, with three implementations that keep the bytes
//!   differently.
//! - [`reassembly`]: storage that takes data at any offset, out of order or
//!   more than once, and hands it out in order, with an implementation that
//!   keeps the data in pages.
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
pub mod reassembly;
pub mod record_queue;
