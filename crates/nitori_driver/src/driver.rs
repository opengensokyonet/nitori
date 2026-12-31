//! The driver: the tree of a composition, its calls and its components,
//! run by priority.
//!
//! [`Driver::new`] builds the root of the tree and starts its calls; the
//! driver is a future ([`Driver::poll`](core::future::Future::poll)) that
//! handles what was woken, the highest priority first, until the root
//! ended. A call's standard waker, the one its `.await`s register, wakes
//! it at the priority it set ([`Loan::set_wake_priority`]); a component's
//! waker ([`ComponentWaker`]) wakes it through [`Wakes`] at the priority
//! given there. An item can make several short loans. After the item,
//! the driver runs the reactions to the deferred points recorded
//! ([`Defer`](crate::need::Defer)), then handles their requests in
//! submission order, then their wakes, then ranks the calls that settled
//! ([`Loan::settle`]), and takes the highest item again.
//!
//! Dropping the driver ends every node, the nodes below before the node
//! above, for [`EndCause::Dropped`]; [`Driver::end`] does so without
//! dropping them. A panic unwinding through any driver
//! entry, including an external operation's closure, stops the driver.
//! The next poll is ready, and dropping the driver drops the tree without
//! ending its components.
//!
//! [`Loan::set_wake_priority`]: crate::call::Loan::set_wake_priority
//! [`Loan::settle`]: crate::call::Loan::settle
//! [`ComponentWaker`]: crate::need::ComponentWaker
//! [`Wakes`]: crate::need::Wakes
//! [`EndCause::Dropped`]: crate::component::EndCause::Dropped
use alloc::{sync::Arc, vec::Vec};
use core::{
    future::Future,
    pin::Pin,
    sync::atomic::Ordering::SeqCst,
    task::{Context, Poll, Waker},
};

use crate::clock::ClockSlot;

use crate::{
    call::{ClockOf, Composition, ContextOf, PartsOf, PriorityOf, RootNode, RootOf, context},
    component::ArgsOf,
    structure::{KeyRoute, NodeKind},
};

mod add;
/// The atomics of [`wake`], in one place for the loom models of
/// `verification/driver-wake-loom` to give their own.
mod atomic {
    pub(super) use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, fence};

    pub(super) use futures_util::task::AtomicWaker;
}
mod budget;
mod construction_plan;
pub(crate) mod context;
mod edit;
mod end;
mod ended;
pub(crate) mod external;
mod named_operation;
mod nodes;
mod operate;
pub(crate) mod operation_capability;
mod operation_path;
mod operation_view;
mod outer;
mod place;
mod ready;
#[doc(hidden)]
pub mod route_walk;
mod run;
mod scoped_plan;
mod table;
mod visit;
mod wake;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::core as test_core;

