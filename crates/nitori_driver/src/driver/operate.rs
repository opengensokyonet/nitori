//! What is done to the driver from outside every call: a lending at a node
//! by its key address, and ending the tree.
use super::{Core, Driver, Phase};
use core::any::type_name;

use crate::{
    call::{Composition, ContextOf, PartsOf, RootMut, RootOf},
    structure::{KeyAddress, NodeKind, NodeRead, resolve_ident, resolve_node},
};

/// Why the driver did not lend.
#[derive(Debug, snafu::Snafu, PartialEq, Eq, Clone, Copy)]
#[snafu(module)]
pub enum OperateError {
    /// The root ended: the driver is done.
    #[snafu(display("the driver is done: its root ended"))]
    Ended,
    /// A callback, call, or plan panicked through an entry to this driver.
    #[snafu(display("an operation or a call panicked in the driver before"))]
    Panicked,
}

/// A composition's view of a node, generated alongside its layout.
#[doc(hidden)]
pub trait OperationView<K: NodeKind>: Composition {
    /// The node's data and the handles available during an operation.
    type View<'a>;

    /// Borrows the view for the selected node. Only a missing node gives `None`.
    fn view<'a>(
        root: RootMut<'a, Self>,
        at: &KeyAddress<RootOf<Self>, K>,
        context: &'a mut ContextOf<Self>,
    ) -> Option<Self::View<'a>>;
}

/// Checks the result of a plan invoked at a typed node address.
#[doc(hidden)]
#[inline]
pub fn checked_plan_result<Q: Composition, K: NodeKind, Plan, R>(
    root: &impl NodeRead<RootOf<Q>, PartsOf<Q>>,
    at: &KeyAddress<RootOf<Q>, K>,
    result: Option<R>,
    operation: &'static str,
) -> Option<R> {
    if result.is_none() && resolve_node(root, at.route()).is_some() {
        missing_live_plan::<K, Plan>(operation);
    }
    result
}

/// Checks a plan within a loan that already selected a live anchor.
#[doc(hidden)]
#[inline]
pub fn expect_live_plan<K: NodeKind, Plan, R>(result: Option<R>, operation: &'static str) -> R {
    result.unwrap_or_else(|| missing_live_plan::<K, Plan>(operation))
}

#[cold]
#[inline(never)]
pub(crate) fn missing_live_plan<K: NodeKind, Plan>(operation: &str) -> ! {
    panic!(
        "{operation} plan `{}` for kind `{}` returned None although its anchor is live",
        type_name::<Plan>(),
        type_name::<K>(),
    )
}

impl<Q: Composition> Driver<Q> {
    /// Borrows a node's complete view for an operation.
    ///
    /// The closure can borrow fields of the node and its ancestors together.
    /// Requests and wakes are applied after it returns. The driver wakes its
    /// outer waker if the operation ends a node or leaves work ready.
    ///
    /// Returns `Ok(None)` when there is no live node at `at`, or
    /// [`OperateError::Ended`] when the root has ended.
    /// [`OperateError::Panicked`] means a previous driver entry unwound.
    ///
    /// # Panics
    ///
    /// A panic in the closure or in the work it starts unwinds through this
    /// entry, wakes the outer waker registered on the last poll, and leaves
    /// the driver unable to run further operations. So does one in dropping
    /// what ended in the entry before and was not
    /// [taken](Driver::take_ended), which comes before the closure and also
    /// when no node is at `at`. A second panic in dropping it aborts the
    /// process.
    pub fn operate<K: NodeKind, O>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(<Q as OperationView<K>>::View<'a>) -> O,
    ) -> Result<Option<O>, OperateError>
    where
        Q: OperationView<K>,
    {
        self.operate_at(at, |core| {
            core.read_clock();
            let Core { root, cx, .. } = core;
            let view = Q::view(root.view_root_mut(), at, cx)
                .unwrap_or_else(|| missing_live_plan::<K, Q>("operation view"));
            f(view)
        })
    }

    pub(super) fn operate_at<K: NodeKind, O>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl FnOnce(&mut Core<Q>) -> O,
    ) -> Result<Option<O>, OperateError> {
        if self.enter().is_none() {
            return Err(match self.phase {
                Phase::Ended(_) => OperateError::Ended,
                Phase::Live(_) | Phase::Panicked => OperateError::Panicked,
            });
        }
        let mut entry = OperateEntry {
            driver: self,
            armed: true,
        };
        entry.driver.drop_untaken();
        let Phase::Live(core) = &mut entry.driver.phase else {
            unreachable!("enter succeeded on a live driver");
        };
        let found =
            resolve_ident(&core.root, at.route()).filter(|&ident| core.nodes.has_ident(ident));
        let out = found.map(|_| f(core));
        core.after_lend();
        // A poll follows an operation that ended a node: a drop may be what
        // wakes another call, and it drops what nobody takes.
        let outer = if core.root_ended || core.tables.has_ended() || !core.ready.is_empty() {
            core.outer.clone()
        } else {
            None
        };
        entry.armed = false;
        entry.driver.leave();
        if let Some(outer) = outer {
            outer.waker.wake_by_ref();
        }
        Ok(out)
    }

    /// Ends the tree as dropping the driver does, for
    /// [`EndCause::Dropped`](crate::component::EndCause::Dropped), but keeps
    /// the nodes: [`take_ended`](Driver::take_ended) gives them, and with
    /// them those that ended before and were not taken. It is for a caller
    /// that gives the driver up while it holds something that the drops of
    /// the components and calls may need.
    ///
    /// The driver is done afterwards: polls are ready, and operations give
    /// [`OperateError::Ended`]. The outer waker registered on the last poll
    /// is woken. Does nothing when the root ended before, or when a previous
    /// entry panicked: a tree that panicked is dropped without ending it.
    ///
    /// # Panics
    ///
    /// A panic in what runs as the nodes end unwinds through this entry,
    /// wakes the outer waker, and leaves the driver as after any panic in
    /// an entry.
    pub fn end(&mut self) {
        match &mut self.phase {
            Phase::Live(core) if !core.running => core.running = true,
            Phase::Live(_) | Phase::Ended(_) | Phase::Panicked => return,
        }
        let mut entry = OperateEntry {
            driver: self,
            armed: true,
        };
        let Phase::Live(core) = &mut entry.driver.phase else {
            unreachable!("matched a live driver just above");
        };
        core.end_dropped();
        let outer = core.outer.clone();
        entry.armed = false;
        entry.driver.leave();
        if let Some(outer) = outer {
            outer.waker.wake_by_ref();
        }
    }
}

struct OperateEntry<'a, Q: Composition> {
    driver: &'a mut Driver<Q>,
    armed: bool,
}

impl<Q: Composition> Drop for OperateEntry<'_, Q> {
    fn drop(&mut self) {
        if self.armed
            && let Phase::Live(core) = &mut self.driver.phase
        {
            // Keep `core.running = true` so the next entry drops the tree. The
            // outer waker stays with it: its drop may borrow what holds the
            // driver, as those of the components may.
            if let Some(outer) = &core.outer {
                outer.waker.wake_by_ref();
            }
        }
    }
}

/// The way down to the kind `K` of `Q`'s structure.
pub(super) type IlOf<Q, K> = <crate::call::__pack::Desc<K> as crate::call::__pack::KindDesc<Q>>::Il;
