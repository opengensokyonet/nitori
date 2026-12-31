//! The pinned registration owns the node storage. Only the list containing
//! the node may access its cells while linked. A projection is safe user code,
//! so it cannot serve as proof of membership, even when it usually selects
//! the same list. Check reachability before touching any linked cells.
//!
//! Publication and traversal require exclusive access to the list. Removal
//! disconnects every incoming edge before publishing a terminal state. The
//! owner's acquire load pairs with that release even when the list has moved
//! to a different lock. There is no pointer from a node back to a list.

use crate::{SharedState, transact, wakes::Wakes};
use core::{
    cell::Cell,
    fmt,
    future::Future,
    marker::PhantomPinned,
    pin::Pin,
    ptr::NonNull,
    sync::atomic::{AtomicU8, Ordering},
    task::{Context, Poll, Waker},
};

const NEW: u8 = 0;
const LINKED: u8 = 1;
const NOTIFIED: u8 = 2;
const CLOSED: u8 = 3;

type Link = Option<NonNull<Node>>;

struct Node {
    phase: AtomicU8,
    prev: Cell<Link>,
    next: Cell<Link>,
    task: Cell<Option<Waker>>,
    _pin: PhantomPinned,
}

// SAFETY: Before pinning, both links are empty. Once pinned, only the
// owning list accesses links and task, and the owner observes detachment
// through phase before reclaiming the storage. Waker itself is Send.
unsafe impl Send for Node {}

impl Node {
    const fn new() -> Self {
        Self {
            phase: AtomicU8::new(NEW),
            prev: Cell::new(None),
            next: Cell::new(None),
            task: Cell::new(None),
            _pin: PhantomPinned,
        }
    }

