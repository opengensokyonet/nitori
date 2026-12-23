//! What the driver does at a node it keeps by number, whichever its kind:
//! poll one of its calls, wake one of its components, end it.
use core::task;

use super::table::KindEntry;
use crate::{
    call::{
        __pack::{CallList, CompList, KindDesc, KindOps, KindVisit, SlotPoll, TableOf},
        CallHost, Composition, ContextOf, PriorityOf, RootNode, RootOf,
    },
    component::EndCause,
    structure::KeyRoute,
};

/// Poll the call at `j` of the node `number`.
pub(super) struct PollCall<'a, 'w, Q: Composition, A> {
    pub(super) responder: &'a mut A,
    pub(super) root: &'a mut RootNode<Q>,
    pub(super) cx: &'a mut ContextOf<Q>,
    pub(super) number: u32,
    pub(super) j: u32,
    pub(super) host: &'a mut CallHost<PriorityOf<Q>>,
    pub(super) wcx: &'a mut task::Context<'w>,
}
impl<Q: Composition, A: crate::call::Respond<Q>> KindVisit<Q> for PollCall<'_, '_, Q, A> {
    type Out = SlotPoll;
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) -> SlotPoll {
        let Some(e) = table.nodes.get_mut(&self.number) else {
            return SlotPoll::NotThere;
        };
        <O::Calls as CallList<Q, D, D::Calls>>::poll_slot(
            self.root,
            &e.fk,
            self.cx,
            &mut e.calls,
            self.j,
            self.host,
            self.wcx,
            self.responder,
        )
    }
}

/// Wake the component at `slot` of the node kept under `number`.
pub(super) struct WakeComponent<'a, Q: Composition> {
    pub(super) root: &'a mut RootNode<Q>,
    pub(super) cx: &'a mut ContextOf<Q>,
    pub(super) number: u32,
    pub(super) slot: usize,
}
impl<Q: Composition> KindVisit<Q> for WakeComponent<'_, Q> {
    type Out = ();
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) {
        let Some(e) = table.nodes.get(&self.number) else {
            return;
        };
        // A waker of a component the node does not have wakes nothing.
        let _ = O::Comps::wake_slot(self.root, &e.fk, self.cx, self.slot);
    }
}

/// The keys of the node kept under `number`.
pub(super) struct KeyRouteOf {
    pub(super) number: u32,
}
impl<Q: Composition> KindVisit<Q> for KeyRouteOf {
    type Out = Option<KeyRoute<RootOf<Q>>>;
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) -> Self::Out {
        let e = table.nodes.get(&self.number)?;
        Some(O::key_route(&e.fk))
    }
}

/// Take the node `number`, whose components ended, out of the tree and
/// keep it with its calls among the ended nodes of its kind.
pub(super) struct TakeOut<'a, Q: Composition> {
    pub(super) root: &'a mut RootNode<Q>,
    pub(super) number: u32,
}
impl<Q: Composition> KindVisit<Q> for TakeOut<'_, Q> {
    type Out = ();
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) {
        let Some(KindEntry { fk, calls }) = table.nodes.remove(&self.number) else {
            return;
        };
        // The root stays: it is the driver's, and goes with it.
        let data = O::remove(self.root, &fk);
        table.keep_ended(calls, data);
    }
}

/// Drop the node that ended first of those its kind keeps.
pub(super) struct DropEnded;
impl<Q: Composition> KindVisit<Q> for DropEnded {
    type Out = ();
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) {
        table.drop_ended();
    }
}

/// Why a node ends, when it is not the one a request ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ending {
    /// A node above it ended.
    Above,
    /// The driver is dropped or told to end.
    Dropped,
}

/// End the node `number`, for `ending`.
pub(super) struct EndNode<'a, Q: Composition> {
    pub(super) root: &'a mut RootNode<Q>,
    pub(super) cx: &'a mut ContextOf<Q>,
    pub(super) number: u32,
    pub(super) ending: Ending,
}
impl<Q: Composition> KindVisit<Q> for EndNode<'_, Q> {
    type Out = Option<KeyRoute<RootOf<Q>>>;
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) -> Self::Out {
        let fk = table.clone_key(self.number)?;
        let cause = match self.ending {
            Ending::Above => EndCause::Above,
            Ending::Dropped => EndCause::Dropped,
        };
        // The node is in the tree: its reaction runs before its
        // components end.
        let _ = O::ending(self.root, &fk, self.cx);
        <O::Comps as CompList<Q, D, D::Comps>>::end_all(self.root, &fk, self.cx, cause);
        let taken = TakeOut {
            root: self.root,
            number: self.number,
        };
        taken.visit::<D, O>(table);
        (self.ending == Ending::Above).then(|| O::key_route(&fk))
    }
}
