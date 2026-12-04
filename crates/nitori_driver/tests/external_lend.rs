//! Exercises external loans without declaring their needs on the compositions.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

#[path = "lend_cross/cases.rs"]
mod cases;
#[path = "lend_cross/src/lib.rs"]
mod client;
