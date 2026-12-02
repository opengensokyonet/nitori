//! The kinds of call of the link paths, written for any structure: a send
//! with a reaction point beside a branch, two calls that take what is left
//! of the start, a call that waits for a gate outside the tree and first
//! doubles what is left of the start, and a call that asks the connection
//! to close.
extern crate std;

use alloc::format;
use core::{cell::Cell, future::poll_fn, task::Poll};

use nitori_call::{LentAccess, call};
use nitori_hetero::{List, list, list_pat};

use super::super::{CallFamily, CallKind, Composition, Declared, LoanNeeds, RootOf};
use crate::{
    export_needs,
    need::{EmptyPos, Members, Mut, Optional, OwnKey, Pos, Ref, Requests, Under},
    react::Reaction,
    request::NodeRequest,
    structure::{KeyAddress, NodeKind},
    test_fixtures::{
        fixtures::{CloseConn, Congestion, Keys, LinkCore, LinkId, LinkPath, Planner, SentRecords},
        parts::{PacketsSent, RA1, RA2, SentBatch, log},
    },
};

/// A send: the next packet number, recorded in the sent records, then the
/// reactions to it, the core's at the link and the loss part's at the
/// connection.
#[export_needs]
impl<Q: Composition> CallKind<Q, LinkPath> for Sending {
    type Needs = List![
        Mut<Planner>,
        Mut<SentRecords>,
        Ref<Keys>,
        Mut<LinkCore>,
        Under<LinkCore, Mut<Congestion>>,
    ];
    type Plan = Declared<Self>;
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
pub async fn sending<W: CallFamily<C = Sending, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let list_pat![planner, sent, keys, core, recovery] = view.needs();
        let congestion = recovery.iter_mut().next().map(|(_, member)| &mut **member);
        let pn = planner.next_pn;
        planner.next_pn += 1;
        sent.sent.push(pn);
        let batch = SentBatch { count: 3 };
        <RA1 as Reaction<PacketsSent>>::run::<nitori_hetero::List![EmptyPos, OptionalRecovery]>(
            list![&mut **core, congestion],
            &batch,
        );
        <RA2 as Reaction<PacketsSent>>::run::<EmptyPos>(list![*keys, &**sent], &batch);
        log(format!("sent {pn}"));
    });
}

/// A call that keeps a budget: what is left of its link's start, after
/// the components took theirs; it takes ten of it for the calls after it.
#[export_needs]
impl<Q: Composition> CallKind<Q, LinkPath> for BudgetA {
    type Needs = Mut<Planner>;
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(start: &mut u64) -> Self {
        let budget = *start;
        *start += 10;
        log(format!("start a {budget}"));
        BudgetA::new(budget)
    }
}
#[call]
pub async fn budget_a<W: CallFamily<C = BudgetA, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
    budget: u64,
) {
    host.with(|mut view| {
        let planner = view.needs();
        planner.next_pn += budget;
    });
}

/// The loss part's call with a budget, after the core's.
#[export_needs]
impl<Q: Composition, K: NodeKind<Start = u64>> CallKind<Q, K> for BudgetB {
    type Needs = List![];
    type Plan = Declared<Self>;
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
#[export_needs]
impl<Q: Composition> CallKind<Q, LinkPath> for Waiting {
    type Needs = Mut<LinkCore>;
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(start: &mut u64) -> Self {
        log(format!("start waiting {start}"));
        *start *= 2;
        Waiting::new()
    }
}
#[call]
pub async fn waiting<W: CallFamily<C = Waiting, K = LinkPath>>(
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
#[export_needs]
impl<Q: ClosesConn> CallKind<Q, LinkPath> for Closing {
    type Needs = List![OwnKey<LinkId>, Requests<NodeRequest<RootOf<Q>, RootOf<Q>>>];
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(_: &mut u64) -> Self {
        Closing::new()
    }
}
#[call]
pub async fn closing<W: CallFamily<C = Closing, Q: ClosesConn, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let list_pat![own, closes] = view.needs();
        closes.push(NodeRequest::new(KeyAddress::here(), CloseConn(own.0)));
        closes.push(NodeRequest::new(KeyAddress::here(), CloseConn(own.0 + 100)));
    });
}

pub(crate) use {
    __nitori_CallKind_BudgetA, __nitori_CallKind_BudgetB, __nitori_CallKind_Closing,
    __nitori_CallKind_Sending, __nitori_CallKind_Waiting,
};