    fn fmt_registration(&self, name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only the atomic phase can be inspected independently of the list.
        let phase = match self.phase.load(Ordering::Relaxed) {
            NEW => "new",
            LINKED => "linked",
            NOTIFIED => "notified",
            CLOSED => "closed",
            _ => unreachable!("unknown registration phase"),
        };
        f.debug_struct(name)
            .field("phase", &phase)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct List {
    head: Link,
    tail: Link,
    closed: bool,
}

// SAFETY: Moving the list transfers sole access to the linked cells. A
// pinned node never moves with it. Its only user data is a Send Waker.
unsafe impl Send for List {}
// SAFETY: Shared references expose only list metadata, never the nodes.
// All traversals and mutations require exclusive access.
unsafe impl Sync for List {}

impl List {
    const fn new() -> Self {
        Self {
            head: None,
            tail: None,
            closed: false,
        }
    }

    fn contains(&mut self, target: NonNull<Node>) -> bool {
        if self.tail == Some(target) {
            return true;
        }
        let mut current = self.head;
        while let Some(ptr) = current {
            if ptr == target {
                return true;
            }
            // SAFETY: Traversal starts at our head and follows only our
            // links. Exclusive list access keeps every node linked and live.
            current = unsafe { ptr.as_ref() }.next.get();
        }
        false
    }

    // Called only by Registration::poll for its own pinned, fresh node.
    fn push(&mut self, node: &Node) {
        let ptr = Some(NonNull::from(node));
        node.prev.set(self.tail);
        if let Some(tail) = self.tail {
            // SAFETY: Our tail remains pinned until removed via this list.
            // No user code runs between installing edges and setting LINKED.
            unsafe { tail.as_ref() }.next.set(ptr);
        } else {
            self.head = ptr;
        }
        self.tail = ptr;
        node.phase.store(LINKED, Ordering::Release);
    }

    // The caller has proved membership by traversal or by taking our head.
    // No callbacks, allocations or fallible operations before publication.
    fn remove(&mut self, node: &Node, phase: u8, take_task: bool) -> Option<Waker> {
        let prev = node.prev.take();
        let next = node.next.take();
        if let Some(prev) = prev {
            // SAFETY: This is the predecessor in our exclusively borrowed
            // list. It stays pinned throughout this non-reentrant splice.
            unsafe { prev.as_ref() }.next.set(next);
        } else {
            self.head = next;
        }
        if let Some(next) = next {
            // SAFETY: The successor is still linked and pinned in this
            // list, with no other access to its cells until we release it.
            unsafe { next.as_ref() }.prev.set(prev);
        } else {
            self.tail = prev;
        }
        let task = if take_task { node.task.take() } else { None };
        // This must be the very last access, even when dropping the list.
        node.phase.store(phase, Ordering::Release);
        task
    }

    fn pop(&mut self, phase: u8, wakes: &mut Wakes) -> bool {
        let Some(head) = self.head else { return false };
        // SAFETY: The head belongs to this list. remove severs all edges
        // before publishing detachment and we never dereference head again.
        if let Some(task) = self.remove(unsafe { head.as_ref() }, phase, true) {
            wakes.wake(task);
        }
        true
    }

    fn close(&mut self, wakes: &mut Wakes) {
        self.closed = true;
        while self.pop(CLOSED, wakes) {}
    }

    fn cancel(&mut self, node: &Node, turns: bool, wakes: &mut Wakes) {
        let ptr = NonNull::from(node);
        if !self.contains(ptr) {
            return;
        }
        let granted = turns && self.head == Some(ptr);
        if let Some(old) = self.remove(node, CLOSED, true) {
            wakes.discard(old);
        }
        // The head owns the turn even before its next poll.
        if !granted {
            return;
        }
        let Some(head) = self.head else { return };
        // SAFETY: After splicing, this is the new, still linked head.
        // Its task is accessed only via this exclusive list borrow.
        if let Some(task) = unsafe { head.as_ref() }.task.take() {
            wakes.wake(task);
        }
    }
}

impl Drop for List {
    fn drop(&mut self) {
        // This may run inside an outer state borrow. Leave each waker in
        // its pinned owner, which will release it outside the borrow.
        while let Some(tail) = self.tail {
            // SAFETY: The current tail is pinned and belongs to this list.
            // remove publishes CLOSED only after disconnecting both edges.
            self.remove(unsafe { tail.as_ref() }, CLOSED, false);
        }
    }
}

/// A movable FIFO of pinned, independently cancellable [`Wait`] registrations.
///
/// Clone wakers before borrowing, then pass an outer [`Wakes`] to notifications.
/// Dropping the queue disconnects all nodes without calling wakers. Use
/// [`close`](Self::close) before drop to schedule sleeping tasks as well.
#[derive(Default)]
pub struct WaitQueue(List);

impl fmt::Debug for WaitQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WaitQueue")
            .field("is_empty", &self.is_empty())
            .field("closed", &self.0.closed)
            .finish_non_exhaustive()
    }
}

impl WaitQueue {
    /// Creates an open, empty queue.
    pub const fn new() -> Self {
        Self(List::new())
    }

    /// Whether no registrations remain.
    pub fn is_empty(&self) -> bool {
        self.0.head.is_none()
    }

    /// Selects the oldest waiter and reports whether one was present.
    pub fn wake_one(&mut self, wakes: &mut Wakes) -> bool {
        self.0.pop(NOTIFIED, wakes)
    }

    /// Selects every current waiter in registration order.
    pub fn wake_all(&mut self, wakes: &mut Wakes) {
        while self.wake_one(wakes) {}
    }

    /// Permanently closes registration and schedules all waiting tasks.
    pub fn close(&mut self, wakes: &mut Wakes) {
        self.0.close(wakes);
    }
}

/// A movable FIFO for serializing whole messages or frames.
///
/// The first [`Turn`] owns the grant until completion or cancellation. Removing
/// it passes the grant to the next node, including when the first task never
/// polled again after being woken. Drop disconnects without invoking wakers.
#[derive(Default)]
pub struct TurnQueue(List);

