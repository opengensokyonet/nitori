//! A small structure the driver's tests run: a top node and leaves by
//! number, each leaf with a component that notes its wakes and its end,
//! and a call that follows a script, one step per poll.
#![allow(
    dead_code,
    reason = "the generated views expose fields outside the driver fixture's proofs"
)]

extern crate std;

use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::{future::poll_fn, task::Poll};
use std::{cell::RefCell, task::Waker};

use nitori_call::{LentAccess, call};
use nitori_hetero::{List, list, list_pat};

use crate::{
    __migration_composition,
    call::{CallFamily, CallKind, Composition, Declared, LoanHost, LoanNeeds},
    component::{ArgsOf, Build, Component, ComponentView, EndCause, Part, PartList},
    driver::{Edit, HandlerFor, ScopedNeed, ScopedOperation},
    id::Numbered,
    need::{
        ComponentWaker, Mut, OwnKey, Pos, Ref, RequestBox, Requests, View, WakeBox, WakerOf, Wakes,
    },
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, Share, SlotVec},
    test_fixtures::fixtures::TestClock,
};

std::thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static WAKERS: RefCell<Vec<(u32, Waker)>> = const { RefCell::new(Vec::new()) };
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
impl HandleRequest<Top, Level> for TopHandler {
    type Needs = List![Ref<Hub>];
    fn handle<P: HandlerFor<Top, Self, Level>>(mut edit: Edit<'_, Top, P>, request: TopAsk) {
        edit.lend(|list_pat![_hub]| note(format!("top {request:?}")));
        let out = match request {
            TopAsk::Note(_) => return,
            TopAsk::Add(k, script, p) => format!("{:?}", edit.add_at::<Leaf, _>(k, script, p)),
            TopAsk::AddInherited(k, script) => format!("{:?}", edit.add::<Leaf, _>(k, script)),
            TopAsk::End(k, code) => format!("{:?}", edit.end::<Leaf, _>(&k, code)),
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

    fn undelivered(request: TopAsk, reason: crate::request::UndeliveredReason) {
        note(format!("top request {request:?} undelivered: {reason:?}"));
    }
}
/// A leaf's handler: it notes the code; from 100 it puts in the code less
/// 100 for itself and the code for the top; from 200 it ends.
pub struct LeafHandler;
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

    fn undelivered(request: u8, reason: crate::request::UndeliveredReason) {
        note(format!("leaf request {request} undelivered: {reason:?}"));
    }
}
/// A twig's handler: it ends the twig.
pub struct TwigHandler;
impl<Pr> HandleRequest<Twig, Pr> for TwigHandler {
    type Needs = List![];
    fn handle<P: HandlerFor<Twig, Self, Pr>>(edit: Edit<'_, Twig, P>, _: EndMe) {
        edit.end_self(());
    }

    fn undelivered(_: EndMe, _: crate::request::UndeliveredReason) {}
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
impl<L> Part<L> for Run {
    type Args = ();
    type Shares = List![
        Share<Top, List![Hub]>,
        Share<Leaf, List![Ctl], List![Script]>,
        Share<Twig, List![Tip], List![Tidy]>,
    ];
}

/// A twig's component: its number, and whether its call ends it.
#[derive(Debug, Numbered)]
pub struct Tip {
    pub key: u32,
    pub tidy: bool,
}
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

impl<L: PartList<L>> Component<Run, L, Twig> for Tip {
    type Needs = List![Ref<Ctl>];
    fn wake<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>) {
        let ComponentView {
            state: me,
            needs: list_pat![leaf],
        } = view;
        note(format!("tip {} under {}", me.key, leaf.key));
    }
    fn end<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>, cause: EndCause<'_, ()>) {
        let me = view.state;
        note(format!("end twig {} {cause:?}", me.key));
    }
}

/// The named plans each fixture composition gives its two calls.
pub trait FixturePlans: Composition<Root = Top, Priority = Level> {
    type ScriptPlan: for<'a> ScopedOperation<Self, Leaf, View<'a> = ScriptLoan<'a>> + 'static;
    type TidyPlan: for<'a> ScopedOperation<Self, Twig, View<'a> = TidyLoan<'a>> + 'static;
}

