//! Compiles the fixture's consuming compositions with the part crate renamed.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use renamed_part as client;

#[path = "../../lend_cross/cases.rs"]
mod cases;
