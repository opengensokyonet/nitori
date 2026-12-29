//! A small structure the driver's tests run: a top node and leaves by
//! number, each leaf with a component that notes its wakes and its end,
//! and a call that follows a script, one step per poll.
#![allow(
    dead_code,
    reason = "the generated views expose fields outside the driver fixture's proofs"
)]

extern crate std;

use alloc::{collections::VecDeque, format, string::String, sync::Arc, task::Wake, vec::Vec};
use core::{future::poll_fn, pin::Pin, task::Poll};
use std::{cell::RefCell, task::Waker};

use futures_util::stream::{FuturesUnordered, StreamExt};
use nitori_call::{LentAccess, call};
use nitori_hetero::{List, list_pat};

use crate::{
    call::{CallFamily, CallKind, Composition, Declared, LoanHost, LoanNeeds},
    component::{ArgsOf, Build, Component, EndCause, Part, PartList},
    composition,
    driver::{Edit, HandlerFor},
    export_needs,
    id::Numbered,
    need::{
        Clock, Members, Mut, OwnAddress, OwnKey, Pos, Ref, Requests, SequentialNeeds, Under, View,
        WakerOf, Wakes,
    },
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, SlotVec},
    test_fixtures::fixtures::TestClock,
};

std::thread_local! {
    pub(super) static BRANCH: std::cell::Cell<Option<Waker>> = const { std::cell::Cell::new(None) };
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WAKERS: RefCell<Vec<(u32, Waker)>> = const { RefCell::new(Vec::new()) };
    pub(super) static HANDED_SETTLES: std::cell::Cell<Option<HandedSettles>> =
        const { std::cell::Cell::new(None) };
}

pub(super) struct HandedSettles {
    pub(super) polled: crate::call::Settle,
    pub(super) unpolled: crate::call::Settle,
}

struct RecordBranchWake;
impl Wake for RecordBranchWake {
    fn wake(self: Arc<Self>) {
        note("branch woken".into());
    }
}

/// Note `line`.
pub fn note(line: String) {
    LOG.with(|l| l.borrow_mut().push(line));
}
/// What was noted since the last time, leaving nothing.
pub fn notes() -> Vec<String> {
    LOG.with(|l| core::mem::take(&mut *l.borrow_mut()))
}
/// The wakers the calls of the leaf `key` handed out, the last first,
/// leaving none of them.
pub fn take_wakers(key: u32) -> Vec<Waker> {
    WAKERS.with(|s| {
        let mut s = s.borrow_mut();
        let mut out = Vec::new();
        s.retain(|(k, w)| {
            if *k == key {
                out.push(w.clone());
                false
            } else {
                true
            }
        });
        out.reverse();
        out
    })
}

/// The priorities of the tests.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Low,
    Mid,
    High,
}

/// The root: leaves by number; it is asked to change its subtree.
#[derive(Numbered)]
pub struct Top;
impl NodeKind for Top {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = TopAsk;
    type Handler = TopHandler;
}
/// A leaf, added with its script, with twigs by number; it ends and can
/// be asked for a code.
#[derive(Numbered)]
pub struct Leaf;
impl NodeKind for Leaf {
    type Children = List![SlotVec<u32, Twig>];
    type Start = Vec<Step>;
    type EndReason = u8;
    type Request = u8;
    type Handler = LeafHandler;
}
/// A twig below a leaf, added with whether its call ends it.
#[derive(Numbered)]
pub struct Twig;
impl NodeKind for Twig {
    type Children = List![];
    type Start = bool;
    type Request = EndMe;
    type Handler = TwigHandler;
}

/// What the top is asked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TopAsk {
    /// Note the code.
    Note(u8),
    /// Add the leaf of this number with this script, woken at this level.
    Add(u32, Vec<Step>, Level),
    /// Add at the inherited priority.
    AddInherited(u32, Vec<Step>),
    /// End the leaf of this number for this code.
    End(u32, u8),
    /// Replace the leaf of this number, ended for this code.
    Replace(u32, Vec<Step>, u8, Level),
    /// Replace at the inherited priority.
    ReplaceInherited(u32, Vec<Step>, u8),
    /// Add below the leaf the twig of this number, which ends itself or
    /// not.
    AddTwig(u32, u32, bool),
    /// Move the twig from the leaf to the leaf.
    Move { twig: u32, from: u32, to: u32 },
    /// End the top.
    EndSelf,
    /// Panic.
    Panic,
}
/// What a twig is asked: to end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EndMe;

