//! The nodes that ended and are not dropped yet: kept through the entry
//! they ended in, then taken by the caller, or dropped as the next entry
//! begins.
use alloc::{boxed::Box, collections::VecDeque};
use core::fmt;

use super::{Core, Driver, Phase, Tables, visit::DropEnded};
use crate::call::{
    __pack::{KindVisit, PackList},
    Composition, KindsOf,
};

/// The table of every kind, and the order in which the ended nodes in
/// them ended.
pub(crate) struct NodeTables<Q: Composition> {
    pub(crate) kinds: Tables<Q>,
    /// The kind of each ended node the tables keep, in the order they
    /// ended.
    ended: VecDeque<usize>,
}
impl<Q: Composition> NodeTables<Q> {
    /// Every table, empty.
    pub(super) fn new() -> Self {
        Self {
            kinds: <Q::Pack as PackList<Q, KindsOf<Q>>>::tables(),
            ended: VecDeque::new(),
        }
    }

    /// Run `v`, which moves a node of the kind `kind` to the ended ones.
    pub(super) fn end_node<V: KindVisit<Q>>(&mut self, kind: usize, v: V) -> Option<V::Out> {
        self.ended.push_back(kind);
        <Q::Pack as PackList<Q, KindsOf<Q>>>::visit(&mut self.kinds, kind, v)
    }

    /// Drop the ended nodes, in the order they ended, also when one of the
    /// drops panics.
    fn drop_ended(&mut self) {
        /// Drops the nodes that a panic leaves.
        struct Rest<'a, Q: Composition>(&'a mut NodeTables<Q>);
        impl<Q: Composition> Drop for Rest<'_, Q> {
            fn drop(&mut self) {
                while self.0.drop_first() {}
            }
        }
        let rest = Rest(self);
        while rest.0.drop_first() {}
    }

    /// Drop the node that ended first of those kept; `false` when there is
    /// none.
    fn drop_first(&mut self) -> bool {
        let Some(kind) = self.ended.pop_front() else {
            return false;
        };
        <Q::Pack as PackList<Q, KindsOf<Q>>>::visit(&mut self.kinds, kind, DropEnded);
        true
    }

    /// Whether an ended node is kept.
    pub(super) fn has_ended(&self) -> bool {
        !self.ended.is_empty()
    }

    /// The ended nodes alone; `None` when there is none.
    fn take_ended(&mut self) -> Option<Self> {
        self.has_ended().then(|| Self {
            kinds: <Q::Pack as PackList<Q, KindsOf<Q>>>::take_ended(&mut self.kinds),
            ended: core::mem::take(&mut self.ended),
        })
    }
}

/// The nodes that ended in one entry into a driver, with their components
/// and calls, and what the driver itself kept once the root ended. They
/// have ended: nothing is left to do but drop them.
///
/// They are dropped in the order they ended, the calls of each node before
/// its components; what the driver kept is dropped last: the parts'
/// arguments, the clock and the waker of the last poll, for one. When a
/// drop panics, the others still run, in the same order, and a second panic
/// among them aborts the process, as in a collection.
///
/// Calls that returned before their node ended are not in it: each was
/// dropped as it returned, in the entry. So were the keys, the reasons to
/// end and the requests that were handled.
///
/// [`Driver::take_ended`] gives them.
#[must_use = "dropping it runs the drops of the components and calls in it"]
pub struct EndedNodes<Q: Composition> {
    kept: Kept<Q>,
}

/// What ended.
enum Kept<Q: Composition> {
    /// Nodes below the root, which lives on.
    Nodes(Box<NodeTables<Q>>),
    /// The root, the nodes that ended in the same entry, and the driver's
    /// own.
    Tree(Box<Core<Q>>),
}

impl<Q: Composition> EndedNodes<Q> {
    /// A later entry can drop the whole untaken tree. Retire both outer
    /// registrations first if that entry is behind a shared borrow.
    pub(super) fn retire_outer(&mut self, slot: &mut super::OuterWake) {
        if let Kept::Tree(core) = &mut self.kept {
            slot.retire(core);
        }
    }

    /// The tree of `core`, whose root ended.
    pub(super) fn tree(core: Box<Core<Q>>) -> Self {
        Self {
            kept: Kept::Tree(core),
        }
    }
}

impl<Q: Composition> Drop for EndedNodes<Q> {
    fn drop(&mut self) {
        match &mut self.kept {
            Kept::Nodes(tables) => tables.drop_ended(),
            Kept::Tree(core) => core.tables.drop_ended(),
        }
    }
}

impl<Q: Composition> fmt::Debug for EndedNodes<Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (nodes, root) = match &self.kept {
            Kept::Nodes(tables) => (tables.ended.len(), false),
            Kept::Tree(core) => (core.tables.ended.len(), true),
        };
        f.debug_struct("EndedNodes")
            .field("nodes", &nodes)
            .field("root", &root)
            .finish_non_exhaustive()
    }
}

impl<Q: Composition> Driver<Q> {
    /// Takes the nodes that ended in the last entry, for the caller to drop
    /// where their drops may run: after it released a lock the driver is
    /// behind, for one. `None` when none ended, they were taken before, or
    /// the last entry panicked.
    ///
    /// An entry is one [`poll`](core::future::Future::poll),
    /// [`poll_with`](Driver::poll_with), [`operate`](Driver::operate),
    /// [`lend`](Driver::lend), [`lend_authorized`](Driver::lend_authorized),
    /// [`lend_public`](Driver::lend_public), [`end`](Driver::end) or named
    /// operation; [`Driver::new`] counts as one. Nodes not taken are dropped
    /// as the next entry begins, or with the driver; `end` alone keeps them,
    /// with those it ends. An entry that leaves some wakes
    /// the outer waker, so that a poll follows and drops them if nobody
    /// took them. Once the root ended there may be no next entry: a caller
    /// that keeps the driver then takes them, or they stay as long as the
    /// driver does, the waker of the last poll among them.
    ///
    /// The nodes are out of the tree already, their components' `end` has
    /// run and their addresses reach nothing. Only their drops are left,
    /// with what those release.
    pub fn take_ended(&mut self) -> Option<EndedNodes<Q>> {
        match &mut self.phase {
            Phase::Live(core) if !core.running => {
                let tables = core.tables.take_ended()?;
                Some(EndedNodes {
                    kept: Kept::Nodes(Box::new(tables)),
                })
            }
            Phase::Ended(ended) => ended.take(),
            Phase::Live(_) | Phase::Panicked => None,
        }
    }

    /// An entry begins: drop what ended in the one before and was not
    /// taken. A callback with the named operations is one entry, so the
    /// operations in it drop nothing. When a drop panics, the others still
    /// run before the panic leaves the entry.
    #[inline]
    pub(super) fn drop_untaken(&mut self) {
        // Most entries find nothing to drop.
        let any = match &self.phase {
            Phase::Live(core) => core.tables.has_ended(),
            Phase::Ended(ended) => ended.is_some(),
            Phase::Panicked => false,
        };
        if any && !self.in_named_entry {
            self.drop_kept();
        }
    }

    #[cold]
    fn drop_kept(&mut self) {
        match &mut self.phase {
            Phase::Live(core) => core.tables.drop_ended(),
            Phase::Ended(ended) => drop(ended.take()),
            Phase::Panicked => {}
        }
    }
}
