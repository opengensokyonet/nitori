//! The data shared by the calls and operations in one driver batch.

use alloc::{collections::VecDeque, vec::Vec};
use core::cell::Cell;

use nitori_clock::MonotonicClock;

use crate::{
    need::{ComponentWaker, LentClock, RequestBox, WakeBox},
    structure::NodeIdent,
};

/// The clock, wake box, request queues and deferred points lent during
/// operations.
pub struct DriverContext<C: MonotonicClock, P, Requests> {
    pub(crate) clock: LentClock<C>,
    pub(crate) wakes: WakeList<P>,
    pub(crate) requests: Requests,
    pub(crate) order: u64,
    pub(crate) deferred: DeferredList,
}

/// The number of a deferred point, read from its type-level number.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct PointNumber(pub(crate) u64);

/// The number the composition gave a runner of the reactions to a deferred
/// point at one node kind.
///
/// Written by [`composition!`](crate::composition!): the numbers are made
/// along with the dispatch that runs them, and the number is read back only
/// there.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeferredRunnerNumber(u32);
impl DeferredRunnerNumber {
    /// The runner numbered `number` by the composition.
    #[must_use]
    pub const fn new(number: u32) -> Self {
        Self(number)
    }
    /// The number, to match against those the composition gave.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A deferred point recorded at a node: the point, the node, and the
/// composition's runner of the point's reactions at the node's kind.
#[derive(Clone, Copy)]
pub(crate) struct Deferral {
    /// The point.
    pub(crate) point: PointNumber,
    /// The node it was recorded at.
    pub(crate) node: NodeIdent,
    /// The runner, numbered by the composition.
    pub(crate) runner: DeferredRunnerNumber,
}
impl Deferral {
    /// Whether both are the same point at the same node.
    fn same(&self, other: &Self) -> bool {
        self.point == other.point && self.node == other.node
    }
}

/// The deferred points recorded in a step, in the order they were first
/// recorded: those before `ran` have run, the others wait.
///
/// The driver keeps it for its life, so that a step that records points
/// does not allocate once the room is there.
#[derive(Default)]
pub(crate) struct DeferredList {
    entries: Vec<Deferral>,
    ran: usize,
}
impl DeferredList {
    /// Record `deferral` after those waiting, unless the same point waits
    /// at the same node already: then it keeps its place.
    ///
    /// The search runs over those waiting, the latest first: a step
    /// records few distinct points at few nodes.
    pub(crate) fn record(&mut self, deferral: Deferral) {
        let waiting = self.entries.get(self.ran..).unwrap_or_default();
        if waiting.iter().rev().any(|d| d.same(&deferral)) {
            return;
        }
        self.entries.push(deferral);
    }
    /// The first point waiting, now counted as run.
    pub(crate) fn next(&mut self) -> Option<Deferral> {
        let next = *self.entries.get(self.ran)?;
        self.ran += 1;
        Some(next)
    }
    /// Whether no point waits.
    pub(crate) fn is_empty(&self) -> bool {
        self.ran >= self.entries.len()
    }
    /// Forget every point, keeping the room.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.ran = 0;
    }
}

/// The requests `R` put in during a lending, each with its place in the
/// order of the context.
///
/// The driver handles them from a queue: it moves the requests put in so
/// far to the queue, then takes them off one at a time, in the order of
/// the context across every list.
pub struct RequestList<R> {
    requests: Vec<(u64, R)>,
    queue: VecDeque<(u64, R)>,
}
impl<R> Default for RequestList<R> {
    fn default() -> Self {
        Self::new()
    }
}
impl<R> RequestList<R> {
    /// No requests.
    pub(crate) fn new() -> Self {
        Self {
            requests: Vec::new(),
            queue: VecDeque::new(),
        }
    }
    /// The requests put in, each with its place in the order, leaving the
    /// list empty.
    #[cfg(test)]
    pub(crate) fn take(&mut self) -> Vec<(u64, R)> {
        core::mem::take(&mut self.requests)
    }
    /// Move the requests put in so far behind those queued.
    pub(crate) fn enqueue(&mut self) {
        self.queue.extend(self.requests.drain(..));
    }
    /// The first request queued.
    pub(crate) fn first(&self) -> Option<&(u64, R)> {
        self.queue.front()
    }
    /// The places in the order of the requests queued.
    pub(crate) fn queued(&self) -> impl Iterator<Item = u64> + '_ {
        self.queue.iter().map(|(order, _)| *order)
    }
    /// Take the first request queued off the queue.
    pub(crate) fn pop(&mut self) -> Option<(u64, R)> {
        self.queue.pop_front()
    }
}
impl<R: crate::structure::NodeKind, K: crate::structure::NodeKind>
    RequestList<crate::request::NodeRequest<R, K>>
{
    /// Queue the newly added requests and mark their kind in the dispatch order.
    #[doc(hidden)]
    pub fn enqueue_at(&mut self, kind: usize, out: &mut Vec<(u64, usize)>) {
        self.enqueue();
        out.extend(self.queued().map(|order| (order, kind)));
    }

    /// The place in the order and route of the first queued request.
    #[doc(hidden)]
    pub fn first_at(&self) -> Option<(u64, &crate::structure::KeyRoute<R>)> {
        self.first()
            .map(|(order, request)| (*order, request.at.route()))
    }
}
impl<R> RequestList<R> {
    /// Borrows the request box for this batch.
    #[doc(hidden)]
    pub fn lend<'a>(&'a mut self, order: &'a Cell<u64>) -> RequestBox<'a, R> {
        RequestBox::new(Cell::from_mut(&mut self.requests), order)
    }
}

/// The wakes at the priority `P` put in during a lending, in the order
/// they were put in.
pub struct WakeList<P> {
    wakes: Vec<(ComponentWaker, P)>,
}
impl<P> WakeList<P> {
    /// No wakes.
    pub(crate) fn new() -> Self {
        Self { wakes: Vec::new() }
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.wakes.is_empty()
    }
    /// The wakes put in, in order, leaving the list empty.
    pub(crate) fn take(&mut self) -> Vec<(ComponentWaker, P)> {
        core::mem::take(&mut self.wakes)
    }
    /// The wakes put in, in order, swapped with those in `other`.
    pub(crate) fn swap(&mut self, other: &mut Vec<(ComponentWaker, P)>) {
        core::mem::swap(&mut self.wakes, other);
    }
}
impl<P> WakeList<P> {
    pub(crate) fn lend(&mut self) -> WakeBox<'_, P> {
        WakeBox::new(Cell::from_mut(&mut self.wakes))
    }
}
