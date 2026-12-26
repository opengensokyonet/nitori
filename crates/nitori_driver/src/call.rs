//! Calls lent at nodes: their kinds, their family, and the composition
//! that proves every call of a structure once.
//!
//! A kind of call ([`CallKind`]) is the struct a `#[call]` function of
//! `nitori_call` generates: it gives the call's needs, its operation and
//! how a new node's call starts from what the node was added with. The
//! function is generic over its family, `W: CallFamily<C = Kind>`; each
//! loan gives it a view of its needs, which it reaches with
//! [`LoanNeeds::needs`] inside `host.with(…)`. Between polls a call keeps
//! only its own state; when it no longer needs to run, it returns, and the
//! driver drops it.
//!
//! A call can [request synchronous work](CallWork::work) at a suspension.
//! The driver runs the [composition's service](CallService) or the
//! [responder](Respond) supplied for this poll, then resumes the same call
//! before releasing its view.
//!
//! The family is [`Lent<Q, K, C, KP>`](Lent): the composition `Q`, the
//! node kind `K`, the kind of call `C` and the position `KP` of its
//! needs. Only the lender names it; the call's code names no position,
//! and writes what it asks of the composition as a bound of `Q` in its
//! family bound (`W: CallFamily<C = Receive, Q: DispatchesFrames>`).
//!
//! A composition ([`Composition`], written with
//! [`composition!`](crate::composition!)) names a root kind, a list of
//! parts, a clock and a priority. The calls come from the parts' shares
//! (the `Calls` of a [`Share`](crate::structure::Share)), kind by kind; every
//! call, every component's operations, every kind's build and the
//! driver's reaction points are proved once, where it is written, into
//! the opaque [`Composition::Pack`], through which the driver lends them.
//!
//! A call whose plan borrows a single component of the root:
//!
//! ```
//! #![feature(impl_trait_in_assoc_type)]
//! use core::{future::Future, pin::Pin, task::{Context, Waker}};
//! use nitori_call::{LentAccess, call};
//! use nitori_driver::{
//!     __private::calls::StillClock,
//!     call::{CallFamily, CallKind, Composition, Declared, LoanNeeds},
//!     component::{ArgsOf, Build, Component, Part, PartList},
//!     composition, export_needs,
//!     driver::{Driver, ViewField},
//!     id::Numbered,
//!     need::{Mut, Pos, View},
//!     nitori_hetero::{List, list, list::List0},
//!     part,
//!     structure::{KeyAddress, NodeKind},
//! };
//!
//! #[derive(Numbered)]
//! struct Root;
//! impl NodeKind for Root {
//!     type Children = List0;
//! }
//! #[derive(Numbered)]
//! struct Total(u32);
//! #[export_needs]
//! impl<L: PartList<L>> Build<Counter, L, Root> for Total {
//!     fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
//!         Self(0)
//!     }
//! }
//! #[export_needs]
//! impl<L: PartList<L>> Component<Counter, L, Root> for Total {}
//!
//! #[export_needs]
//! impl<Q: Composition> CallKind<Q, Root> for Counting {
//!     type Needs = Mut<Total>;
//!     type Plan = Declared<Self>;
//!     type Op = Self;
//!     fn start(_: &mut ()) -> Self {
//!         Counting::new()
//!     }
//! }
//!
//! #[call]
//! async fn counting<W: CallFamily<C = Counting, K = Root>>(
//!     host: &mut impl LentAccess<Family = W>,
//! ) {
//!     host.with(|mut loan| loan.needs().0 += 1);
//! }
//!
//! #[derive(Numbered)]
//! struct Counter;
//! part! {
//!     impl<L> Part<L> for Counter {
//!         type Args = ();
//!         components [Root: [Total]];
//!         calls [Root: [Counting]];
//!     }
//! }
//!
//! struct Q;
//! composition! {
//!     impl for Q: Root, StillClock, u8;
//!     parts [Counter];
//!     views { RootView for Root; }
//! }
//!
//! let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
//! let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop()));
//! let total = driver.operate(&KeyAddress::here(), |view| ViewField::<Total>::field(&view).0);
//! assert_eq!(total, Ok(Some(1)));
//! ```

mod composition;
mod host;
mod index;
mod kind;
mod kinds;
mod lending;
mod pack;
pub(crate) use pack::kind_ops::Sealed as KindOpsInternal;
mod prove;
mod service;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod walk;

#[cfg(test)]
pub(crate) use composition::take_requests;
pub use composition::{
    ClockOf, Composition, ContextOf, KindsOf, PartsOf, PriorityOf, RootMut, RootNode, RootOf,
};
pub(crate) use composition::{context, request_lists, set_now, swap_wakes, take_wakes};
pub use host::Settle;
pub(crate) use host::{CallHost, HostedCall, Settles};
pub use kind::{
    CallFamily, CallKind, CallView, Lent, Loan, LoanExchange, LoanHost, LoanNeeds, RunsOn,
};
pub use kinds::OtherKind;
pub use lending::Declared;
pub(crate) use lending::LendCall;
#[doc(hidden)]
pub use lending::{BindLoan, EmptyLoan, NoNeeds, bind_empty_loan};
#[doc(hidden)]
pub use prove::CallPosition;
pub use prove::{BuildAt, ProveHandler};
pub(crate) use service::CompositionResponder;
pub use service::{CallService, CallWork, NoService, NoWork, Respond, ServiceWork};
#[cfg(test)]
pub(crate) use walk::{build, end, node_ending, node_started, poll_call, start_calls, wake};
// The submodules name one another's items through here.
use self::__pack::*;

/// The items of the pack at a position of the structure, for the driver.
pub(crate) mod pack_at {
    pub(crate) use super::index::{IxDesc, IxEndReason, IxFk, IxOps, IxStart, RowsOf, ix_table};
}

/// What a composition proves and packs, kind by kind: the items its proof
/// and the driver's lending go through, which
/// [`composition!`](crate::composition!) names. Not for use otherwise.
#[doc(hidden)]
pub mod __pack {
    pub use super::pack::{
        EmptyTable, HandleRequests, ListPack, PackTables, handle_kind_request, pack_tables,
    };
    pub use super::{
        composition::new_root_data,
        index::PackIndex,
        kinds::{
            AllKinds, AnyIs, Comp, FindAt, FindInKids, FindKind, HasKind, InPart, KidKinds,
            KindsOnce, ListRest, Or, PartsCalls, PartsComps, QueueOrder, RequestAt, RequestListAt,
            RequestQueues, RequestStorage, RootRequestStorage, ViewsInPreorder,
        },
        pack::{
            CallList, CompList, Desc, KindDesc, KindList, KindOps, KindVisit, NewAt, NewAtOf,
            NoKind, NoKindPos, PackList, PackRows, SlotPoll, TableOf,
        },
        prove::{
            FewCalls, Fits, KindPositions, ProveChildren, RootBuild, check_composition,
            prove_declared_kind,
        },
    };
    pub use crate::driver::{Core, context::RequestList};
}
