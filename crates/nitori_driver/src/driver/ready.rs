//! The ready queue: what was woken, ranked by priority, each once.
use alloc::{collections::BTreeMap, vec::Vec};
use core::cmp::Reverse;

/// What is woken: a call of a node, by its place among the node's calls,
/// or a component of a node, by its slot in construction order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Target {
    /// The call at this place.
    Call(u32),
    /// The component at this slot.
    Component(usize),
}

/// One item of the queue: a target at the node kept under a number.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) struct Item {
    pub(crate) node: u32,
    pub(crate) target: Target,
}

/// The items woken and not handled yet, the highest priority first, and
/// among one priority the one queued there first.
///
/// An item woken again before it is handled stays once, at the highest
/// priority it was woken at; raised, it is queued again at the new
/// priority, behind what was queued there before.
pub(crate) struct ReadyQueue<P> {
    order: BTreeMap<(Reverse<P>, u64), Item>,
    items: BTreeMap<Item, (P, u64)>,
    next: u64,
}
impl<P: Ord + Copy> ReadyQueue<P> {
    pub(crate) fn new() -> Self {
        Self {
            order: BTreeMap::new(),
            items: BTreeMap::new(),
            next: 0,
        }
    }
    /// Wake `item` at `p`.
    pub(crate) fn wake(&mut self, item: Item, p: P) {
        if let Some(&(was, seq)) = self.items.get(&item) {
            if was >= p {
                return;
            }
            self.order.remove(&(Reverse(was), seq));
        }
        self.reset_if_empty();
        if self.next == u64::MAX {
            self.renumber();
        }
        let seq = self.next;
        self.next += 1;
        self.order.insert((Reverse(p), seq), item);
        self.items.insert(item, (p, seq));
    }
    /// Keep the order within each priority when starting the sequence over.
    fn renumber(&mut self) {
        let order = core::mem::take(&mut self.order);
        self.next = 0;
        for ((Reverse(p), _), item) in order {
            self.order.insert((Reverse(p), self.next), item);
            self.items.insert(item, (p, self.next));
            self.next += 1;
        }
    }

    fn reset_if_empty(&mut self) {
        if self.order.is_empty() {
            self.next = 0;
        }
    }

    /// The priority of the next item, leaving it in the queue.
    pub(crate) fn next_priority(&self) -> Option<P> {
        self.order.first_key_value().map(|(&(Reverse(p), _), _)| p)
    }

    /// The item to handle next, taken off the queue, with its priority.
    pub(crate) fn pop(&mut self) -> Option<(Item, P)> {
        let ((Reverse(p), _), item) = self.order.pop_first()?;
        self.items.remove(&item);
        self.reset_if_empty();
        Some((item, p))
    }
    /// Whether nothing is queued.
    pub(crate) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    /// Take every item of the node `node` off the queue.
    pub(crate) fn remove_node(&mut self, node: u32) {
        let first = Item {
            node,
            target: Target::Call(0),
        };
        let last = Item {
            node,
            target: Target::Component(usize::MAX),
        };
        // Items sort by node first, then calls before components within a node.
        let gone: Vec<(Item, (P, u64))> = self
            .items
            .range(first..=last)
            .map(|(i, at)| (*i, *at))
            .collect();
        for (item, (p, seq)) in gone {
            self.items.remove(&item);
            self.order.remove(&(Reverse(p), seq));
        }
        self.reset_if_empty();
    }
    /// Take everything off the queue.
    pub(crate) fn clear(&mut self) {
        self.order.clear();
        self.items.clear();
        self.next = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, ReadyQueue, Target};

    #[test]
    fn renumber_preserves_priority_fifo_and_item_lookup() {
        let mut queue = ReadyQueue::new();
        let item = |node| Item {
            node,
            target: Target::Call(0),
        };
        queue.wake(item(1), 1);
        queue.next = u64::MAX - 1;
        queue.wake(item(2), 1);
        queue.wake(item(3), 2);
        queue.wake(item(2), 2);
        queue.wake(item(4), 1);
        queue.remove_node(4);

        assert_eq!(queue.pop(), Some((item(3), 2)));
        assert_eq!(queue.pop(), Some((item(2), 2)));
        assert_eq!(queue.pop(), Some((item(1), 1)));
        assert!(queue.is_empty());
        assert_eq!(queue.next, 0);
    }
}