impl fmt::Debug for TurnQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnQueue")
            .field("is_empty", &self.is_empty())
            .field("closed", &self.0.closed)
            .finish_non_exhaustive()
    }
}

impl TurnQueue {
    /// Creates an open, idle queue.
    pub const fn new() -> Self {
        Self(List::new())
    }

    /// Whether there is neither an active writer nor a waiting one.
    pub fn is_empty(&self) -> bool {
        self.0.head.is_none()
    }

    /// Revokes the current turn, wakes waiters and refuses future turns.
    /// The caller must separately stop any write already in progress.
    pub fn close(&mut self, wakes: &mut Wakes) {
        self.0.close(wakes);
    }
}

trait Queue {
    const TURNS: bool;
    fn list(&mut self) -> &mut List;
}
impl Queue for WaitQueue {
    const TURNS: bool = false;
    fn list(&mut self) -> &mut List {
        &mut self.0
    }
}
impl Queue for TurnQueue {
    const TURNS: bool = true;
    fn list(&mut self) -> &mut List {
        &mut self.0
    }
}

// Keep a freshly cloned task outside the state borrow even if the
// projection panics. A failing destructor must not replace that panic.
struct DeferredTask(Option<Waker>);

impl Drop for DeferredTask {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            let mut batch = crate::wakes::WakeBatch::new();
            batch.discard(task);
        }
    }
}

struct Registration<S: SharedState, Q: Queue> {
    node: Node,
    shared: S,
    queue: fn(&mut S::State) -> &mut Q,
}

impl<S: SharedState, Q: Queue> Registration<S, Q> {
    const fn new(shared: S, queue: fn(&mut S::State) -> &mut Q) -> Self {
        Self {
            node: Node::new(),
            shared,
            queue,
        }
    }

    // Only called through Pin<&mut Wait> or Pin<&mut Turn>. The node is
    // structurally pinned and never exposed, moved or reused after removal.
    fn poll(
        &self,
        cx: &mut Context<'_>,
        mut wait_if: impl FnMut(&mut S::State) -> bool,
    ) -> Poll<bool> {
        let node = &self.node;
        match node.phase.load(Ordering::Acquire) {
            NOTIFIED => return Poll::Ready(true),
            CLOSED => {
                self.release_task();
                return Poll::Ready(false);
            }
            _ => {}
        }
        // Keep ownership here if the projection or predicate unwinds.
        let mut fresh = DeferredTask(Some(cx.waker().clone()));
        transact(&self.shared, |state, _, wakes| {
            let waiting = wait_if(state);
            let list = (self.queue)(state).list();
            let ptr = NonNull::from(node);
            match node.phase.load(Ordering::Acquire) {
                NOTIFIED => return Poll::Ready(true),
                CLOSED => {
                    // The list may have been dropped since the fast path.
                    if let Some(old) = node.task.take() {
                        wakes.discard(old);
                    }
                    return Poll::Ready(false);
                }
                NEW => {
                    if list.closed {
                        node.phase.store(CLOSED, Ordering::Release);
                        return Poll::Ready(false);
                    }
                    if !waiting {
                        node.phase.store(NOTIFIED, Ordering::Release);
                        return Poll::Ready(true);
                    }
                    list.push(node);
                }
                _ if !list.contains(ptr) => return Poll::Pending,
                _ if !waiting => {
                    if let Some(old) = list.remove(node, NOTIFIED, true) {
                        wakes.discard(old);
                    }
                    return Poll::Ready(true);
                }
                _ => {}
            }
            if Q::TURNS && list.head == Some(ptr) {
                return Poll::Ready(true);
            }
            if let Some(old) = node.task.replace(fresh.0.take()) {
                wakes.discard(old);
            }
            Poll::Pending
        })
    }

    fn release_task(&self) {
        // Called only by the unique owner after observing detachment.
        drop(DeferredTask(self.node.task.take()));
    }