/// The top's handler: it notes what it is asked and what came of it.
pub struct TopHandler;
#[export_needs]
impl HandleRequest<Top, Level> for TopHandler {
    type Needs = List![Ref<Hub>];
    fn handle<P: HandlerFor<Top, Self, Level>>(mut edit: Edit<'_, Top, P>, request: TopAsk) {
        edit.lend(|list_pat![_hub]| note(format!("top {request:?}")));
        let out = match request {
            TopAsk::Note(_) => return,
            TopAsk::Add(k, script, p) => format!("{:?}", edit.add_at::<Leaf, _>(k, script, p)),
            TopAsk::AddInherited(k, script) => format!("{:?}", edit.add::<Leaf, _>(k, script)),
            TopAsk::End(k, code) => {
                edit.end::<Leaf, _>(&k, code);
                return;
            }
            TopAsk::Replace(k, script, code, p) => {
                format!("{:?}", edit.replace_at::<Leaf, _>(k, script, code, p))
            }
            TopAsk::ReplaceInherited(k, script, code) => {
                format!("{:?}", edit.replace::<Leaf, _>(k, script, code))
            }
            TopAsk::AddTwig(leaf, twig, tidy) => match edit.child::<Leaf, _>(&leaf) {
                None => String::from("no leaf"),
                Some(mut child) => {
                    format!("{:?}", child.add_at::<Twig, _>(twig, tidy, Level::Low))
                }
            },
            TopAsk::Move { twig, from, to } => format!(
                "{:?}",
                edit.move_grandchild::<Leaf, _, Twig, _>(&from, &twig, &to)
            ),
            TopAsk::EndSelf => {
                edit.end_self(());
                return;
            }
            TopAsk::Panic => panic!("the top panics"),
        };
        note(format!("top: {out}"));
    }

    fn undelivered<R: NodeKind>(
        request: NodeRequest<R, Top>,
        reason: crate::request::UndeliveredReason,
    ) {
        super::react::dropped_requests::observe_top(&request, reason);
        let NodeRequest { request, .. } = request;
        note(format!("top request {request:?} undelivered: {reason:?}"));
    }
}
/// A leaf's handler: it notes the code; from 100 it puts in the code less
/// 100 for itself and the code for the top; from 200 it ends.
pub struct LeafHandler;
#[export_needs]
impl HandleRequest<Leaf, Level> for LeafHandler {
    type Needs = List![
        Mut<Ctl>,
        Requests<NodeRequest<Top, Leaf>>,
        Requests<NodeRequest<Top, Top>>,
    ];
    fn handle<P: HandlerFor<Leaf, Self, Level>>(mut edit: Edit<'_, Leaf, P>, code: u8) {
        edit.lend(|list_pat![ctl, leaves, tops]| {
            note(format!("leaf {} asked {code}", ctl.key));
            if (100..200).contains(&code) {
                leaves.push(NodeRequest::new(
                    KeyAddress::<Top, Top>::child::<Leaf, _>(ctl.key),
                    code - 100,
                ));
                tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(code)));
            }
        });
        if code >= 200 {
            edit.end_self(code);
        }
    }

    fn undelivered<R: NodeKind>(
        request: NodeRequest<R, Leaf>,
        reason: crate::request::UndeliveredReason,
    ) {
        super::react::dropped_requests::observe_leaf(&request, reason);
        let NodeRequest { request, .. } = request;
        note(format!("leaf request {request} undelivered: {reason:?}"));
    }
}
/// A twig's handler: it ends the twig.
pub struct TwigHandler;
#[export_needs]
impl<Pr> HandleRequest<Twig, Pr> for TwigHandler {
    type Needs = List![];
    fn handle<P: HandlerFor<Twig, Self, Pr>>(edit: Edit<'_, Twig, P>, _: EndMe) {
        edit.end_self(());
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Twig>, _: crate::request::UndeliveredReason) {}
}

