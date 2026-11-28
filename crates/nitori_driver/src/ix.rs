//! Positions in component rows and flat column unions.
//!
//! Keep the path and marker names short: position proofs repeat them at
//! every step, and the proof types appear in symbols and debug names.
use core::marker::PhantomData;

/// The head of the row or union.
pub struct H;
/// The position `I` in the tail.
pub struct T<I>(PhantomData<fn() -> I>);