pub(crate) use add::AddRefused;
pub use budget::{ItemLimit, PollBudget, PollWork};
#[doc(hidden)]
pub use construction_plan::{BuildChild, BuildRoot};
#[doc(hidden)]
pub use context::DeferredRunnerNumber;
pub use edit::{
    AddChildError, Edit, EditPos, HandlerFor, HandlerPos, NoChildError, ReplaceChildError,
};
#[doc(hidden)]
pub use edit::{
    ChildEditAt, ChildOps, ChildOpsList, ChildPos, FkAppend, FkStep, HandlerAt, NoChildEdit,
    NoChildOps, NthChildOps,
};
pub use ended::EndedNodes;
pub use external::{
    AuthorizeToken, AuthorizedCapability, AuthorizedNeed, AuthorizedProof, ExternalAuthority, Lend,
    Lent, PublicNeed,
};
pub use named_operation::OperationSet;
#[doc(hidden)]
pub use named_operation::{GeneratedProjection, Projection, ScopedOperation, ScopedProjection};
/// Compiles the branch views used by generated borrowing plans.
///
/// A branch cannot borrow the same field mutably and shared at once.
///
/// ```compile_fail
/// # use nitori_driver::driver::compile_loans;
/// struct LinkView<'a> { core: &'a mut u32 }
/// compile_loans! {
///     LinkLoan [LinkView<'a>] {
///         wake LinkWake { mut core: u32, ref core as input: u32 }
///     }
/// }
/// ```
///
/// A branch can borrow distinct fields together.
///
/// ```
/// # use nitori_driver::driver::compile_loans;
/// struct LinkView<'a> {
///     core: &'a mut u32,
///     planner: &'a u32,
///     connection: &'a u32,
/// }
/// compile_loans! {
///     LinkLoan [LinkView<'a>] {
///         wake LinkWake { mut core: u32, ref planner: u32, ref connection: u32 }
///     }
/// }
/// let mut core = 0;
/// let mut loan = LinkLoan::from_view(LinkView { core: &mut core, planner: &2, connection: &3 });
/// let wake = loan.wake();
/// *wake.core = *wake.planner + *wake.connection;
/// assert_eq!(core, 5);
/// ```
///
/// A local loan can name only fields supplied by its view.
///
/// ```compile_fail,E0609
/// use nitori_driver::driver::compile_loans;
/// struct RootView<'a> { own: &'a mut u8 }
/// compile_loans! {
///     Loan [RootView<'a>] { read Fields { ref child: u8 } }
/// }
/// ```
///
/// A declared field's type is checked against the structure's field type.
///
/// ```compile_fail,E0308
/// use nitori_driver::driver::compile_loans;
/// struct RootView<'a> { own: &'a mut u8 }
/// compile_loans! {
///     Loan [RootView<'a>] { read Fields { ref own: u16 } }
/// }
/// ```
///
/// A loan's branches reborrow in sequence. A branch must be released
/// before the same field can be lent to a second branch.
///
/// ```compile_fail,E0499
/// use nitori_driver::driver::compile_loans;
/// struct RootView<'a> { own: &'a mut u8 }
/// compile_loans! {
///     Loan [RootView<'a>] {
///         first First { mut own: u8 }
///         second Second { mut own: u8 }
///     }
/// }
/// let mut own = 0;
/// let mut loan = Loan::from_view(RootView { own: &mut own });
/// let first = loan.first();
/// let second = loan.second();
/// *first.own += *second.own;
/// ```
///
/// A key needs to implement `Copy` for a branch to receive it with `copy`.
///
/// ```compile_fail,E0507
/// use nitori_driver::driver::compile_loans;
/// struct LinkView { key: String }
/// compile_loans! {
///     LinkLoan [LinkView] { read KeyFields { copy key: String } }
/// }
/// ```
#[doc(hidden)]
pub use nitori_driver_macros::compile_loans;
pub use operate::OperateError;
pub(crate) use operate::missing_live_plan;
#[doc(hidden)]
pub use operate::{OperationView, checked_plan_result, expect_live_plan};
#[doc(hidden)]
pub use operation_capability::{
    LifecyclePoint, RunLifecycle, check_lifecycle, check_reaction_order, check_reactions,
};
pub use operation_capability::{ShortCapability, ShortContribution};
#[doc(hidden)]
pub use operation_path::{
    ChildKeyStep, OperationContext, OperationStep, child_address, child_key_step,
    child_storage_ref, deferred_anchor, deferring, kind_operation_context, operation_context,
    operation_step,
};
pub use operation_view::ViewField;
#[doc(hidden)]
pub use operation_view::{
    DistinctViewFields, FirstPartRow, RootContext, SelectViewFields, ViewFieldIndex, ViewFieldSlot,
    ViewFieldSlots, WakerSource, root_context, waker_source,
};
pub use outer::{DeferredDriver, OuterWake};
#[doc(hidden)]
pub use place::FkPlace;
#[doc(hidden)]
pub use table::{KindEntry, KindTable};
#[cfg(test)]
pub(crate) use wake::NodeHead;
pub(crate) use wake::{CallWaker, SettleSlot};

use ended::NodeTables;
use nodes::Nodes;
use outer::{Outer, PollOuter};
use ready::ReadyQueue;
use wake::Shared;