    fn cancel(&self) {
        let node = &self.node;
        match node.phase.load(Ordering::Acquire) {
            NEW => node.phase.store(CLOSED, Ordering::Release),
            LINKED => transact(&self.shared, |state, _, wakes| {
                (self.queue)(state).list().cancel(node, Q::TURNS, wakes);
            }),
            _ => self.release_task(),
        }
    }
}

// Even a broken safe SharedState implementation can panic before calling
// the closure, skip it or present an unrelated queue. Never let drop glue
// reclaim a linked node, including on those unwind paths.
struct CheckDetached<'a>(&'a Node);

impl Drop for CheckDetached<'_> {
    fn drop(&mut self) {
        if self.0.phase.load(Ordering::Acquire) == LINKED {
            #[cfg(feature = "std")]
            std::process::abort();
            #[cfg(not(feature = "std"))]
            {
                // A panic cannot unwind through the C ABI, even on targets
                // where core has no stable process abort primitive.
                extern "C" fn abort() -> ! {
                    panic!("linked registration lost its queue")
                }
                abort();
            }
        } else {
            // The old list may have disconnected this node while cancel
            // was looking in a replacement list. Isolate the final release
            // here, outside the borrow, before field drop glue can run.
            drop(DeferredTask(self.0.task.take()));
        }
    }
}

impl<S: SharedState, Q: Queue> Drop for Registration<S, Q> {
    fn drop(&mut self) {
        let _check = CheckDetached(&self.node);
        self.cancel();
    }
}

/// One wait for a notification. Polling returns `true` for a notification
/// and `false` for closure or cancellation. Drop withdraws the registration.
///
/// Keep the same logical queue accessible through the projection until
/// detachment. Drop outside the state borrow. If withdrawal cannot reach a
/// still-linked node (including on a borrow panic), the process aborts.
#[must_use = "a wait registers only when polled and drop cancels it"]
pub struct Wait<S: SharedState>(Registration<S, WaitQueue>);

impl<S: SharedState> fmt::Debug for Wait<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.node.fmt_registration("Wait", f)
    }
}

impl<S: SharedState> Wait<S> {
    /// Selects the queue within the shared state on every access.
    pub const fn new(shared: S, queue: fn(&mut S::State) -> &mut WaitQueue) -> Self {
        Self(Registration::new(shared, queue))
    }

    /// Checks the condition in the same borrow as registration to avoid lost
    /// notifications. A false condition completes immediately with `true`.
    /// Recheck application state after a notification.
    pub fn poll_if(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        wait_if: impl FnMut(&mut S::State) -> bool,
    ) -> Poll<bool> {
        self.0.poll(cx, wait_if)
    }

    /// Withdraws this registration without waking it.
    pub fn cancel(self: Pin<&mut Self>) {
        self.0.cancel();
    }
}

impl<S: SharedState> Future for Wait<S> {
    type Output = bool;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
        self.poll_if(cx, |_| true)
    }
}

/// A pinned, single-use writer reservation. Use [`acquire`](Self::acquire)
/// to hold a grant across a write, or [`poll_turn`](Self::poll_turn) when
/// implementing a future by hand. Drop passes an outstanding grant on.
///
/// As for [`Wait`], the projection must keep selecting the same logical
/// queue and the reservation must be dropped outside the borrow. Failure
/// to detach a still-linked reservation on drop aborts the process.
#[must_use = "dropping a reservation abandons its place or passes its turn"]
pub struct Turn<S: SharedState>(Registration<S, TurnQueue>);

impl<S: SharedState> fmt::Debug for Turn<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.node.fmt_registration("Turn", f)
    }
}

impl<S: SharedState> Turn<S> {
    /// Selects a turn queue inside the shared state.
    pub const fn new(shared: S, queue: fn(&mut S::State) -> &mut TurnQueue) -> Self {
        Self(Registration::new(shared, queue))
    }