pub struct TidyLoan<'a> {
    pub(super) tip: &'a Tip,
    pub(super) address: KeyAddress<Top, Twig>,
    pub(super) key: u32,
    pub(super) requests: RequestBox<'a, NodeRequest<Top, Twig>>,
}

/// Ask the twig to end if its component requested it.
impl<Q: FixturePlans> CallKind<Q, Twig> for Tidy {
    type Needs = ScopedNeed<Q, Twig, Q::TidyPlan>;
    type Plan = Declared<Q::TidyPlan>;
    type Op = Self;
    fn start(_: &mut bool) -> Self {
        Tidy::new()
    }
}
#[call]
pub async fn tidy<W: CallFamily<C = Tidy, K = Twig, Q: FixturePlans>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let TidyLoan {
            tip,
            address,
            key,
            requests,
        } = view.needs();
        if tip.tidy {
            note(format!("tidy {key}"));
            requests.push(NodeRequest::new(address.clone(), EndMe));
        }
    });
}

impl<L: PartList<L>> Build<Run, L, Top> for Hub {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Hub
    }
}

impl<L: PartList<L>> Component<Run, L, Top> for Hub {
    fn end<P: Pos>(_: ComponentView<'_, Self, Self::Needs, P>, cause: EndCause<'_, ()>) {
        note(format!("end top {cause:?}"));
    }
}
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

impl<L: PartList<L>> Component<Run, L, Leaf> for Ctl {
    type Needs = List![WakerOf<Ctl>, Wakes<Level>];
    fn wake<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>) {
        let ComponentView {
            state: me,
            needs: list_pat![own, wakes],
        } = view;
        note(format!("ctl {}", me.key));
        if me.boom {
            panic!("the component panics");
        }
        if me.again > 0 {
            me.again -= 1;
            wakes.wake(&own, Level::Low);
        }
    }
    fn end<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>, cause: EndCause<'_, u8>) {
        let me = view.state;
        note(format!("end {} {cause:?}", me.key));
    }
}

pub struct ScriptLoan<'a> {
    pub(super) ctl: &'a mut Ctl,
    pub(super) own: ComponentWaker,
    pub(super) wakes: WakeBox<'a, Level>,
    pub(super) leaves: RequestBox<'a, NodeRequest<Top, Leaf>>,
    pub(super) tops: RequestBox<'a, NodeRequest<Top, Top>>,
    pub(super) twigs: Vec<&'a Tip>,
}

/// The call of a leaf: one step of its script per poll.
impl<Q: FixturePlans> CallKind<Q, Leaf> for Script {
    type Needs = ScopedNeed<Q, Leaf, Q::ScriptPlan>;
    type Plan = Declared<Q::ScriptPlan>;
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
    Spin,
    Guard,
}

/// Notes its drop: a call is dropped before its node's components end.
struct Guard(u32);
impl Drop for Guard {
    fn drop(&mut self) {
        note(format!("drop call {}", self.0));
    }
}