/// A request for a node, as a step puts it in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ask {
    /// For the leaf of this number, with this code.
    Leaf(u32, u8),
    /// For the top.
    Top(TopAsk),
}

/// One poll of a leaf's call.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    /// Wait, woken by nobody.
    Pend,
    /// Wake its leaf's component at each of these priorities, then wait.
    Wake(Vec<Level>),
    /// Wake its own waker, then wait.
    WakeSelf,
    /// Hand out its waker at this priority, then wait.
    Hand(Level),
    /// Put these requests in, then wait.
    Ask(Vec<Ask>),
    /// Put this request in and settle at this priority.
    Settle(Ask, Level),
    /// Like `Settle`, noting the keys of the twigs its leaf has, before
    /// and after the settling.
    SettleSee(Ask, Level),
    /// Await the request in a branch, read the twigs and return.
    SettleBranch(Ask, Level),
    /// Poll the wait twice before giving the loan back.
    RepollSettle(Ask, Level),
    /// Poll two waits with distinct wakers and cancel one of them.
    CancelSettle(Ask, Level),
    /// Retire the sole reference to a branch during this loan.
    RetireBranch { replace: bool },
    /// Hand two waits to the test, one with a registered waker.
    HandSettles(Ask),
    /// Wake its own waker on every poll from now on.
    Spin,
    /// Panic.
    Panic,
    /// Keep a guard in the call, which notes its drop, then wait.
    Guard,
    /// Not a step of the call, which waits: its leaf's component panics
    /// when woken.
    PanicOnWake,
}

/// A leaf's component: its number, the rest of its call's script, and how
/// many more times it wakes itself when woken.
#[derive(Debug, Numbered)]
pub struct Ctl {
    pub key: u32,
    pub script: VecDeque<Step>,
    pub polls: u32,
    pub again: u32,
    /// Whether its wake panics.
    pub boom: bool,
}
/// The top's component: it notes its end.
#[derive(Debug, Default, Numbered)]
pub struct Hub;

/// The one part.
#[derive(Numbered)]
pub struct Run;
crate::part! {
    impl<L> Part<L> for Run {
        type Args = ();
        components [Top: [Hub], Leaf: [Ctl], Twig: [Tip]];
        calls [Leaf: [Script], Twig: [Tidy]];
    }
}

/// A twig's component: its number, and whether its call ends it.
#[derive(Debug, Numbered)]
pub struct Tip {
    pub key: u32,
    pub tidy: bool,
}
#[export_needs]
impl<L: PartList<L>> Build<Run, L, Twig> for Tip {
    type BuildNeeds = List![OwnKey<u32>];
    fn build<P: Pos>(
        tidy: &mut bool,
        _: &(),
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![key] = view;
        Tip { key, tidy: *tidy }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Run, L, Twig> for Tip {
    type Needs = List![Ref<Self>, Ref<Ctl>];
    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        let list_pat![me, leaf] = view;
        note(format!("tip {} under {}", me.key, leaf.key));
    }
    fn end<P: Pos>(view: View<'_, Self::Needs, P>, cause: EndCause<'_, ()>) {
        let list_pat![me, _leaf] = view;
        note(format!("end twig {} {cause:?}", me.key));
    }
}

/// Ask the twig to end if its component requested it.
#[export_needs]
impl<Q: Composition<Root = Top, Priority = Level>> CallKind<Q, Twig> for Tidy {
    type Needs = List![
        Ref<Tip>,
        OwnAddress<KeyAddress<Top, Twig>>,
        OwnKey<u32>,
        Requests<NodeRequest<Top, Twig>>
    ];
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(_: &mut bool) -> Self {
        Tidy::new()
    }
}
#[call]
pub async fn tidy<
    W: CallFamily<C = Tidy, K = Twig, Q: Composition<Root = Top, Priority = Level>>,
>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let list_pat![tip, address, key, requests] = view.needs();
        if tip.tidy {
            note(format!("tidy {key}"));
            requests.push(NodeRequest::new(address.clone(), EndMe));
        }
    });
}

