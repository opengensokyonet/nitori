//! The kinds of call of the link paths, written for any structure: a send
//! with a reaction point beside a branch, two calls that take what is left
//! of the start, a call that waits for a gate outside the tree and first
//! doubles what is left of the start, and a call that asks the connection
//! to close.
extern crate std;

use alloc::format;
use core::{cell::Cell, future::poll_fn, task::Poll};

use nitori_call::{LentAccess, call};
use nitori_hetero::list;

use super::{
    super::{CallFamily, CallKind, Composition, Declared, LoanNeeds},
    link::{CloseLoan, LinkFields, LinkLoans, PlanBudget, PlanWait, SendLoan},
};
use crate::{
    driver::ScopedNeed,
    need::{EmptyPos, Optional, Pos},
    react::Reaction,
    request::NodeRequest,
    structure::{KeyAddress, NodeKind},
    test_fixtures::{
        fixtures::{CloseConn, LinkPath},
        parts::{PacketsSent, RA1, RA2, SentBatch, log},
    },
};

/// A send: the next packet number, recorded in the sent records, then the
/// reactions to it, the core's at the link and the loss part's at the
/// connection.
impl<Q: LinkLoans> CallKind<Q, LinkPath> for Sending {
    type Needs = ScopedNeed<Q, LinkPath, SendLoan>;
    type Plan = Declared<SendLoan>;
    type Op = Self;
    fn start(_: &mut u64) -> Self {
        Sending::new()
    }
}

struct OptionalRecovery;
impl Pos for OptionalRecovery {
    type Shape = Optional;
}

#[call]
pub async fn sending<W: CallFamily<C = Sending, Q: LinkLoans, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let LinkFields {
            planner,
            sent,
            keys,
            core,
            congestion,
            ..
        } = view.needs();
        let pn = planner.next_pn;
        planner.next_pn += 1;
        sent.sent.push(pn);
        let batch = SentBatch { count: 3 };
        <RA1 as Reaction<PacketsSent>>::run::<nitori_hetero::List![EmptyPos, OptionalRecovery]>(
            list![&mut **core, congestion.as_deref_mut()],
            &batch,
        );
        <RA2 as Reaction<PacketsSent>>::run::<EmptyPos>(list![*keys, &**sent], &batch);
        log(format!("sent {pn}"));
    });
}

/// A call that keeps a budget: what is left of its link's start, after
/// the components took theirs; it takes ten of it for the calls after it.
impl<Q: LinkLoans> CallKind<Q, LinkPath> for BudgetA {
    type Needs = ScopedNeed<Q, LinkPath, PlanBudget>;
    type Plan = Declared<PlanBudget>;
    type Op = Self;
    fn start(start: &mut u64) -> Self {
        let budget = *start;
        *start += 10;
        log(format!("start a {budget}"));
        BudgetA::new(budget)
    }
}
#[call]
pub async fn budget_a<W: CallFamily<C = BudgetA, Q: LinkLoans, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
    budget: u64,
) {
    host.with(|mut view| {
        let planner = view.needs();
        planner.next_pn += budget;
    });
}

/// The loss part's call with a budget, after the core's.
impl<Q: Composition, K: NodeKind<Start = u64>> CallKind<Q, K> for BudgetB {
    type Needs = nitori_hetero::list::List0;
    type Plan = Declared<crate::call::NoNeeds>;
    type Op = Self;
    fn start(start: &mut u64) -> Self {
        log(format!("start b {start}"));
        BudgetB::new(*start)
    }
}
#[call]
pub async fn budget_b<W: CallFamily<C = BudgetB, K: NodeKind<Start = u64>>>(
    host: &mut impl LentAccess<Family = W>,
    budget: u64,
) {
    host.with(|_| log(format!("budget b {budget}")));
}

std::thread_local! {
    static GATE: Cell<bool> = const { Cell::new(false) };
}
/// Open or close the gate the waiting call waits for.
pub fn set_gate(open: bool) {
    GATE.with(|g| g.set(open));
}

/// A call that waits for the gate, outside the tree, then counts a
/// hundred in its link's core and returns. It starts after the core's
/// budget, in the same part, and doubles what that left of the start.
impl<Q: LinkLoans> CallKind<Q, LinkPath> for Waiting {
    type Needs = ScopedNeed<Q, LinkPath, PlanWait>;
    type Plan = Declared<PlanWait>;
    type Op = Self;
    fn start(start: &mut u64) -> Self {
        log(format!("start waiting {start}"));
        *start *= 2;
        Waiting::new()
    }
}
#[call]
pub async fn waiting<W: CallFamily<C = Waiting, Q: LinkLoans, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    poll_fn(|_| {
        if GATE.with(Cell::get) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    host.with(|mut view| {
        let core = view.needs();
        core.rx += 100;
    });
}

/// What a closing call asks of the composition: a root that can be asked
/// to close.
pub trait ClosesConn: Composition<Root: NodeKind<Request = CloseConn>> {}
impl<Q: Composition<Root: NodeKind<Request = CloseConn>>> ClosesConn for Q {}

/// A call that asks the connection to close twice, for its link's id and
/// for a hundred more.
impl<Q: LinkLoans> CallKind<Q, LinkPath> for Closing {
    type Needs = ScopedNeed<Q, LinkPath, CloseLoan>;
    type Plan = Declared<CloseLoan>;
    type Op = Self;
    fn start(_: &mut u64) -> Self {
        Closing::new()
    }
}
#[call]
pub async fn closing<W: CallFamily<C = Closing, Q: LinkLoans, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let (own, closes) = view.needs();
        closes.push(NodeRequest::new(KeyAddress::here(), CloseConn(own.0)));
        closes.push(NodeRequest::new(KeyAddress::here(), CloseConn(own.0 + 100)));
    });
}