/// The keys of the twigs below the leaf, in the order the view holds them.
fn twig_keys(twigs: &[&Tip]) -> Vec<u32> {
    twigs.iter().map(|tip| tip.key).collect()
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
pub async fn script<W: CallFamily<C = Script, K = Leaf, Q: FixturePlans>>(
    host: &mut impl LentAccess<Family = W>,
) {
    let mut spinning = false;
    let mut guards = Vec::new();
    loop {
        let (then, key) = host.with(|mut view| {
            let (step, key) = {
                let ctl = &mut view.needs().ctl;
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
                    let ScriptLoan { own, wakes, .. } = view.needs();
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
                    let ScriptLoan { leaves, tops, .. } = view.needs();
                    for a in asks {
                        put(a, *leaves, *tops);
                    }
                    Then::Wait
                }
                Step::Settle(ask, p) => {
                    {
                        let ScriptLoan { leaves, tops, .. } = view.needs();
                        put(ask, *leaves, *tops);
                    }
                    Then::Settle(view.settle(p))
                }
                Step::SettleSee(ask, p) => {
                    let ScriptLoan {
                        leaves,
                        tops,
                        twigs,
                        ..
                    } = view.needs();
                    note(format!("call {key} sees twigs {:?}", twig_keys(twigs)));
                    put(ask, *leaves, *tops);
                    Then::SettleSee(view.settle(p))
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
                    let twigs = &view.needs().twigs;
                    note(format!("call {key} sees twigs {:?}", twig_keys(twigs)));
                });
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

// The same part is composed on its own and beside two reaction-only parts.
// The marker and row names come from the consuming composition.
macro_rules! fixture_operations {
    (operations [$($callback:tt)+] ($($state:tt)*) ($q:ty, $script:ident, $tidy:ident)) => {
        $($callback)+! {
            $($state)* => [
                scoped [$script] [$crate::driver::tests::fixture::ScriptLoan<'a>]
                    on [$crate::driver::tests::fixture::Leaf] {
                    |root, at, cx| {
                        use $crate::driver::tests::fixture::{Leaf, ScriptLoan, Top};
                        use $crate::driver::{
                            kind_operation_context, operation_context, operation_step, waker_source,
                        };
                        use $crate::structure::resolve_node;
                        let at = resolve_node(&root, at.route())?;
                        let leaf = operation_step::<Top, Leaf, _, _>(root.into_parts(), at, false)?.child;
                        let waker = waker_source(&leaf);
                        let list_pat![twigs] = leaf.children.into_read();
                        let twigs = twigs.iter().map(|(_, twig)| &twig.data.tip).collect();
                        let cx = operation_context::<$q>(cx);
                        let local = kind_operation_context::<$q, Leaf, _>(&cx);
                        let parent = kind_operation_context::<$q, Top, _>(&cx);
                        Some(ScriptLoan {
                            own: waker.component(&leaf.data.ctl),
                            ctl: &mut leaf.data.ctl,
                            wakes: local.wakes,
                            leaves: local.requests,
                            tops: parent.requests,
                            twigs,
                        })
                    }
                }
                scoped [$tidy] [$crate::driver::tests::fixture::TidyLoan<'a>]
                    on [$crate::driver::tests::fixture::Twig] {
                    |root, at, cx| {
                        use $crate::driver::tests::fixture::{Leaf, Top, TidyLoan, Twig};
                        use $crate::driver::{kind_operation_context, operation_context, operation_step};
                        use $crate::structure::resolve_node;
                        let address = resolve_node(&root, at.route())?;
                        let leaf = operation_step::<Top, Leaf, _, _>(root.into_parts(), address, false)?;
                        let twig = operation_step::<Leaf, Twig, _, _>(leaf.child, leaf.below, true)?;
                        let cx = operation_context::<$q>(cx);
                        let local = kind_operation_context::<$q, Twig, _>(&cx);
                        Some(TidyLoan {
                            tip: &twig.child.data.tip,
                            address: at.clone(),
                            key: twig.key?,
                            requests: local.requests,
                        })
                    }
                }
            ]
        }
    };
}
pub(super) use fixture_operations;

macro_rules! fixture_fields {
    ([$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [hub: $crate::driver::tests::fixture::Hub] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (leaf)) => {
        $($callback)+! { $($state)* => [ctl: $crate::driver::tests::fixture::Ctl] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (twig)) => {
        $($callback)+! { $($state)* => [tip: $crate::driver::tests::fixture::Tip] }
    };
}
pub(super) use fixture_fields;

macro_rules! fixture_components {
    (operations [$($callback:tt)+] ($($state:tt)*) ($root:ident, $leaf:ident, $twig:ident)) => {
        $($callback)+! {
            $($state)* => [
                component [FixtureHub] [HubOperation] owner [Run] state [Hub]
                    on [Top] from [$root<'a>] {
                        lend HubFields { mut hub: Hub }
                    }
                component [FixtureCtl] [CtlOperation] owner [Run] state [Ctl]
                    on [Leaf] from [$leaf<'a>] {
                        lend CtlFields {
                            mut ctl: Ctl,
                            copy wakers.ctl as own: ComponentWaker,
                            copy wakes: WakeBox<'a, Level>,
                        }
                    }
                component [FixtureTip] owner [Run] state [Tip] on [Twig] {
                    |root, at, _context| {
                        use $crate::{driver::operation_step, structure::resolve_node};
                        let address = resolve_node(&root, at.route())?;
                        let leaf = operation_step::<Top, Leaf, _, _>(root.into_parts(), address, false)?;
                        let twig = operation_step::<Leaf, Twig, _, _>(leaf.child, leaf.below, false)?;
                        Some($crate::component::ComponentView {
                            state: &mut twig.child.data.tip,
                            needs: list![&twig.data.ctl],
                        })
                    }
                }
            ]
        }
    };
}

pub(super) use fixture_components;

macro_rules! fixture_handlers {
    (operations [$($callback:tt)+] ($($state:tt)*) ($root:ident, $leaf:ident)) => {
        $($callback)+! {
            $($state)* => [
                handler [FixtureTopRequest] [FixtureTopRequestLoan] needs [List![Ref<Hub>]]
                    on [Top] from [$root<'a>] {
                        lend TopRequestFields { ref hub: Hub }
                    }
                handler [FixtureLeafRequest] [FixtureLeafRequestLoan]
                    needs [<LeafHandler as HandleRequest<Leaf, Level>>::Needs]
                    on [Leaf] from [$leaf<'a>] {
                        lend LeafRequestFields {
                            mut ctl: Ctl,
                            copy requests as leaves: RequestBox<'a, NodeRequest<Top, Leaf>>,
                            copy parent.requests as tops: RequestBox<'a, NodeRequest<Top, Top>>,
                        }
                    }
            ]
        }
    };
}

pub(super) use fixture_handlers;

macro_rules! fixture_builders {
    (operations [$($callback:tt)+] ($($state:tt)*) ($q:ty, $root:ident, $leaf:ident, $twig:ident)) => {
        $($callback)+! {
            $($state)* => [
                build root [FixtureBuildRoot] on [Top] {
                    |start, args| {
                        let own = crate::component::part_args::<Run, crate::call::PartsOf<$q>>(args)
                            .expect("the fixture composition declares Run");
                        $root::from_fields(
                            <Hub as Build<Run, crate::call::PartsOf<$q>, Top>>::build::<crate::need::EmptyPos>(
                                start, own, args, nitori_hetero::list::List0,
                            )
                        )
                    }
                }
                build child [FixtureBuildLeaf] on [Leaf] {
                    |_root, at, start, args, _context| {
                        let own = crate::component::part_args::<Run, crate::call::PartsOf<$q>>(args)
                            .expect("the fixture composition declares Run");
                        let leaf = crate::driver::child_key_step::<Top, Leaf, _>(at.route())?;
                        Some($leaf::from_fields(
                            <Ctl as Build<Run, crate::call::PartsOf<$q>, Leaf>>::build::<crate::need::EmptyPos>(
                                start, own, args, list![*leaf.key],
                            )
                        ))
                    }
                }
                build child [FixtureBuildTwig] on [Twig] {
                    |_root, at, start, args, _context| {
                        let own = crate::component::part_args::<Run, crate::call::PartsOf<$q>>(args)
                            .expect("the fixture composition declares Run");
                        let leaf = crate::driver::child_key_step::<Top, Leaf, _>(at.route())?;
                        let twig = crate::driver::child_key_step::<Leaf, Twig, _>(leaf.below)?;
                        Some($twig::from_fields(
                            <Tip as Build<Run, crate::call::PartsOf<$q>, Twig>>::build::<crate::need::EmptyPos>(
                                start, own, args, list![*twig.key],
                            )
                        ))
                    }
                }
            ]
        }
    };
}

macro_rules! fixture_external {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
                scoped leaf_requests [FixtureLeafRequests] [RequestBox<'a, NodeRequest<Top, Leaf>>]
                    on [Top] {
                        |_root, _at, context| {
                            let all = crate::driver::operation_context::<QT>(context);
                            Some(crate::driver::kind_operation_context::<QT, Leaf, _>(&all).requests)
                        }
                    }
                scoped [FixtureLeafPresent] [bool] on [Top] {
                    |root, _at, _context| {
                        let leaves = $crate::driver::child_storage_ref::<Top, Leaf, _, _>(&root);
                        Some(leaves.find(&2).is_some())
                    }
                }
                scoped [FixtureTopRequests] [RequestBox<'a, NodeRequest<Top, Top>>] on [Top] {
                    |_root, _at, context| { Some($crate::driver::root_context::<QT>(context).requests) }
                }
                scoped leaf_batch [FixtureLeafBatch] [FixtureLeafBatchLoan<'a>] on [Top] {
                    phases {
                        leaf_present => [FixtureLeafPresent],
                        requests => [FixtureTopRequests],
                        hub => [FixtureTopRequest] needs [List![Ref<Hub>]],
                    }
                }
                scoped [FixtureBatchClock] [&'a crate::need::LentClock<TestClock>] on [Top] {
                    |_root, _at, context| { Some(crate::driver::root_context::<QT>(context).clock) }
                }
                scoped [FixtureBatchBoxes] [(
                    RequestBox<'a, NodeRequest<Top, Top>>,
                    RequestBox<'a, NodeRequest<Top, Leaf>>,
                )] on [Top] {
                    |_root, _at, context| {
                        let all = crate::driver::operation_context::<QT>(context);
                        let top = crate::driver::kind_operation_context::<QT, Top, _>(&all);
                        let leaf = crate::driver::kind_operation_context::<QT, Leaf, _>(&all);
                        Some((top.requests, leaf.requests))
                    }
                }
                scoped request_batch [FixtureRequestBatch] [FixtureRequestBatchLoan<'a>] on [Top] {
                    phases {
                        clock => [FixtureBatchClock],
                        boxes => [FixtureBatchBoxes],
                        leaf => [FixtureLeafRequests],
                    }
                }
        ] }
    };
}
pub(super) use fixture_builders;

struct FixtureTopRequest;
struct FixtureLeafRequest;

/// The structure composed.
pub struct QT;

__migration_composition! {
    impl for QT: Top, List![Run], TestClock, Level;
    pub root_view FixtureRootView, FixtureRootWakers from FixtureRootStorage {
        [fixture_fields](),
    }
    pub operations FixtureOperations {
        [fixture_operations](QT, FixtureScript, FixtureTidy),
        [fixture_handlers](FixtureRootView, FixtureLeafView),
        [fixture_components](FixtureRootView, FixtureLeafView, FixtureTwigView),
        [fixture_builders](QT, FixtureRootStorage, FixtureLeafStorage, FixtureTwigStorage),
        [fixture_external](),
    }
    node_views {
        pub FixtureLeafView, FixtureLeafWakers for [Leaf] from FixtureLeafStorage
        via [[Top => Leaf; FixtureRootView]] { [fixture_fields](leaf) }
        pub FixtureTwigView, FixtureTwigWakers for [Twig] from FixtureTwigStorage
        via [[Top => Leaf; FixtureRootView] [Leaf => Twig; FixtureLeafView]] {
            [fixture_fields](twig)
        }
    }
    component_rows pub FixtureRows {
        pub FixtureRootStorage for [Top] { [fixture_fields]() }
        pub FixtureLeafStorage for [Leaf] { [fixture_fields](leaf) }
        pub FixtureTwigStorage for [Twig] { [fixture_fields](twig) }
    }
    kind_tables pub FixturePack, FixtureTables {
        root: Top [(), ()] handler [FixtureTopRequest] components [FixtureHub],
        leaf: Leaf [(), ()] handler [FixtureLeafRequest] components [FixtureCtl] build [FixtureBuildLeaf],
        twig: Twig [(), ()] handler [crate::call::NoNeeds] components [FixtureTip] build [FixtureBuildTwig],
    }
    root_build [FixtureBuildRoot]
}

impl FixturePlans for QT {
    type ScriptPlan = FixtureScript;
    type TidyPlan = FixtureTidy;
}

/// A clock for the tests.
pub fn clock() -> TestClock {
    TestClock {
        last: core::time::Duration::from_secs(10),
    }
}
