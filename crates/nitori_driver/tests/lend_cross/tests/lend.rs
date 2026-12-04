//! Compiles the generic client and its consuming compositions in separate crates.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use nitori_driver_lend_fixture as client;

#[path = "../cases.rs"]
mod cases;