/// What the driver of a composition `Q` keeps tables of: what was proved
/// of every kind.
pub(crate) type Tables<Q> = <Q as Composition>::Tables;

/// The driver of a tree of the composition `Q`: a future that runs its
/// calls and components by priority until the root ends. Returning from
/// every call leaves the root alive. To end the tree, send an ending
/// request to the root, or call [`end`](Driver::end) from outside.
///
/// If a driver entry unwinds, no component operations run afterwards.
/// This includes a panic in the caller's closure of [`operate`](Driver::operate),
/// [`lend`](Driver::lend), [`lend_authorized`](Driver::lend_authorized),
/// [`lend_public`](Driver::lend_public), or [`with_named_operations`](Driver::with_named_operations). When
/// an external operation unwinds, the driver also wakes the outer waker
/// registered by the last poll. If the panic is caught, the driver is ready
/// on its next poll and further operations return [`OperateError::Panicked`].
/// Dropping it ends nothing.
///
/// The nodes that end in an entry are dropped after it, with their
/// components and calls: by the caller that takes them with
/// [`take_ended`](Driver::take_ended), or as the next entry begins.
#[must_use = "poll the driver to run its tree, dropping it ends all live nodes"]
pub struct Driver<Q: Composition> {
    phase: Phase<Q>,
    /// A callback runs with the named operations: they are one entry.
    in_named_entry: bool,
}
// The driver pins nothing of its own: every call is in a box of its own.
impl<Q: Composition> Unpin for Driver<Q> {}

/// Where a driver is.
enum Phase<Q: Composition> {
    /// The tree is there.
    Live(alloc::boxed::Box<Core<Q>>),
    /// The root ended, or the driver was dropped: what is left to drop,
    /// until it is taken or the next entry begins.
    Ended(Option<EndedNodes<Q>>),
    /// An entry unwound. The tree was dropped without ending it.
    Panicked,
}

/// What a live driver keeps.
#[doc(hidden)]
pub struct Core<Q: Composition> {
    /// An entry runs: still set at the next entry, an operation or a call
    /// panicked through the last one.
    pub(crate) running: bool,
    /// The root ended: the driver is done.
    pub(crate) root_ended: bool,
    pub(crate) root: RootNode<Q>,
    /// The context every lending takes, kept for the driver's life.
    pub(crate) cx: ContextOf<Q>,
    /// The clock the driver reads before each lending.
    pub(crate) clock: ClockOf<Q>,
    /// What every new node's components are built with.
    pub(crate) args: ArgsOf<PartsOf<Q>>,
    pub(crate) tables: NodeTables<Q>,
    pub(crate) nodes: Nodes<PriorityOf<Q>>,
    pub(crate) ready: ReadyQueue<PriorityOf<Q>>,
    /// The priority inherited by edits in the current batch.
    pub(crate) edit_priority: PriorityOf<Q>,
    pub(crate) budget: Q::Budget,
    pub(crate) poll_work: PollWork,
    /// Key addresses at which nodes ended during the current batch.
    pub(crate) ended_routes: Vec<KeyRoute<RootOf<Q>>>,
    /// The requests queued after a lending, each with its place in the
    /// order and its kind; kept for its room.
    pub(crate) order: Vec<(u64, usize)>,
    /// The wakes taken after a lending; kept for its room.
    pub(crate) wakes: Vec<(crate::need::ComponentWaker, PriorityOf<Q>)>,
    /// The nodes whose calls were marked, taken before each item; kept
    /// for its room.
    pub(crate) marked: Vec<usize>,
    pub(crate) shared: Arc<Shared>,
    /// The waker of the last poll. What is left to do by an operation, an
    /// end or a panic wakes it, whether or not a call has since; the calls
    /// wake the one in `shared`.
    outer: Option<Outer>,
    /// The requests handled: each one's place in the order, its kind, and
    /// whether its node was there.
    #[cfg(test)]
    pub(crate) trace: Vec<(u64, usize, bool)>,
}

