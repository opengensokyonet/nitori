//! Synchronous work performed during a call's loan.

use super::{CallKind, Composition};
use crate::{
    need::{Pos, View},
    structure::NodeKind,
};

/// The operations that calls in `Q` may request while their views are lent.
///
/// Declare `service [MyService]` at the end of the composition, after its
/// optional `budget`. The composition fixes the operations and their view
/// types. A later owner can choose a concrete [responder](Respond) on each
/// [poll](crate::driver::Driver::poll_with).
pub trait CallService<Q: Composition> {
    /// The work returned by [a suspended call](super::CallWork::work).
    ///
    /// For calls with different needs this can be an enum whose variants
    /// each carry a short borrow `&'s mut View<'v, Needs, P>` of the
    /// corresponding view and, if needed, the call’s owned exchange. The position `P` comes from the call's plan.
    type Work<'s, 'v: 's>;

    /// Answer synchronously when the driver is polled as a future.
    /// The same obligations as for [`Respond::answer`] apply.
    fn respond<'s, 'v: 's>(work: Self::Work<'s, 'v>);
}

/// The work a call in `Q` gives its responder for the short borrow `'s`
/// of a view lent for `'v`.
pub type ServiceWork<'s, 'v, Q> = <<Q as Composition>::Service as CallService<Q>>::Work<'s, 'v>;

/// The service for compositions whose calls never request synchronous work.
pub struct NoService;

impl<Q: Composition> CallService<Q> for NoService {
    type Work<'s, 'v: 's> = !;

    fn respond<'s, 'v: 's>(work: Self::Work<'s, 'v>) {
        match work {}
    }
}

/// The owner answering calls during [one poll](crate::driver::Driver::poll_with).
///
/// The driver only borrows the responder. It can hold references to
/// application state and need not have been chosen when the calls started.
pub trait Respond<Q: Composition> {
    /// Write the complete answer, including any failure, before returning.
    /// The driver immediately resumes the same call in the same loan.
    /// Do not wait for a wake, another item or a deferred reaction.
    fn answer<'s, 'v: 's>(&mut self, job: ServiceWork<'s, 'v, Q>);
}

/// How a suspended call offers work at its declared loan position.
///
/// The driver requires this implementation only for the position `P`
/// supplied by the plan for `C`. An implementation can require a specific
/// shape, such as keyed children, and lend its exact view to the service.
/// Set [`CallKind::Work`] to the implementing type.
pub trait CallWork<Q: Composition, K: NodeKind, C: CallKind<Q, K>, P: Pos> {
    /// Inspect the current view and exchange when the call returns `Pending`.
    ///
    /// Return `None` with an empty exchange for an ordinary wait, including
    /// a [settle](super::Loan::settle). If `None` leaves a value in the exchange,
    /// the driver immediately resumes this call in the same loan so it can
    /// take back the unanswered input. No responder runs in that case.
    ///
    /// Return `Some` only when the call suspended for a synchronous answer.
    /// The [responder](super::Respond) must supply that answer before
    /// returning. The driver then polls the same pinned call again with
    /// this view and waker, without running deferred reactions or another
    /// item. The call need not wake itself to receive the answer.
    ///
    /// The exchange starts empty. The call can put an owned input there
    /// before suspending, lend it along with the view and take the reply
    /// when resumed. Empty it before actually waiting. A call that returns
    /// drops any remaining value at the end of the loan.
    ///
    /// The call must reach an ordinary wait or return after finitely many
    /// such exchanges, including unanswered inputs. They share one item
    /// of the driver's poll budget.
    fn work<'s, 'v: 's>(
        _: &'s mut View<'v, C::Needs, P>,
        _: &'s mut Option<C::Exchange>,
    ) -> Option<ServiceWork<'s, 'v, Q>> {
        None
    }
}

/// A call that submits no synchronous work.
pub struct NoWork;

impl<Q: Composition, K: NodeKind, C: CallKind<Q, K>, P: Pos> CallWork<Q, K, C, P> for NoWork {}

pub(crate) struct CompositionResponder;

impl<Q: Composition> Respond<Q> for CompositionResponder {
    fn answer<'s, 'v: 's>(&mut self, job: ServiceWork<'s, 'v, Q>) {
        <Q::Service as CallService<Q>>::respond(job);
    }
}
