//! Positions within a segmented list or sum.

use core::marker::PhantomData;

/// Zero-based position within the current segment.
pub struct In<const P: usize>;

/// A position in the next segment.
pub struct Next<I>(PhantomData<I>);