impl<Q: Composition> Driver<Q> {
    /// A driver of a new tree: its root built from `start` and the
    /// arguments `args` of the parts, which every node is built with, and
    /// read on `clock`. Every call of the root is woken at `p` first.
    /// The root's [`NodeStarted`](crate::react::NodeStarted) reactions run
    /// during construction. They can cause the root to end before the
    /// first poll.
    pub fn new(
        clock: ClockOf<Q>,
        mut start: <RootOf<Q> as NodeKind>::Start,
        args: ArgsOf<PartsOf<Q>>,
        p: PriorityOf<Q>,
    ) -> Self {
        let now = clock.read();
        let root = Q::root(&mut start, &args);
        let mut core = alloc::boxed::Box::new(Core {
            running: true,
            root_ended: false,
            root,
            cx: context::<Q>(clock.clone(), now),
            clock,
            args,
            tables: NodeTables::new(),
            nodes: Nodes::new(),
            ready: ReadyQueue::new(),
            edit_priority: p,
            budget: Q::Budget::default(),
            poll_work: PollWork::default(),
            ended_routes: Vec::new(),
            order: Vec::new(),
            wakes: Vec::new(),
            marked: Vec::new(),
            shared: Arc::new(Shared::default()),
            outer: None,
            #[cfg(test)]
            trace: Vec::new(),
        });
        core.add_root(start, p);
        core.after_lend();
        let mut driver = Self {
            phase: Phase::Live(core),
            in_named_entry: false,
        };
        // The root may have ended in what its start put in: the driver is
        // done then.
        driver.leave();
        driver
    }

    pub(crate) fn entry_status(&self) -> Result<(), OperateError> {
        match &self.phase {
            Phase::Live(core) if !core.running => Ok(()),
            Phase::Ended(_) => Err(OperateError::Ended),
            Phase::Live(_) | Phase::Panicked => Err(OperateError::Panicked),
        }
    }

    // A host transaction can unwind outside an individual driver entry.
    // The host already holds the outer registration for this transaction.
    pub(crate) fn abort_host_entry(&mut self) {
        if let Phase::Live(core) = &mut self.phase {
            core.shared.closed.store(true, SeqCst);
            // A driver entry already armed its own unwind notification.
            if !core.running {
                core.running = true;
                if let Some(outer) = &core.outer {
                    outer.on_unwind();
                }
            }
        }
    }

    /// The live core, for an entry: `None` once the driver is done, or
    /// when the last entry panicked, which the driver then records.
    ///
    /// An entry that gets the core drops what was not taken
    /// ([`drop_untaken`](Self::drop_untaken)) once it is ready for a panic
    /// there.
    fn enter(&mut self) -> Option<&mut Core<Q>> {
        self.drop_panicked();
        let Phase::Live(core) = &mut self.phase else {
            self.drop_untaken();
            return None;
        };
        core.running = true;
        Some(core)
    }

    /// An entry begins: if the last one panicked, record that and drop the
    /// tree as it is, with what ended in it.
    fn drop_panicked(&mut self) {
        if let Phase::Live(core) = &mut self.phase
            && core.running
        {
            core.shared.closed.store(true, SeqCst);
            self.phase = Phase::Panicked;
        }
    }

    /// Leave an entry: done when the root ended.
    fn leave(&mut self) {
        let Phase::Live(core) = &mut self.phase else {
            return;
        };
        core.running = false;
        if core.root_ended {
            core.shared.closed.store(true, SeqCst);
            // Invariant: matched just above.
            let Phase::Live(core) = core::mem::replace(&mut self.phase, Phase::Ended(None)) else {
                unreachable!("the driver is live")
            };
            self.phase = Phase::Ended(Some(EndedNodes::tree(core)));
        }
    }
}

impl<Q: Composition> Future for Driver<Q> {
    type Output = ();
    /// Handle what was woken, the highest priority first, subject to
    /// the composition's [`PollBudget`]. Ready once the root ended or
    /// after a panic through an entry. The root stays alive after all
    /// calls return. Send an ending request to the root, or call
    /// [`end`](Driver::end), to end the tree.
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.get_mut()
            .poll_with(cx, &mut crate::call::CompositionResponder)
    }
}

