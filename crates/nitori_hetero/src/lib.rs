//! Heterogeneous lists and sums with seven elements per full segment.
//!
//! A sequence has one shape. The first segment may be short, and all
//! subsequent segments are full. This keeps prepend local to the front
//! and limits traversal to one trait step per segment for indexed access.

#![no_std]
#![forbid(unsafe_code)]

pub mod list;
pub mod position;
pub mod sum;
