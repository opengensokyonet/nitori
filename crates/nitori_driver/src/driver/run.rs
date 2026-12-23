//! A poll of the driver: what was woken, handled by priority, and after
//! each item the requests, the wakes and the calls that settled.
use alloc::sync::Arc;
use core::{
    sync::atomic::Ordering::SeqCst,
    task::{Context, Poll, Waker},
};

use nitori_clock::MonotonicClock;

use super::{
    Core, PollBudget, PollWork,
    nodes::NodeSlot,
    ready::{Item, Target},
    visit::{KeyRouteOf, PollCall, WakeComponent},
    wake::{CallWaker, OuterCell},
};
use crate::call::{
    __pack::{HandleRequests, PackList, RequestQueues, SlotPoll},
    Composition, KindsOf, request_lists, set_now, swap_wakes,
};
#[cfg(test)]
use crate::structure::resolve_ident;

impl<Q: Composition> Core<Q> {
    /// One poll with the outer waker `waker`: process work in priority
    /// order until the queue, the budget or the root is done.
    pub(super) fn poll_round(
        &mut self,
        waker: &Waker,
        responder: &mut impl crate::call::Respond<Q>,
    ) -> Poll<()> {
        match &self.outer {
            Some(outer) if outer.waker.will_wake(waker) => {
                outer.notified.store(false, SeqCst);
            }
            _ => {
                // Re-poll every call so it gets a waker for the new outer waker.
                self.outer = Some(Arc::new(OuterCell::new(waker)));
                for (_, n) in self.nodes.iter_live() {
                    self.shared.mark(&n.head, n.all_calls(), None);
                }
            }
        }
        let outside_priority = self.edit_priority;
        self.poll_work = PollWork::default();
        loop {
            self.take_marks();
            let Some(priority) = self.ready.next_priority() else {
                return Poll::Pending;
            };
            let now = self.clock.now();
            if self.poll_work.items == 0 {
                self.budget.begin(now);
            } else if !self.budget.go_on(priority, now, &self.poll_work) {
                waker.wake_by_ref();
                return Poll::Pending;
            }
            let Some((item, priority)) = self.ready.pop() else {
                return Poll::Pending;
            };
            set_now::<Q>(&mut self.cx, now);
            self.edit_priority = priority;
            self.handle(item, responder);
            self.after_lend();
            self.edit_priority = outside_priority;
            self.poll_work.items = self.poll_work.items.saturating_add(1);
            if self.root_ended {
                return Poll::Ready(());
            }
        }
    }

    /// Read the clock for the lendings that follow.
    pub(super) fn read_clock(&mut self) {
        let now = self.clock.now();
        set_now::<Q>(&mut self.cx, now);
    }

    /// Queue every call marked by its waker since the last time, at the
    /// priority it set.
    fn take_marks(&mut self) {
        let slots = &self.nodes.slots;
        let mut ids = core::mem::take(&mut self.marked);
        self.shared
            .take(|id| slots.get(id).and_then(NodeSlot::head), &mut ids);
        for &id in &ids {
            let Some(head) = self.nodes.slots.get(id).and_then(NodeSlot::head) else {
                continue;
            };
            let bits = head.marks.swap(0, SeqCst);
            // Invariant: a number is less than 2³² (`Nodes::free_number`).
            let number = id as u32;
            let Some(n) = self.nodes.live(number) else {
                continue;
            };
            for (j, host) in n.hosts.iter().enumerate() {
                if bits & (1 << j) != 0 {
                    let item = Item {
                        node: number,
                        // Invariant: at most 64 calls.
                        target: Target::Call(j as u32),
                    };
                    self.ready.wake(item, host.wake_priority());
                }
            }
        }
        self.marked = ids;
    }

    /// The waker of the call `j` of the node `number`, made with the
    /// current outer waker.
    fn call_waker(&mut self, number: u32, j: u32) -> Option<Waker> {
        let outer = self.outer.as_ref()?;
        let n = self.nodes.live_mut(number)?;
        let slot = n.wakers.get_mut(j as usize)?;
        if let Some(cached) = slot
            && Arc::ptr_eq(&cached.outer, outer)
        {
            return Some(Waker::from(cached.clone()));
        }
        let waker = Arc::new(CallWaker {
            shared: self.shared.clone(),
            head: n.head.clone(),
            bit: 1 << j,
            outer: outer.clone(),
        });
        *slot = Some(waker.clone());
        Some(Waker::from(waker))
    }