#[export_needs]
impl<L: PartList<L>> Build<Run, L, Top> for Hub {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Hub
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Run, L, Top> for Hub {
    fn end<P: Pos>(_: View<'_, Self::Needs, P>, cause: EndCause<'_, ()>) {
        note(format!("end top {cause:?}"));
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Run, L, Leaf> for Ctl {
    type BuildNeeds = List![OwnKey<u32>];
    fn build<P: Pos>(
        start: &mut Vec<Step>,
        _: &(),
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![key] = view;
        let again = start
            .iter()
            .filter(|s| **s == Step::WakeSelf)
            .count()
            .try_into()
            .unwrap_or(0);
        let boom = start.contains(&Step::PanicOnWake);
        Ctl {
            key,
            script: core::mem::take(start).into(),
            polls: 0,
            again,
            boom,
        }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Run, L, Leaf> for Ctl {
    type Needs = List![Mut<Self>, WakerOf<Ctl>, Wakes<Level>];
    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        let list_pat![me, own, wakes] = view;
        note(format!("ctl {}", me.key));
        if me.boom {
            panic!("the component panics");
        }
        if me.again > 0 {
            me.again -= 1;
            wakes.wake(&own, Level::Low);
        }
    }
    fn end<P: Pos>(view: View<'_, Self::Needs, P>, cause: EndCause<'_, u8>) {
        let list_pat![me, _own, _wakes] = view;
        note(format!("end {} {cause:?}", me.key));
    }
}

/// The call of a leaf: one step of its script per poll.
#[export_needs]
impl<Q: Composition<Root = Top, Priority = Level>> CallKind<Q, Leaf> for Script {
    // The driver_is_send test covers this call. Only the stack loan ever
    // owns an exchange, so it need not be Send or Unpin.
    type Exchange = (alloc::rc::Rc<()>, core::marker::PhantomPinned);
    type Needs = List![
        Mut<Ctl>,
        WakerOf<Ctl>,
        Wakes<Level>,
        Requests<NodeRequest<Top, Leaf>>,
        Requests<NodeRequest<Top, Top>>,
        Under<Ctl, Ref<Tip>>,
    ];
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(_: &mut Vec<Step>) -> Self {
        Script::new()
    }
}
/// What a step leaves the call to do after the lending.
enum Then {
    Wait,
    WakeSelf,
    Hand,
    Settle(crate::call::Settle),
    SettleSee(crate::call::Settle),
    SettleBranch(crate::call::Settle),
    RepollSettle(crate::call::Settle),
    CancelSettle(crate::call::Settle, crate::call::Settle),
    Spin,
    Guard,
}

/// Notes its drop: a call is dropped with the nodes that ended.
struct Guard(u32);
impl Drop for Guard {
    fn drop(&mut self) {
        note(format!("drop call {}", self.0));
    }
}

/// The keys of the twigs below the leaf, in the order the view holds them.
fn twig_keys<'a>(twigs: &impl Members<&'a Tip>) -> Vec<u32> {
    twigs.iter().map(|(_, tip)| tip.key).collect()
}

/// The address of what `ask` is for, and the request.
fn put(
    ask: Ask,
    leaves: crate::need::RequestBox<'_, NodeRequest<Top, Leaf>>,
    tops: crate::need::RequestBox<'_, NodeRequest<Top, Top>>,
) {
    match ask {
        Ask::Leaf(k, code) => leaves.push(NodeRequest::new(
            KeyAddress::<Top, Top>::child::<Leaf, _>(k),
            code,
        )),
        Ask::Top(code) => tops.push(NodeRequest::new(KeyAddress::here(), code)),
    }
}

#[call]
pub async fn script<
    W: CallFamily<C = Script, K = Leaf, Q: Composition<Root = Top, Priority = Level>>,
>(
    host: &mut impl LentAccess<Family = W>,
) {
    let mut spinning = false;
    let mut guards = Vec::new();
    loop {
        let (then, key) = host.with(|mut view| {
            let (step, key) = {
                let list_pat![ctl, _, _, _, _, _] = view.needs();
                ctl.polls += 1;
                note(format!("call {} #{}", ctl.key, ctl.polls));
                let step = if spinning {
                    Step::Spin
                } else {
                    ctl.script.pop_front().unwrap_or(Step::Pend)
                };
                (step, ctl.key)
            };
            let then = match step {
                Step::Pend => Then::Wait,
                Step::Wake(levels) => {
                    let list_pat![_, own, wakes, _, _, _] = view.needs();
                    for p in levels {
                        wakes.wake(own, p);
                    }
                    Then::Wait
                }
                Step::WakeSelf => Then::WakeSelf,
                Step::Hand(p) => {
                    view.set_wake_priority(p);
                    Then::Hand
                }
                Step::Ask(asks) => {
                    let list_pat![_, _, _, leaves, tops, _] = view.needs();
                    for a in asks {
                        put(a, *leaves, *tops);
                    }
                    Then::Wait
                }
                Step::Settle(ask, p) => {
                    {
                        let list_pat![_, _, _, leaves, tops, _] = view.needs();
                        put(ask, *leaves, *tops);
                    }
                    Then::Settle(view.settle(p))
                }
                Step::SettleSee(ask, p) => {
                    let list_pat![_, _, _, leaves, tops, twigs] = view.needs();
                    note(format!("call {key} sees twigs {:?}", twig_keys(twigs)));
                    put(ask, *leaves, *tops);
                    Then::SettleSee(view.settle(p))
                }
                Step::SettleBranch(ask, p) => {
                    let list_pat![_, _, _, leaves, tops, _] = view.needs();
                    put(ask, *leaves, *tops);
                    Then::SettleBranch(view.settle(p))
                }
                Step::RepollSettle(ask, p) => {
                    let list_pat![_, _, _, leaves, tops, _] = view.needs();
                    put(ask, *leaves, *tops);
                    Then::RepollSettle(view.settle(p))
                }
                Step::CancelSettle(ask, p) => {
                    let list_pat![_, _, _, leaves, tops, _] = view.needs();
                    put(ask, *leaves, *tops);
                    Then::CancelSettle(view.settle(p), view.settle(Level::High))
                }
                Step::RetireBranch { replace } => {
                    let mut wait = view.settle(Level::High);
                    let branch = BRANCH.take().unwrap();
                    assert!(
                        Pin::new(&mut wait)
                            .poll(&mut core::task::Context::from_waker(&branch))
                            .is_pending()
                    );
                    drop(branch);
                    if replace {
                        let next = Waker::from(Arc::new(RecordBranchWake));
                        assert!(
                            Pin::new(&mut wait)
                                .poll(&mut core::task::Context::from_waker(&next))
                                .is_pending()
                        );
                        HANDED_SETTLES.set(Some(HandedSettles {
                            polled: wait,
                            unpolled: view.settle(Level::Low),
                        }));
                    } else {
                        drop(wait);
                    }
                    Then::Wait
                }
                Step::HandSettles(ask) => {
                    let list_pat![_, _, _, leaves, tops, _] = view.needs();
                    put(ask, *leaves, *tops);
                    let mut polled = view.settle(Level::High);
                    let waker = BRANCH
                        .take()
                        .unwrap_or_else(|| Waker::from(Arc::new(RecordBranchWake)));
                    let mut cx = core::task::Context::from_waker(&waker);
                    assert!(Pin::new(&mut polled).poll(&mut cx).is_pending());
                    HANDED_SETTLES.set(Some(HandedSettles {
                        polled,
                        unpolled: view.settle(Level::Low),
                    }));
                    Then::Wait
                }
                Step::Spin => Then::Spin,
                Step::Panic => panic!("the script panics"),
                Step::Guard => Then::Guard,
                Step::PanicOnWake => Then::Wait,
            };
            (then, key)
        });
        match then {
            Then::Settle(s) => {
                s.await;
                note(format!("call {key} settled"));
            }
            Then::SettleSee(s) => {
                s.await;
                host.with(|mut view| {
                    let list_pat![_, _, _, _, _, twigs] = view.needs();
                    note(format!("call {key} sees twigs {:?}", twig_keys(twigs)));
                });
                note(format!("call {key} settled"));
            }
            Then::SettleBranch(s) => {
                let mut branches = FuturesUnordered::new();
                branches.push(s);
                assert_eq!(branches.next().await, Some(()));
                host.with(|mut view| {
                    let list_pat![_, _, _, _, _, twigs] = view.needs();
                    note(format!("call {key} sees twigs {:?}", twig_keys(twigs)));
                });
                return;
            }
            Then::RepollSettle(mut s) => {
                poll_fn(|cx| {
                    assert!(Pin::new(&mut s).poll(cx).is_pending());
                    assert!(Pin::new(&mut s).poll(cx).is_pending());
                    Poll::Ready(())
                })
                .await;
                s.await;
                note(format!("call {key} settled"));
            }
            Then::CancelSettle(mut kept, mut cancelled) => {
                use core::{sync::atomic::Ordering::SeqCst, task::Context};

                let (live, w) = super::outer();
                let (gone, other) = super::outer();
                assert!(
                    Pin::new(&mut kept)
                        .poll(&mut Context::from_waker(&w))
                        .is_pending()
                );
                assert!(
                    Pin::new(&mut cancelled)
                        .poll(&mut Context::from_waker(&other))
                        .is_pending()
                );
                drop(cancelled);
                drop(other);
                assert_eq!(live.0.load(SeqCst), 0);
                once_pending().await;
                assert_eq!(Arc::strong_count(&gone), 1);
                assert_eq!(gone.0.load(SeqCst), 0);
                assert_eq!(live.0.load(SeqCst), 1);
                kept.await;
                note(format!("call {key} settled"));
            }
            Then::Spin | Then::WakeSelf => {
                spinning |= matches!(then, Then::Spin);
                poll_fn(|cx| {
                    cx.waker().wake_by_ref();
                    Poll::Ready(())
                })
                .await;
                once_pending().await;
            }
            Then::Hand => {
                poll_fn(|cx| {
                    WAKERS.with(|s| s.borrow_mut().push((key, cx.waker().clone())));
                    Poll::Ready(())
                })
                .await;
                once_pending().await;
            }
            Then::Guard => {
                guards.push(Guard(key));
                once_pending().await;
            }
            Then::Wait => once_pending().await,
        }
    }
}

/// Wait once: pending on the first poll, ready on the next.
async fn once_pending() {
    let mut first = true;
    poll_fn(|_| {
        if core::mem::take(&mut first) {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}

/// The structure composed.
pub struct QT;

composition! {
    impl for QT: Top, TestClock, Level;
    parts [Run];
    views {
        pub FixtureRootView for Top;
        pub FixtureLeafView for Leaf under Top key u32;
        pub FixtureTwigView for Twig under Leaf key u32;
    }
    handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
    scoped {
        leaf_requests [FixtureLeafRequests] on [Top] needs [Requests<NodeRequest<Top, Leaf>>];
        leaf_batch [FixtureLeafBatch] on [Top] needs [SequentialNeeds<List![
            List![Ref<Hub>],
            Under<Hub, Ref<Ctl>>,
            Requests<NodeRequest<Top, Top>>,
            Under<Hub, Ref<Ctl>>,
        ]>];
        request_batch [FixtureRequestBatch] on [Top] needs [SequentialNeeds<List![
            Clock<TestClock>,
            List![Requests<NodeRequest<Top, Top>>, Requests<NodeRequest<Top, Leaf>>],
            Requests<NodeRequest<Top, Leaf>>,
            List![Requests<NodeRequest<Top, Top>>, Requests<NodeRequest<Top, Leaf>>],
        ]>];
    }
}

/// A clock for the tests.
pub fn clock() -> TestClock {
    TestClock {
        last: core::time::Duration::from_secs(10),
    }
}