    /// Waits for a guard that holds the turn through the end of a message.
    /// Returns `None` if closed or released. Dropping the future cancels it.
    pub fn acquire(self: Pin<&mut Self>) -> Acquire<'_, S> {
        Acquire(Some(self))
    }

    /// Polls a reservation directly. On `Ready(true)` the reservation owns
    /// the turn until completion, abandonment, closure or drop. A closed
    /// queue or a released reservation returns `Ready(false)`.
    pub fn poll_turn(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
        self.0.poll(cx, |_| true)
    }

    /// Releases a completed turn and schedules the next writer.
    pub fn finish(self: Pin<&mut Self>) {
        self.0.cancel();
    }

    /// Cancels a pending or granted turn, passing on any grant.
    pub fn abandon(self: Pin<&mut Self>) {
        self.0.cancel();
    }
}

/// A cancellable wait for a writer grant. Cancellation also passes on a
/// grant selected after the last pending poll.
#[must_use = "dropping the future abandons the reservation"]
pub struct Acquire<'a, S: SharedState>(Option<Pin<&'a mut Turn<S>>>);

impl<S: SharedState> fmt::Debug for Acquire<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Acquire").field(&self.0).finish()
    }
}

impl<'a, S: SharedState> Future for Acquire<'a, S> {
    type Output = Option<Granted<'a, S>>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(turn) = self.0.as_mut() else {
            return Poll::Ready(None);
        };
        let granted = core::task::ready!(turn.as_mut().poll_turn(cx));
        let turn = self.0.take();
        Poll::Ready(if granted { turn.map(Granted) } else { None })
    }
}

impl<S: SharedState> Drop for Acquire<'_, S> {
    fn drop(&mut self) {
        if let Some(turn) = self.0.take() {
            turn.abandon();
        }
    }
}

/// Holds the writer turn for one message. Drop abandons it, scheduling
/// the next writer just like explicit completion.
#[must_use = "keep the grant until the message boundary"]
pub struct Granted<'a, S: SharedState>(Pin<&'a mut Turn<S>>);

impl<S: SharedState> fmt::Debug for Granted<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Granted").field(&self.0).finish()
    }
}

impl<S: SharedState> Granted<'_, S> {
    /// Ends the message and passes the turn on.
    pub fn finish(self) {
        drop(self);
    }

    /// Gives up the grant without completing the message.
    pub fn abandon(self) {
        drop(self);
    }
}

impl<S: SharedState> Drop for Granted<'_, S> {
    fn drop(&mut self) {
        self.0.as_mut().abandon();
    }
}

#[cfg(all(test, feature = "std"))]
#[test]
fn every_waker_vtable_entry_can_take_the_queue_lock() {
    use core::{
        pin::pin,
        task::{RawWaker, RawWakerVTable},
    };
    use std::sync::Mutex;
    static QUEUE: Mutex<WaitQueue> = Mutex::new(WaitQueue::new());
    static CALLS: Mutex<alloc::vec::Vec<u8>> = Mutex::new(alloc::vec::Vec::new());
    fn record(id: u8) {
        assert!(QUEUE.try_lock().is_ok());
        CALLS.lock().unwrap().push(id);
    }
    static TABLE: RawWakerVTable = RawWakerVTable::new(
        |data| {
            record(1);
            RawWaker::new(data, &TABLE)
        },
        |_| record(2),
        |_| record(3),
        |_| record(4),
    );
    // SAFETY: Each entry ignores the data pointer, uses only synchronized
    // static state and owns no allocation. Clones have identical validity.
    let task = unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &TABLE)) };
    let cx = &mut Context::from_waker(&task);
    let mut wait = pin!(Wait::new(&QUEUE, |q| q));
    assert!(wait.as_mut().poll(cx).is_pending());
    assert!(wait.as_mut().poll(cx).is_pending());
    transact(&QUEUE, |q, _, wakes| q.wake_all(wakes));
    drop(task);
    assert_eq!(*CALLS.lock().unwrap(), [1, 1, 4, 2, 4]);
}
