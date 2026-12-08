//! Deferred reaction points: recorded where the state changes, their
//! reactions run by the driver at the end of the step.
use core::{cell::Cell, marker::PhantomData};

use super::{Need, Pos};
use crate::{
    driver::context::{Deferral, DeferredList, DeferredRunnerNumber, PointNumber},
    id::{NumberValue, Numbered},
    react::{Deferred, ReactionPoint},
    structure::NodeIdent,
};

/// Records the [`Deferred`] point `P` at this lend point, or at the node an
/// [`At`](super::At) selects.
///
/// The driver runs the reactions declared for `P` at the end of the step
/// (a poll of a call, a wake of a component, or an external operation),
/// before the requests put in during the step, and before it goes on to
/// another step. They are the reactions a [`Fire`](super::Fire) of an
/// immediate point at the same node would run, in the same order. A point
/// recorded twice at a node before its reactions run keeps its first place
/// and runs once; recorded again after they ran, it runs again. The points
/// run in the order they were first recorded. A node that ended before its
/// turn is passed over.
///
/// The need borrows no data, so it can be taken beside any other need, and
/// several times in one list.
pub struct Defer<P>(PhantomData<fn() -> P>);

impl<P: DeferredPoint> Need for Defer<P> {
    type View<'t, Q: Pos> = Deferring<'t, P>;
}

/// A point that [`Defer`] records: a [`ReactionPoint`] whose `Timing` is
/// [`Deferred`], with the payload `()`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a deferred reaction point",
    note = "`Defer` records a point whose `ReactionPoint::Timing` is `Deferred`; an immediate point is fired with `Fire`"
)]
pub trait DeferredPoint:
    for<'a> ReactionPoint<Payload<'a> = (), Timing = Deferred> + Numbered<Number: NumberValue>
{
}
impl<P> DeferredPoint for P where
    P: for<'a> ReactionPoint<Payload<'a> = (), Timing = Deferred> + Numbered<Number: NumberValue>
{
}

/// What [`Defer`]`<P>` is lent as: the handle that records `P` at its node.
///
/// A handle, copied freely; it holds nothing of the node.
pub struct Deferring<'t, P> {
    /// The driver's list and the composition's runner of the reactions,
    /// or none when no reaction to `P` is declared at the node's kind and
    /// above it.
    target: Option<(&'t Cell<DeferredList>, DeferredRunnerNumber)>,
    node: NodeIdent,
    point: PhantomData<fn() -> P>,
}
impl<P> Clone for Deferring<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<P> Copy for Deferring<'_, P> {}

impl<'t, P: DeferredPoint> Deferring<'t, P> {
    /// The handle for the node `node`, whose reactions to `P` the
    /// composition's runner `runner` runs; `None` when no reaction is
    /// declared.
    pub(crate) fn new(
        list: &'t Cell<DeferredList>,
        node: NodeIdent,
        runner: Option<DeferredRunnerNumber>,
    ) -> Self {
        Self {
            target: runner.map(|runner| (list, runner)),
            node,
            point: PhantomData,
        }
    }

    /// Record `P` at the node: its reactions run at the end of the step,
    /// once however many times it is recorded before they run.
    pub fn defer(&self) {
        let Some((list, runner)) = self.target else {
            return;
        };
        let mut deferred = list.take();
        deferred.record(Deferral {
            point: PointNumber(<P::Number as NumberValue>::VALUE),
            node: self.node,
            runner,
        });
        list.set(deferred);
    }
}
