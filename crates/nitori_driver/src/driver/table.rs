//! What the driver keeps of the nodes of one kind: each node's full key
//! and its calls, by node number; and the nodes that ended, until they
//! are dropped.
use alloc::{
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};

/// The nodes of one kind as the driver keeps them, by node number: their
/// full keys `F` and their calls `S`; and those that ended, with their
/// calls and the parts' shares `D`.
pub struct KindTable<F, S, D> {
    pub(crate) nodes: IndexedEntries<KindEntry<F, S>>,
    /// The nodes that ended and are not dropped yet, in the order they
    /// ended.
    ended: VecDeque<EndedNode<S, D>>,
}
impl<F, S, D> KindTable<F, S, D> {
    /// Keep a node that ended until it is dropped: its calls, and its
    /// shares unless the tree still has them, as it has the root's.
    pub(crate) fn keep_ended(&mut self, calls: S, data: Option<D>) {
        self.ended.push_back(EndedNode {
            _calls: calls,
            _data: data,
        });
    }
    /// Drop the node that ended first of those kept.
    pub(crate) fn drop_ended(&mut self) {
        drop(self.ended.pop_front());
    }
    /// The nodes that ended, moved into a table of their own.
    pub(crate) fn take_ended(&mut self) -> Self {
        Self {
            nodes: IndexedEntries::new(),
            ended: core::mem::take(&mut self.ended),
        }
    }
}
impl<F: Clone, S, D> KindTable<F, S, D> {
    /// The full key of the node under `number`, if this kind keeps it.
    pub(crate) fn clone_key(&self, number: u32) -> Option<F> {
        Some(self.nodes.get(&number)?.fk.clone())
    }
}
impl<F, S, D> Default for KindTable<F, S, D> {
    fn default() -> Self {
        Self {
            nodes: IndexedEntries::new(),
            ended: VecDeque::new(),
        }
    }
}

/// One node of a kind: its full key, and its calls, each in its box until
/// it returns.
pub struct KindEntry<F, S> {
    pub(crate) fk: F,
    pub(crate) calls: S,
}

/// A node that ended, kept only to be dropped: its calls go first.
struct EndedNode<S, D> {
    _calls: S,
    _data: Option<D>,
}

/// Numeric node lookup uses one shared map instantiation. The entries and
/// their calls stay typed and own their storage.
///
/// Every number in `index` names a filled slot, and `free` holds exactly
/// the empty ones; the indexing below relies on it. Slots emptied by
/// `remove` are reused, so the slot vector keeps its high-water length,
/// as the node slots in `Nodes` do.
pub(crate) struct IndexedEntries<T> {
    index: BTreeMap<u32, usize>,
    slots: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T> IndexedEntries<T> {
    fn new() -> Self {
        Self {
            index: BTreeMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
        }
    }

    pub(crate) fn get(&self, number: &u32) -> Option<&T> {
        self.slots[*self.index.get(number)?].as_ref()
    }

    pub(crate) fn get_mut(&mut self, number: &u32) -> Option<&mut T> {
        self.slots[*self.index.get(number)?].as_mut()
    }

    pub(crate) fn insert(&mut self, number: u32, value: T) -> Option<T> {
        use alloc::collections::btree_map::Entry;
        match self.index.entry(number) {
            Entry::Occupied(entry) => self.slots[*entry.get()].replace(value),
            Entry::Vacant(entry) => {
                let slot = match self.free.pop() {
                    Some(slot) => {
                        debug_assert!(self.slots[slot].is_none());
                        self.slots[slot] = Some(value);
                        slot
                    }
                    None => {
                        let slot = self.slots.len();
                        self.slots.push(Some(value));
                        slot
                    }
                };
                entry.insert(slot);
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, number: &u32) -> Option<T> {
        let slot = self.index.remove(number)?;
        let value = self.slots[slot].take();
        debug_assert!(value.is_some());
        self.free.push(slot);
        value
    }
}
