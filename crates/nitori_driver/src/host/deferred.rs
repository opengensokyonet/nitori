use core::mem;

use nitori_sync::{
    transact::Later,
    unwinding::Steps,
    wakes::{HeldWakes, Wakes},
};

use crate::{
    call::Composition,
    driver::{Driver, EndedNodes, OuterWake, ProjectionVec},
};

/// Cleanup owned by the caller outside a state borrow.
///
/// Release runs callbacks, drops ended nodes, drops detached drivers, delivers
/// outer notifications and finally delivers application wakes. Each group
/// preserves insertion order. With `std` and unwinding, independent steps
/// finish before the first panic resumes. During an existing unwind secondary
/// failures are suppressed. Without `std`, cleanup runs directly.
///
/// Borrowed callbacks need only live until release. Like [`Later`], this
/// local batch cannot be sent between threads. It never lives in the host.
#[must_use = "release deferred work after leaving every enclosing borrow"]
pub struct Deferred<'a, Q: Composition> {
    later: Later<'a>,
    ended: ProjectionVec<EndedNodes<Q>>,
    trees: ProjectionVec<Driver<Q>>,
    outer: OuterWake,
    wakes: Wakes,
}

impl<Q: Composition> Default for Deferred<'_, Q> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, Q: Composition> Deferred<'a, Q> {
    /// Starts an empty batch without allocating.
    pub const fn new() -> Self {
        Self {
            later: Later::new(),
            ended: ProjectionVec::new(),
            trees: ProjectionVec::new(),
            outer: OuterWake::new(),
            wakes: Wakes::new(),
        }
    }

    /// Reserves room for an expected burst of waiter notifications.
    pub fn with_wakes_capacity(actions: usize) -> Self {
        let mut batch = Self::new();
        batch.wakes = Wakes::with_capacity(actions);
        batch
    }

    /// Schedules callbacks or resources for release before node destruction.
    pub fn later(&mut self) -> &mut Later<'a> {
        &mut self.later
    }

    /// Queues waiter notifications and obsolete registrations.
    pub fn wakes(&mut self) -> &mut Wakes {
        &mut self.wakes
    }

    /// Holds driver notifications and retired outer registrations.
    pub fn outer(&mut self) -> &mut OuterWake {
        &mut self.outer
    }

    /// Appends a detached group of nodes in entry order.
    pub fn push_ended(&mut self, mut nodes: EndedNodes<Q>) {
        nodes.retire_outer(&mut self.outer);
        self.ended.push(nodes);
    }

    /// Defers destruction of a detached driver. The first fits inline.
    pub fn retire_tree(&mut self, mut tree: Driver<Q>) {
        let _ = tree.with_deferred_wake(&mut self.outer);
        if let Some(nodes) = tree.take_ended() {
            self.push_ended(nodes);
        }
        self.trees.push(tree);
    }

    /// Transfers the waiter actions queued so far to an enclosing layer.
    /// Release that token after this batch and after the outermost borrow.
    pub fn hold_wakes(&mut self, held: &mut HeldWakes) {
        held.wakes().collect(&mut self.wakes);
    }

    /// Performs all outstanding work now.
    pub fn release(self) {
        drop(self);
    }
}

impl<Q: Composition> Drop for Deferred<'_, Q> {
    fn drop(&mut self) {
        let mut steps = Steps::new();
        steps.run(|| drop(mem::take(&mut self.later)));
        for nodes in mem::take(&mut self.ended) {
            steps.run(|| drop(nodes));
        }
        for tree in mem::take(&mut self.trees) {
            steps.run(|| drop(tree));
        }
        steps.run(|| mem::take(&mut self.outer).notify());
        steps.run(|| self.wakes.flush());
        steps.finish();
    }
}