impl<Q: Composition> Driver<Q> {
    /// Poll as [`Future::poll`] does, answering [synchronous work](crate::call::CallWork::work)
    /// with `responder` for the duration of this poll. Ordinary polls use
    /// [the composition's service](crate::call::CallService::respond).
    ///
    /// Each answer resumes the pinned call immediately in its current loan.
    /// A call also resumes to reclaim any unanswered exchange. These
    /// immediate resumptions must be finite and count as one scheduled
    /// item. The driver retains neither the responder nor the borrowed work.
    ///
    /// # Panics
    ///
    /// A panic in what the poll runs, or in dropping what ended in the entry
    /// before and was not [taken](Driver::take_ended), unwinds through it
    /// and stops the driver. See [`EndedNodes`] for the cleanup policy.
    pub fn poll_with(
        &mut self,
        cx: &mut Context<'_>,
        responder: &mut impl crate::call::Respond<Q>,
    ) -> Poll<()> {
        self.poll_outer(PollOuter::Direct(cx.waker()), responder)
    }

    fn poll_outer(
        &mut self,
        outer: PollOuter<'_>,
        responder: &mut impl crate::call::Respond<Q>,
    ) -> Poll<()> {
        if self.enter().is_none() {
            return Poll::Ready(());
        }
        self.drop_untaken();
        let Phase::Live(core) = &mut self.phase else {
            unreachable!("enter succeeded on a live driver")
        };
        let shared;
        let (waker, slot) = match outer {
            PollOuter::Direct(waker) => {
                if !matches!(&core.outer, Some(Outer::Direct(old)) if old.will_wake(waker)) {
                    core.outer = Some(Outer::Direct(waker.clone()));
                }
                (waker, None)
            }
            PollOuter::Shared(registration, slot) => {
                core.outer = Some(Outer::Shared(registration.clone()));
                shared = Waker::from(registration.clone());
                (&shared, Some(slot))
            }
        };
        let polled = core.poll_round(waker, responder, slot);
        self.leave();
        match self.phase {
            Phase::Live(ref core) => {
                // A drop may be what wakes another call: have a poll follow
                // that drops what nobody takes.
                if core.tables.has_ended() {
                    waker.wake_by_ref();
                }
                polled
            }
            Phase::Ended(_) | Phase::Panicked => Poll::Ready(()),
        }
    }
}

impl<Q: Composition> Drop for Driver<Q> {
    /// End every node, the nodes below before the node above, for
    /// [`EndCause::Dropped`](crate::component::EndCause::Dropped). Requests
    /// left by ending nodes are reported to their handlers as undelivered
    /// and pending wakes are dropped. After a panic
    /// through an entry, nothing is ended: the tree is dropped as it is.
    fn drop(&mut self) {
        let Some(core) = self.enter() else {
            return;
        };
        core.end_dropped();
        self.leave();
    }
}

/// The working collection used by generated tree projections.
#[doc(hidden)]
pub struct ProjectionVec<T>(ProjectionStorage<T>);

enum ProjectionStorage<T> {
    Empty,
    One(T),
    Many(Vec<T>),
}

impl<T> Default for ProjectionVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ProjectionVec<T> {
    /// Creates an empty collection.
    pub const fn new() -> Self {
        Self(ProjectionStorage::Empty)
    }

    /// Appends an element in traversal order.
    #[inline]
    pub fn push(&mut self, value: T) {
        match &mut self.0 {
            ProjectionStorage::Empty => self.0 = ProjectionStorage::One(value),
            ProjectionStorage::One(_) => self.spill(value),
            ProjectionStorage::Many(values) => values.push(value),
        }
    }

    /// Appends the element `make` builds, in traversal order. Building it in
    /// the call lets the compiler construct it in its slot instead of
    /// moving a finished value; this is an optimization, not a guarantee.
    #[inline]
    pub fn push_with(&mut self, make: impl FnOnce() -> T) {
        match &mut self.0 {
            ProjectionStorage::Empty => self.0 = ProjectionStorage::One(make()),
            ProjectionStorage::One(_) => self.spill(make()),
            ProjectionStorage::Many(values) => values.push(make()),
        }
    }

