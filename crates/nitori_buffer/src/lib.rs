//! Byte storage that holds records without keeping the buffers they arrived
//! in, bounded by bytes, that reassembles data written at any offset, and
//! that reuses receive blocks once nothing cut from them is left.
//!
//! - [`record_queue`]: first-in first-out storage for byte records, bounded
//!   by the bytes it holds, with three implementations that keep the bytes
//!   differently.
//! - [`reassembly`]: storage that takes data at any offset, out of order or
//!   more than once, and hands it out in order, with an implementation that
//!   keeps the data in pages.
//! - [`reclaimable`]: blocks to read into again and again, cut from the
//!   front and taken back whole once what was cut off is released, and a
//!   pool that hands them out.
//! - [`byte_quota`]: a count of bytes several holders share, bounded by a
//!   capacity.
#![no_std]
#![deny(unsafe_code)]
#![warn(
    missing_docs,
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core,
    clippy::undocumented_unsafe_blocks
)]

extern crate alloc;

pub mod byte_quota;
pub mod reassembly;
pub mod reclaimable;
pub mod record_queue;
