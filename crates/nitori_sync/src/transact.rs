//! Single-borrow operations with explicit post-borrow cleanup.

use crate::{
    SharedState,
    unwinding::{Steps, catch},
    wakes::Wakes,
};
use alloc::{boxed::Box, vec::Vec};
use core::fmt;

/// Heterogeneous one-shot callbacks in registration order. Each deferred
/// callback uses a box so it can own arbitrary values borrowed for `'a`.
/// An empty list allocates nothing.
#[derive(Default)]
#[must_use = "dropping the list runs pending cleanup"]
pub struct Later<'a>(Vec<Box<dyn FnOnce() + 'a>>);

impl fmt::Debug for Later<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Later")
            .field("len", &self.0.len())
            .finish_non_exhaustive()
    }
}

impl<'a> Later<'a> {
    /// Creates an empty list.
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Schedules a callback after the borrow.
    pub fn defer(&mut self, action: impl FnOnce() + 'a) {
        self.0.push(Box::new(action));
    }

    /// Moves a value out of the state for destruction after the borrow.
    pub fn discard<T: 'a>(&mut self, value: T) {
        self.defer(move || drop(value));
    }

    fn run(&mut self, steps: &mut Steps) {
        for action in self.0.drain(..) {
            steps.run(action);
        }
    }
}

impl Drop for Later<'_> {
    fn drop(&mut self) {
        let mut steps = Steps::new();
        self.run(&mut steps);
        steps.finish();
    }
}

/// Borrows once, runs deferred callbacks in order, then delivers queued wakers.
///
/// With `std`, catches an operation panic inside the borrow to avoid poisoning
/// a mutex. After cleanup the operation panic takes precedence over cleanup
/// failures. State changes are not rolled back. Without `std` a panic unwinds
/// normally. Use only in-memory transfers in `op`, including on early returns.
/// Clone wakers before entry. For nested borrows pass an outer [`Wakes`] and
/// [`Later`] through the inner operation instead of starting a new transaction.
pub fn transact<'a, S: SharedState + ?Sized, R>(
    state: &S,
    op: impl FnOnce(&mut S::State, &mut Later<'a>, &mut Wakes) -> R,
) -> R {
    let mut wakes = Wakes::new();
    let mut later = Later::new();
    let output = state.with(|state| catch(|| op(state, &mut later, &mut wakes)));
    let mut steps = Steps::new();
    later.run(&mut steps);
    steps.run(|| wakes.flush());
    steps.finish_with(output)
}