    /// Handle one item: poll the call, or wake the component.
    fn handle(&mut self, item: Item, responder: &mut impl crate::call::Respond<Q>) {
        let Some(kind) = self.nodes.live(item.node).map(|n| n.kind) else {
            return;
        };
        match item.target {
            Target::Call(j) => {
                let Some(waker) = self.call_waker(item.node, j) else {
                    return;
                };
                let mut wcx = Context::from_waker(&waker);
                let Self {
                    root,
                    cx,
                    tables,
                    nodes,
                    settles,
                    ..
                } = self;
                let Some(host) = nodes
                    .live_mut(item.node)
                    .and_then(|n| n.hosts.get_mut(j as usize))
                else {
                    return;
                };
                let polled = <Q::Pack as PackList<Q, KindsOf<Q>>>::visit(
                    &mut tables.kinds,
                    kind,
                    PollCall {
                        responder,
                        root,
                        cx,
                        number: item.node,
                        j,
                        host,
                        wcx: &mut wcx,
                    },
                );
                if polled == Some(SlotPoll::Pending)
                    && let Some(p) = host.take_settle()
                {
                    settles.push((item, p));
                }
            }
            Target::Component(slot) => {
                let Self {
                    root, cx, tables, ..
                } = self;
                <Q::Pack as PackList<Q, KindsOf<Q>>>::visit(
                    &mut tables.kinds,
                    kind,
                    WakeComponent {
                        root,
                        cx,
                        number: item.node,
                        slot,
                    },
                );
            }
        }
    }

    /// After a lending: the reactions to the deferred points recorded,
    /// in the order they were first recorded; then the requests put in,
    /// in the order they were put in across every kind, each handed to
    /// its kind's handler; then the wakes; again until none of the three
    /// was put in. Then the calls that settled, each at its priority.
    ///
    /// The handler gets a reason for requests that reach no live node.
    /// Requests a handler puts in run after those put in before them.
    ///
    /// The boxes, the order, the deferred points and the wakes keep their
    /// room from one lending to the next.
    pub(super) fn after_lend(&mut self) {
        // RequestBox assigns an order to every request before queuing it.
        if self.cx.order == 0
            && self.cx.wakes.is_empty()
            && self.settles.is_empty()
            && self.cx.deferred.is_empty()
        {
            self.ended_routes.clear();
            return;
        }

        let mut order = core::mem::take(&mut self.order);
        let mut wakes = core::mem::take(&mut self.wakes);
        loop {
            self.run_deferred();
            // What a handler puts in stays in its box until the next
            // round: only what is queued here is handled in this one.
            order.clear();
            request_lists::<Q>(&mut self.cx).enqueue_all(0, &mut order);
            order.sort_unstable();
            let mut any = !order.is_empty();
            for &(_place, kind) in &order {
                self.poll_work.requests = self.poll_work.requests.saturating_add(1);
                #[cfg(test)]
                {
                    let there = request_lists::<Q>(&mut self.cx)
                        .first(kind)
                        .and_then(|(_, route)| resolve_ident(&self.root, route))
                        .is_some_and(|ident| self.nodes.has_ident(ident));
                    self.trace.push((_place, kind, there));
                }
                <Q::Pack as HandleRequests<Q, KindsOf<Q>>>::handle_first(
                    self,
                    kind,
                    |tables| tables,
                    None,
                );
            }
            swap_wakes::<Q>(&mut self.cx, &mut wakes);
            any |= !wakes.is_empty();
            for (waker, p) in wakes.drain(..) {
                let node = waker.node();
                if self
                    .nodes
                    .live(node.number)
                    .is_some_and(|n| n.serial == node.serial)
                {
                    let item = Item {
                        node: node.number,
                        target: Target::Component(waker.slot()),
                    };
                    self.ready.wake(item, p);
                }
            }
            if !any && self.cx.deferred.is_empty() {
                break;
            }
        }
        self.cx.order = 0;
        self.ended_routes.clear();
        self.order = order;
        self.wakes = wakes;
        let mut settles = core::mem::take(&mut self.settles);
        for (item, p) in settles.drain(..) {
            if self.nodes.live(item.node).is_some() {
                self.ready.wake(item, p);
            }
        }
        self.settles = settles;
    }

    /// Run the reactions to every deferred point waiting, and to those
    /// they record, in the order they were first recorded; pass over a
    /// point whose node ended. Forget them all after.
    fn run_deferred(&mut self) {
        while let Some(deferral) = self.cx.deferred.next() {
            let node = deferral.node;
            let Some(kind) = self
                .nodes
                .live(node.number)
                .filter(|n| n.serial == node.serial)
                .map(|n| n.kind)
            else {
                continue;
            };
            let route = <Q::Pack as PackList<Q, KindsOf<Q>>>::visit(
                &mut self.tables.kinds,
                kind,
                KeyRouteOf {
                    number: node.number,
                },
            )
            .flatten();
            // Invariant: a node live in `nodes` with this serial has its
            // kind in the pack and its entry in that kind's table: the
            // driver adds the entry with the slot, and ends the node (entry
            // and slot) within one operation, never across a run of
            // deferred points. Skip it in a release build rather than run
            // reactions at an unknown node.
            debug_assert!(
                route.is_some(),
                "a live node is missing from the table of its kind"
            );
            let Some(route) = route else {
                continue;
            };
            Q::run_deferred(
                deferral.runner,
                self.root.view_root_mut(),
                route,
                &mut self.cx,
            );
        }
        self.cx.deferred.clear();
    }
}
