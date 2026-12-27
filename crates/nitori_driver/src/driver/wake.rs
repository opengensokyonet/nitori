//! Waking a call without a lock: a mark for each call in its node's head,
//! and a stack of the nodes marked since the driver last took them.
//!
//! A call's waker sets its bit in its node's marks; the node whose marks
//! were empty goes on the ready stack, a list linked through the nodes'
//! heads by node number, pushed with a compare-and-swap and taken whole
//! with a swap. Then the outer waker of the last poll is woken, once for
//! each poll.
//!
//! The wakers of all calls share one slot for the outer waker, and a poll
//! puts its own there. A call's waker is made once and reaches whichever
//! task polls the driver, so another outer waker costs no call a poll.
//! Whether two outer wakers are of one task cannot be told: `will_wake`
//! may say no each time.
//!
//! A wake marks first and then takes the outer waker out of the slot; a poll
//! puts its outer waker there first and then takes the marks. Either the
//! poll finds the mark, or the wake finds the outer waker of that poll. A
//! wake that finds the slot empty follows one that emptied it since the
//! last poll began, so another poll is due. When a wake meets a poll at
//! the slot, the poll wakes its own outer waker.
//! `verification/driver-wake-loom` explores the interleavings.
//!
//! A node's number is not given to another node while a waker of the old
//! one is alive or the old one is on the stack: its head stays in the
//! driver's table, retired, until then. A waker of a node that ended marks
//! the retired head and wakes nothing.
use alloc::{sync::Arc, task::Wake, vec::Vec};
use core::{
    sync::atomic::Ordering::{Acquire, SeqCst},
    task::Waker,
};

use super::atomic::{AtomicBool, AtomicU64, AtomicUsize, AtomicWaker, fence};

/// What every waker of a driver shares.
#[derive(Debug)]
pub(crate) struct Shared {
    /// The ready stack: the number of the node on top, plus one; 0 when
    /// empty.
    top: AtomicUsize,
    /// The driver ended: wakes do nothing.
    pub(crate) closed: AtomicBool,
    /// The outer waker of the last poll, until a call's waker wakes it.
    outer: AtomicWaker,
}
impl Default for Shared {
    fn default() -> Self {
        Self {
            top: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            outer: AtomicWaker::new(),
        }
    }
}

/// The head of a node: the marks of its calls and its link in the ready stack.
#[derive(Debug)]
pub(crate) struct NodeHead {
    pub(crate) id: usize,
    pub(crate) marks: AtomicU64,
    next: AtomicUsize,
    pub(crate) dead: AtomicBool,
}
impl NodeHead {
    pub(crate) fn new(id: usize) -> Self {
        Self {
            id,
            marks: AtomicU64::new(0),
            next: AtomicUsize::new(0),
            dead: AtomicBool::new(false),
        }
    }
    /// Whether nothing refers to the head but the driver's table, and it
    /// is not on the stack: its number can go to another node.
    pub(crate) fn reusable(head: &Arc<Self>) -> bool {
        if Arc::strong_count(head) != 1 {
            return false;
        }
        // `strong_count` is a relaxed read. A waker that marked the head
        // did so (`fetch_or`) before it dropped its `Arc`, which releases;
        // this fence makes that drop, seen through the count of one,
        // happen before the read of the marks below, so a mark made before
        // the last waker went away is seen and the number is not given out
        // while the node is still on the stack.
        fence(Acquire);
        head.marks.load(SeqCst) == 0
    }
}

impl Shared {
    /// A poll with the outer waker `waker` begins: what is marked from now
    /// on wakes it. Comes before the poll first [takes](Self::take) the marks.
    pub(crate) fn begin_poll(&self, waker: &Waker) {
        self.outer.register(waker);
    }
    /// Move a direct registration out before installing a deferred one.
    pub(super) fn take_outer(&self) -> Option<Waker> {
        self.outer.take()
    }

    /// A mark published while the registration was being moved.
    pub(super) fn has_marks(&self) -> bool {
        self.top.load(SeqCst) != 0
    }

    /// Mark the call `bit` of `head`'s node; a node whose marks were empty
    /// goes on the stack. Then wake the outer waker, unless it was woken
    /// since the last poll began.
    fn mark(&self, head: &NodeHead, bit: u64) {
        if self.closed.load(SeqCst) || head.dead.load(SeqCst) {
            return;
        }
        if head.marks.fetch_or(bit, SeqCst) == 0 {
            let mut top = self.top.load(SeqCst);
            loop {
                head.next.store(top, SeqCst);
                match self
                    .top
                    .compare_exchange_weak(top, head.id + 1, SeqCst, SeqCst)
                {
                    Ok(_) => break,
                    Err(now) => top = now,
                }
            }
        }
        self.outer.wake();
    }
    /// Take the whole stack into `out`: the numbers of the nodes marked,
    /// in the order they were first marked. `head` gives the head of a
    /// number, live or retired.
    pub(crate) fn take<'h>(
        &self,
        head: impl Fn(usize) -> Option<&'h NodeHead>,
        out: &mut Vec<usize>,
    ) {
        let mut at = self.top.swap(0, SeqCst);
        out.clear();
        while at != 0 {
            let id = at - 1;
            out.push(id);
            // Invariant: a number on the stack keeps its head in the table
            // until it is taken off ([`NodeHead::reusable`]).
            at = head(id).map_or(0, |h| h.next.load(SeqCst));
        }
        out.reverse();
    }
}

/// The waker of one call of a node.
pub(crate) struct CallWaker {
    shared: Arc<Shared>,
    head: Arc<NodeHead>,
    bit: u64,
    /// Reused by successive waits, shared with the future without a
    /// separate allocation.
    pub(crate) settle: SettleSlot,
}
impl CallWaker {
    pub(crate) fn new(shared: Arc<Shared>, head: Arc<NodeHead>, bit: u64) -> Self {
        Self {
            shared,
            head,
            bit,
            settle: SettleSlot::default(),
        }
    }
}
impl Wake for CallWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.shared.mark(&self.head, self.bit);
    }
}

/// One wait for the driver to finish a loan. Only an intermediate
/// executor needs a waker in addition to the call's own.
pub(crate) struct SettleSlot {
    pub(crate) state: AtomicUsize,
    pub(crate) branch: AtomicWaker,
}
impl Default for SettleSlot {
    fn default() -> Self {
        Self {
            state: AtomicUsize::new(0),
            branch: AtomicWaker::new(),
        }
    }
}