    /// Maps every element into a new collection, keeping the order.
    #[inline]
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> ProjectionVec<U> {
        ProjectionVec(match self.0 {
            ProjectionStorage::Empty => ProjectionStorage::Empty,
            ProjectionStorage::One(value) => ProjectionStorage::One(f(value)),
            ProjectionStorage::Many(values) => {
                ProjectionStorage::Many(values.into_iter().map(f).collect())
            }
        })
    }

    /// Replaces every element with the elements `f` makes of it, keeping the
    /// order.
    #[inline]
    pub(crate) fn flat_map<U>(self, mut f: impl FnMut(T) -> ProjectionVec<U>) -> ProjectionVec<U> {
        match self.0 {
            ProjectionStorage::Empty => ProjectionVec::new(),
            ProjectionStorage::One(value) => f(value),
            ProjectionStorage::Many(values) => {
                let mut joined = ProjectionVec::new();
                for value in values {
                    for element in f(value) {
                        joined.push(element);
                    }
                }
                joined
            }
        }
    }

    /// Splits every element in two, keeping the order in both halves.
    #[inline]
    pub fn split_with<A, B>(
        self,
        mut f: impl FnMut(T) -> (A, B),
    ) -> (ProjectionVec<A>, ProjectionVec<B>) {
        match self.0 {
            ProjectionStorage::Empty => (ProjectionVec::new(), ProjectionVec::new()),
            ProjectionStorage::One(value) => {
                let (a, b) = f(value);
                (
                    ProjectionVec(ProjectionStorage::One(a)),
                    ProjectionVec(ProjectionStorage::One(b)),
                )
            }
            ProjectionStorage::Many(values) => {
                let mut first = Vec::with_capacity(values.len());
                let mut second = Vec::with_capacity(values.len());
                for value in values {
                    let (a, b) = f(value);
                    first.push(a);
                    second.push(b);
                }
                (
                    ProjectionVec(ProjectionStorage::Many(first)),
                    ProjectionVec(ProjectionStorage::Many(second)),
                )
            }
        }
    }

    /// The first element, dropping the others.
    #[inline]
    pub fn into_first(self) -> Option<T> {
        match self.0 {
            ProjectionStorage::Empty => None,
            ProjectionStorage::One(value) => Some(value),
            ProjectionStorage::Many(values) => values.into_iter().next(),
        }
    }

    #[cold]
    fn spill(&mut self, value: T) {
        let ProjectionStorage::One(first) =
            core::mem::replace(&mut self.0, ProjectionStorage::Empty)
        else {
            unreachable!("only a single element spills")
        };
        let mut values = Vec::new();
        values.extend([first, value]);
        self.0 = ProjectionStorage::Many(values);
    }
}

impl<T> IntoIterator for ProjectionVec<T> {
    type Item = T;
    type IntoIter = core::iter::Chain<core::option::IntoIter<T>, alloc::vec::IntoIter<T>>;

    fn into_iter(self) -> Self::IntoIter {
        let (one, many) = match self.0 {
            ProjectionStorage::Empty => (None, Vec::new()),
            ProjectionStorage::One(value) => (Some(value), Vec::new()),
            ProjectionStorage::Many(values) => (None, values),
        };
        one.into_iter().chain(many)
    }
}

impl<T> core::ops::Deref for ProjectionVec<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        match &self.0 {
            ProjectionStorage::Empty => &[],
            ProjectionStorage::One(value) => core::slice::from_ref(value),
            ProjectionStorage::Many(values) => values,
        }
    }
}

impl<T> core::ops::DerefMut for ProjectionVec<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        match &mut self.0 {
            ProjectionStorage::Empty => &mut [],
            ProjectionStorage::One(value) => core::slice::from_mut(value),
            ProjectionStorage::Many(values) => values,
        }
    }
}
