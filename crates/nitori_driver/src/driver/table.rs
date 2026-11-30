//! What the driver keeps of the nodes of one kind: each node's full key
//! and its calls, by node number.
use alloc::{collections::BTreeMap, vec::Vec};
use core::marker::PhantomData;

use frunk_core::hlist::HCons;

use super::Tables;
use crate::call::{Composition, ContextOf, RequestListsOf, request_lists};

/// The nodes of one kind as the driver keeps them, by node number: their
/// full keys `F` and their calls `S`.
pub struct KindTable<F, S> {
    pub(crate) nodes: IndexedEntries<KindEntry<F, S>>,
}
impl<F: Clone, S> KindTable<F, S> {
    /// The full key of the node under `number`, if this kind keeps it.
    pub(crate) fn clone_key(&self, number: u32) -> Option<F> {
        Some(self.nodes.get(&number)?.fk.clone())
    }
}
impl<F, S> Default for KindTable<F, S> {
    fn default() -> Self {
        Self {
            nodes: IndexedEntries::new(),
        }
    }
}

/// One node of a kind: its full key, and its calls, each in its box until
/// it returns.
pub struct KindEntry<F, S> {
    pub(crate) fk: F,
    pub(crate) calls: S,
}

/// Reaching the tables `T` of some kinds among the tables of every kind
/// of `Q`.
pub trait TablesAt<Q: Composition, T> {
    /// They.
    fn get(tables: &mut Tables<Q>) -> &mut T;
}
/// Every table.
pub struct AllTables;
impl<Q: Composition> TablesAt<Q, Tables<Q>> for AllTables {
    fn get(tables: &mut Tables<Q>) -> &mut Tables<Q> {
        tables
    }
}
/// The tables after the first, `H`, of those that `A` reaches. Only the
/// first is named, so a walk down the tables does not name the rest again
/// at each step.
pub struct TailTables<A, H>(PhantomData<fn() -> (A, H)>);
impl<Q: Composition, A: TablesAt<Q, HCons<H, T>>, H: 'static, T: 'static> TablesAt<Q, T>
    for TailTables<A, H>
{
    fn get(tables: &mut Tables<Q>) -> &mut T {
        &mut A::get(tables).tail
    }
}

/// Reaching the request lists `T` of some kinds among the request lists
/// of every kind of `Q`, in its context.
pub trait ListsAt<Q: Composition, T> {
    /// They.
    fn get(cx: &mut ContextOf<Q>) -> &mut T;
}
/// Every request list.
pub struct AllLists;
impl<Q: Composition> ListsAt<Q, RequestListsOf<Q>> for AllLists {
    fn get(cx: &mut ContextOf<Q>) -> &mut RequestListsOf<Q> {
        request_lists::<Q>(cx)
    }
}
/// The request lists after the first, `H`, of those that `A` reaches;
/// only the first is named, as in [`TailTables`].
pub struct TailLists<A, H>(PhantomData<fn() -> (A, H)>);
impl<Q: Composition, A: ListsAt<Q, HCons<H, T>>, H: 'static, T: 'static> ListsAt<Q, T>
    for TailLists<A, H>
{
    fn get(cx: &mut ContextOf<Q>) -> &mut T {
        &mut A::get(cx).tail
    }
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
