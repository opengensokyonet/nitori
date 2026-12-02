//! The driver's two reaction points, fired by the driver at the nodes it
//! adds and ends: `NodeStarted` and `NodeEnding`, in the order of adding
//! and of the ending of a subtree, by `replace`, not by a move, and at the
//! root when it ends in `Driver::new`.
//!
//! A part of its own, `Watch`, reacts and notes; the part `Run` of the
//! driver's fixture is composed beside it, so the notes of its own are the
//! ones the other tests see.
#![allow(
    dead_code,
    reason = "the generated views expose more fields than the lifecycle tests use"
)]

extern crate std;

use alloc::{format, vec, vec::Vec};

use nitori_hetero::{List, list, list_pat};

use super::{
    core,
    fixture::{
        Ctl, FixturePlans, Hub, Leaf, LeafHandler, Level, Run, Step, Tip, Top, TopAsk, Twig, clock,
        fixture_builders, fixture_components, fixture_fields, fixture_handlers, fixture_operations,
        note, notes,
    },
    outer, poll,
};
use crate::{
    component::{Build, Part},
    driver::{Driver, OperateError, ShortReaction},
    id::Numbered,
    need::{ComponentWaker, Mut, OwnKey, Pos, Ref, RequestBox, Requests, View, WakeBox},
    react::{NodeEnding, NodeStarted, Reaction, ReactionPoint, ReactsTo},
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, Share},
};

/// Notes the nodes added and ending, below the top.
#[derive(Numbered)]
struct Watch;
impl<L> Part<L> for Watch {
    type Args = ();
    type Shares = List![
        Share<
            Top,
            List![],
            List![],
            List![
                ReactsTo<NodeStarted<Leaf>, LeafStarted>,
                ReactsTo<NodeEnding<Leaf>, LeafEnding>,
                ReactsTo<ObserveLeaves, CountLeaves>,
                ReactsTo<ObserveLeaves, FinishObservation>,
                ReactsTo<InspectLeaf, WatchFromTop>,
            ],
        >,
        Share<
            Leaf,
            List![],
            List![],
            List![
                ReactsTo<NodeEnding<Leaf>, LeafEndingHere>,
                ReactsTo<NodeStarted<Twig>, TwigStarted>,
                ReactsTo<NodeEnding<Twig>, TwigEnding>,
                ReactsTo<InspectLeaf, WatchFromLeaf>,
                ReactsTo<AdjustLeaf, AdjustPolls>,
            ],
        >,
    ];
}
/// Notes the top added, and ends it.
#[derive(Numbered)]
pub struct Quit;
impl<L> Part<L> for Quit {
    type Args = ();
    type Shares = List![
        Share<Top, List![], List![], List![ReactsTo<NodeStarted<Top>, EndTopAtStart>]>,
    ];
}

/// At the top, to a leaf added.
pub struct LeafStarted;
impl Reaction<NodeStarted<Leaf>> for LeafStarted {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("started leaf {key}"));
    }
}
/// At the top, to a leaf ending.
pub struct LeafEnding;
impl Reaction<NodeEnding<Leaf>> for LeafEnding {
    type Needs = nitori_hetero::List![OwnKey<u32>, Ref<Ctl>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let nitori_hetero::list_pat![key, ctl] = view;
        assert_eq!(key, ctl.key);
        note(format!("ending leaf {key}"));
    }
}
/// At the leaf itself, before its components end.
pub struct LeafEndingHere;
impl Reaction<NodeEnding<Leaf>> for LeafEndingHere {
    type Needs = <LeafEnding as Reaction<NodeEnding<Leaf>>>::Needs;
    fn run<P: Pos>(view: View<'_, Self::Needs, P>, _: ()) {
        let list_pat![key, ctl] = view;
        assert_eq!(key, ctl.key);
        note(format!("ending leaf here {key}"));
    }
}
/// At a leaf, to a twig added.
pub struct TwigStarted;
impl Reaction<NodeStarted<Twig>> for TwigStarted {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("started twig {key}"));
    }
}
/// At a leaf, to a twig ending.
pub struct TwigEnding;
impl Reaction<NodeEnding<Twig>> for TwigEnding {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("ending twig {key}"));
    }
}
/// At the top, to the top added: it asks the top to end.
pub struct EndTopAtStart;
impl Reaction<NodeStarted<Top>> for EndTopAtStart {
    type Needs = nitori_hetero::List![Requests<NodeRequest<Top, Top>>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let nitori_hetero::list_pat![tops] = view;
        note("started top".into());
        tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::EndSelf));
    }
}

macro_rules! quit_share {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! {
            $($state)* => [
                lifecycle started [QuitAtStart] [QuitAtStartLoan] on [Top] from [QuitRootView<'a>] {
                    [EndTopAtStart] start EndTopAtStartFields output [list] {
                        copy requests: crate::need::RequestBox<'a, NodeRequest<Top, Top>>,
                    }
                }
            ]
        }
    };
}

macro_rules! empty_fields {
    ([$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [] }
    };
}

mod quit_driver {
    use super::*;
    /// The fixture whose root ends as it starts.
    pub(super) struct QE;
    pub(super) struct FixtureTopRequest;
    pub(super) struct FixtureLeafRequest;

    crate::composition! {
        impl for QE: Top, List![Run, Quit], crate::test_fixtures::fixtures::TestClock, Level;
        pub(super) root_view QuitRootView, QuitRootWakers from QuitRootStorage { [fixture_fields](), [empty_fields]() }
        pub(super) operations QuitOps {
            [quit_share](), [fixture_operations](QE, QuitScript, QuitTidy),
            [fixture_handlers](QuitRootView, QuitLeafView),
            [fixture_components](QuitRootView, QuitLeafView, QuitTwigView),
            [fixture_builders](QE, QuitRootStorage, QuitLeafStorage, QuitTwigStorage),
        }
        node_views {
            pub(super) QuitLeafView, QuitLeafWakers for [Leaf] from QuitLeafStorage
                via [[Top => Leaf; QuitRootView]] { [fixture_fields](leaf), [empty_fields]() }
            pub(super) QuitTwigView, QuitTwigWakers for [Twig] from QuitTwigStorage
                via [[Top => Leaf; QuitRootView] [Leaf => Twig; QuitLeafView]] {
                    [fixture_fields](twig), [empty_fields]()
                }
        }
        component_rows pub(super) QuitRows {
            pub(super) QuitRootStorage for [Top] { [fixture_fields](), [empty_fields]() }
            pub(super) QuitLeafStorage for [Leaf] { [fixture_fields](leaf), [empty_fields]() }
            pub(super) QuitTwigStorage for [Twig] { [fixture_fields](twig), [empty_fields]() }
        }
        kind_tables pub(super) QuitPack, QuitTables {
            root: Top [QuitAtStart, ()] handler [FixtureTopRequest] components [FixtureHub],
            leaf: Leaf [(), ()] handler [FixtureLeafRequest] components [FixtureCtl] build [FixtureBuildLeaf],
            twig: Twig [(), ()] handler [crate::call::NoNeeds] components [FixtureTip] build [FixtureBuildTwig],
        }
        root_build [FixtureBuildRoot]
    }

    impl FixturePlans for QE {
        type ScriptPlan = QuitScript;
        type TidyPlan = QuitTidy;
    }
}
use quit_driver::QE;
#[derive(Numbered)]
struct ObserveLeaves;
impl crate::react::ReactionPoint for ObserveLeaves {
    type Payload<'a> = &'a str;
}

struct CountLeaves;
impl Reaction<ObserveLeaves> for CountLeaves {
    type Needs = crate::driver::ScopedNeed<QW, Top, watch_driver::LeafCount>;
    fn run<P: Pos>(count: View<'_, Self::Needs, P>, tag: &str) {
        note(format!("{tag} leaves={count}"));
    }
}

struct FinishObservation;
impl Reaction<ObserveLeaves> for FinishObservation {
    type Needs = Ref<Hub>;
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, tag: &str) {
        note(format!("{tag} done"));
    }
}

#[derive(Numbered)]
struct InspectLeaf;
impl ReactionPoint for InspectLeaf {
    type Payload<'a> = Option<Adjustment>;
}

#[derive(Clone, Copy)]
struct Adjustment {
    amount: u32,
    note: Option<u8>,
}

#[derive(Numbered)]
struct AdjustLeaf;
impl ReactionPoint for AdjustLeaf {
    type Payload<'a> = Adjustment;
}

struct WatchFromTop;
impl Reaction<InspectLeaf> for WatchFromTop {
    type Needs = Mut<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        ctl.polls += 1;
        note(format!("watch top wrote {}", ctl.polls));
    }
}

struct WatchFromLeaf;
impl Reaction<InspectLeaf> for WatchFromLeaf {
    type Needs = List![Mut<Ctl>, Requests<NodeRequest<Top, Top>>];
    fn run<P: Pos>(
        list_pat![ctl, requests]: View<'_, Self::Needs, P>,
        adjustment: Option<Adjustment>,
    ) {
        note(format!("watch leaf read {}", ctl.polls));
        if let Some(adjustment) = adjustment {
            use watch_driver::{AdjustLeafLoan, ApplyAdjustment};

            ShortReaction::<ApplyAdjustment>::HANDLE
                .fire(AdjustLeafLoan::from_fields(&mut *ctl, requests), adjustment);
            note(format!("watch leaf resumed {}", ctl.polls));
        }
    }
}

struct AdjustPolls;
impl Reaction<AdjustLeaf> for AdjustPolls {
    type Needs = List![Mut<Ctl>, Requests<NodeRequest<Top, Top>>];
    fn run<P: Pos>(list_pat![ctl, requests]: View<'_, Self::Needs, P>, adjustment: Adjustment) {
        ctl.polls += adjustment.amount;
        note(format!("adjusted to {}", ctl.polls));
        if let Some(code) = adjustment.note {
            requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(code)));
        }
    }
}

#[derive(Numbered)]
struct Audit;
impl<L> Part<L> for Audit {
    type Args = ();
    type Shares = List![
        Share<Top, List![], List![], List![ReactsTo<InspectLeaf, AuditFromTop>]>,
        Share<Leaf, List![], List![], List![ReactsTo<InspectLeaf, AuditFromLeaf>]>,
    ];
}

struct AuditFromTop;
impl Reaction<InspectLeaf> for AuditFromTop {
    type Needs = Ref<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        note(format!("audit top read {}", ctl.polls));
    }
}

struct AuditFromLeaf;
impl Reaction<InspectLeaf> for AuditFromLeaf {
    type Needs = Ref<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        note(format!("audit leaf read {}", ctl.polls));
    }
}

macro_rules! audit_share {
    (reactions [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! {
            $($state)* => [
                [AuditFromTop] with [ReadPolls]
                [AuditFromLeaf] with [ReadPolls]
            ]
        }
    };
}

macro_rules! watch_share {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! {
            $($state)* => [
                lifecycle started [StartLeaf] [StartLeafLoan] on [Leaf] from [WatchLeafView<'a>] {
                    [LeafStarted] note LeafStartedFields { copy key: u32 }
                }
                call [EndingLeafFields] [EndingLeafShortLoan] needs [<LeafEnding as Reaction<NodeEnding<Leaf>>>::Needs]
                    on [Leaf] from [WatchLeafView<'a>] output [list] {
                        borrow EndingLeafShortFields { copy key: u32, ref ctl: Ctl }
                    }
                lifecycle ending [EndLeaf] [EndLeafLoan] on [Leaf] from_scoped {
                    [LeafEnding] with [EndingLeafFields]
                    [LeafEndingHere] with [EndingLeafFields]
                }
                scoped [LeafCount] [usize] on [Top] {
                    |root, _at, _context| {
                        let leaves = $crate::driver::child_storage_ref::<Top, Leaf, _, _>(&root);
                        Some(leaves.iter().count())
                    }
                }
                call [ObserveHub] [ObserveHubLoan] needs [Ref<Hub>]
                    on [Top] from [WatchRootView<'a>] output [scalar] {
                        borrow ObserveHubFields { ref hub: Hub }
                    }
                reaction [FireObserveLeaves] [ObserveLeavesFiring] point [ObserveLeaves]
                    on [Top] from_scoped shares { [watch_share](observers) }
                scoped observe [ObserveLeafBatch] [ObserveLeafBatchLoan<'a>] on [Top] {
                    phases { notify => [FireObserveLeaves] }
                }
                call [BorrowPolls] [BorrowPollsLoan] needs [Mut<Ctl>]
                    on [Leaf] from [WatchLeafView<'a>] output [scalar] {
                        borrow BorrowPollsFields { mut ctl: Ctl }
                    }
                call [BorrowPollsAndRequests] [BorrowPollsAndRequestsLoan]
                    needs [<WatchFromLeaf as Reaction<InspectLeaf>>::Needs]
                    on [Leaf] from [WatchLeafView<'a>] output [list] {
                        borrow BorrowPollsAndRequestsFields {
                            mut ctl: Ctl,
                            copy parent.requests: RequestBox<'a, NodeRequest<Top, Top>>,
                        }
                    }
                call [ReadPolls] [ReadPollsLoan] needs [Ref<Ctl>]
                    on [Leaf] from [WatchLeafView<'a>] output [scalar] {
                        read ReadPollsFields { ref ctl: Ctl }
                    }
                reaction [FireInspectLeaf] [InspectLeafLoan] point [InspectLeaf]
                    on [Leaf] from_scoped shares { [watch_share](inspect), [audit_share]() }
                scoped [InspectRootRequests] [RequestBox<'a, NodeRequest<Top, Top>>] on [Leaf] {
                    |_root, _at, context| { Some($crate::driver::root_context::<QW>(context).requests) }
                }
                scoped inspect [InspectLeafBatch] [InspectLeafBatchLoan<'a>] on [Leaf] {
                    phases {
                        before => [InspectRootRequests],
                        notify => [FireInspectLeaf],
                        after => [InspectRootRequests],
                    }
                }
                reaction [ApplyAdjustment] [AdjustLeafLoan] point [AdjustLeaf]
                    on [Leaf] from [WatchLeafView<'a>] {
                        [AdjustPolls] adjust AdjustLeafFields output [list] {
                            mut ctl: Ctl,
                            copy parent.requests: RequestBox<'a, NodeRequest<Top, Top>>,
                        }
                    }
                lifecycle started [StartTwig] [StartTwigLoan] on [Twig] from [WatchTwigView<'a>] {
                    [TwigStarted] note TwigStartedFields { copy key: u32 }
                }
                lifecycle ending [EndTwig] [EndTwigLoan] on [Twig] from [WatchTwigView<'a>] {
                    [TwigEnding] note TwigEndingFields { clone key: u32 }
                }
            ]
        }
    };
    (reactions [$($callback:tt)+] ($($state:tt)*) (observers)) => {
        $($callback)+! {
            $($state)* => [
                [CountLeaves] with [LeafCount]
                [FinishObservation] with [ObserveHub]
            ]
        }
    };
    (reactions [$($callback:tt)+] ($($state:tt)*) (inspect)) => {
        $($callback)+! {
            $($state)* => [
                [WatchFromTop] with [BorrowPolls]
                [WatchFromLeaf] with [BorrowPollsAndRequests]
            ]
        }
    };
}

mod watch_driver {
    use super::*;
    /// The fixture with the Watch part.
    pub(super) struct QW;
    pub(super) struct EndingLeafFields;
    pub(super) struct ObserveHub;
    struct BorrowPolls;
    struct BorrowPollsAndRequests;
    struct ReadPolls;
    pub(super) struct FixtureTopRequest;
    pub(super) struct FixtureLeafRequest;

    crate::composition! {
        impl for QW: Top, List![Run, Watch, Audit], crate::test_fixtures::fixtures::TestClock, Level;
        pub(super) root_view WatchRootView, WatchRootWakers from WatchRootStorage {
            [fixture_fields](), [empty_fields](), [empty_fields]()
        }
        pub(super) operations WatchOps {
            [watch_share](), [fixture_operations](QW, WatchScript, WatchTidy),
            [fixture_handlers](WatchRootView, WatchLeafView),
            [fixture_components](WatchRootView, WatchLeafView, WatchTwigView),
            [fixture_builders](QW, WatchRootStorage, WatchLeafStorage, WatchTwigStorage),
        }
        node_views {
            pub(super) WatchLeafView, WatchLeafWakers for [Leaf] from WatchLeafStorage key [u32]
            via [[Top => Leaf; WatchRootView]] { [fixture_fields](leaf), [empty_fields](), [empty_fields]() }
            pub(super) WatchTwigView, WatchTwigWakers for [Twig] from WatchTwigStorage key [u32]
            via [[Top => Leaf; WatchRootView] [Leaf => Twig; WatchLeafView]] {
                    [fixture_fields](twig), [empty_fields](), [empty_fields]()
            }
        }
        component_rows pub(super) WatchRows {
            pub(super) WatchRootStorage for [Top] { [fixture_fields](), [empty_fields](), [empty_fields]() }
            pub(super) WatchLeafStorage for [Leaf] { [fixture_fields](leaf), [empty_fields](), [empty_fields]() }
            pub(super) WatchTwigStorage for [Twig] { [fixture_fields](twig), [empty_fields](), [empty_fields]() }
        }
        kind_tables pub(super) WatchPack, WatchTables {
            root: Top [(), ()] handler [FixtureTopRequest] components [FixtureHub],
            leaf: Leaf [StartLeaf, EndLeaf] handler [FixtureLeafRequest] components [FixtureCtl] build [FixtureBuildLeaf],
            twig: Twig [StartTwig, EndTwig] handler [crate::call::NoNeeds] components [FixtureTip] build [FixtureBuildTwig],
        }
        root_build [FixtureBuildRoot]
    }

    impl FixturePlans for QW {
        type ScriptPlan = WatchScript;
        type TidyPlan = WatchTidy;
    }
}
use watch_driver::{QW, WatchRootView};

/// A driver with nothing but the top, the notes dropped.
fn watched() -> Driver<QW> {
    let d = Driver::<QW>::new(clock(), (), list![(), (), ()], Level::Low);
    notes();
    d
}
/// Ask the top `asks`, in order, from outside.
fn ask(d: &mut Driver<QW>, asks: Vec<TopAsk>) {
    let out = d.operate(&KeyAddress::here(), |WatchRootView { requests, .. }| {
        for a in asks {
            requests.push(NodeRequest::new(KeyAddress::here(), a));
        }
    });
    assert_eq!(out, Ok(Some(())));
}

#[test]
fn ordered_firing_reborrows_children_then_root() {
    let mut d = watched();
    ask(&mut d, vec![TopAsk::Add(3, vec![], Level::Low)]);
    notes();

    let result = d.operate_named().observe(&KeyAddress::here(), |mut plan| {
        plan.notify(|mut firing| firing.fire("short")).flatten()
    });
    assert_eq!(result, Ok(Some(Some(()))));
    assert_eq!(notes(), ["short leaves=1", "short done"]);
}

fn inspect_leaf(adjustment: Option<Adjustment>) -> (Vec<alloc::string::String>, u32) {
    let mut d = watched();
    ask(&mut d, vec![TopAsk::Add(3, vec![], Level::Low)]);
    notes();

    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(3);
    let result = d.operate_named().inspect(&at, |mut plan| {
        plan.notify(|mut firing| firing.fire(adjustment)).flatten()
    });
    assert_eq!(result, Ok(Some(Some(()))));
    let polls = d
        .operate(&at, |view| view.ctl.polls)
        .unwrap()
        .expect("the leaf is present");
    (notes(), polls)
}

#[test]
fn scoped_reactions_run_in_part_order_then_kind_order() {
    let (log, polls) = inspect_leaf(None);
    assert_eq!(
        log,
        [
            "watch top wrote 1",
            "watch leaf read 1",
            "audit top read 1",
            "audit leaf read 1",
        ],
    );
    assert_eq!(polls, 1);
}

#[test]
fn a_reaction_fires_the_second_point_before_returning() {
    let (log, polls) = inspect_leaf(Some(Adjustment {
        amount: 70,
        note: None,
    }));
    assert_eq!(
        log,
        [
            "watch top wrote 1",
            "watch leaf read 1",
            "adjusted to 71",
            "watch leaf resumed 71",
            "audit top read 71",
            "audit leaf read 71",
        ],
    );
    assert_eq!(polls, 71);
}

#[test]
fn a_reaction_enqueues_between_two_phases_of_one_batch() {
    let mut d = watched();
    ask(&mut d, vec![TopAsk::Add(3, vec![], Level::Low)]);
    notes();
    core(&mut d).trace.clear();

    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(3);
    let result = d.operate_named().inspect(&at, |mut plan| {
        let enqueue = |requests: RequestBox<'_, NodeRequest<Top, Top>>, code| {
            requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(code)));
        };
        assert_eq!(plan.before(|requests| enqueue(requests, 1)), Some(()));
        let fired = plan
            .notify(|mut firing| {
                firing.fire(Some(Adjustment {
                    amount: 70,
                    note: Some(2),
                }))
            })
            .flatten();
        assert_eq!(fired, Some(()));
        assert_eq!(plan.after(|requests| enqueue(requests, 3)), Some(()));
        assert!(notes().iter().all(|line| !line.starts_with("top Note(")));
    });
    assert_eq!(result, Ok(Some(())));
    assert_eq!(notes(), ["top Note(1)", "top Note(2)", "top Note(3)"]);
    assert_eq!(
        core(&mut d).trace,
        [(0, 0, true), (1, 0, true), (2, 0, true)]
    );
}

/// a: a node added is told to its reactions once, at the add; its call
/// runs after, on the next poll. (That its calls are woken before the
/// reaction runs is not seen from a reaction, nor from a poll: the wakes
/// a reaction makes are taken after the whole add.)
#[test]
fn a_node_added_fires_started_once() {
    let mut d = watched();
    ask(
        &mut d,
        vec![
            TopAsk::Add(1, vec![Step::Pend], Level::Low),
            TopAsk::AddTwig(1, 10, false),
        ],
    );
    assert_eq!(
        notes(),
        [
            "top Add(1, [Pend], Low)",
            "started leaf 1",
            "top: Ok(())",
            "top AddTwig(1, 10, false)",
            "started twig 10",
            "top: Ok(())",
        ]
    );
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1"]);
}

/// A subtree ends from the nodes below. At each node the reactions run
/// before its calls are dropped and its components end.
#[test]
fn a_subtree_ends_children_first_each_ending_then_call_then_end() {
    let mut d = watched();
    ask(
        &mut d,
        vec![
            TopAsk::Add(1, vec![Step::Guard], Level::Low),
            TopAsk::AddTwig(1, 10, false),
            TopAsk::AddTwig(1, 11, false),
        ],
    );
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    notes();
    ask(&mut d, vec![TopAsk::End(1, 7)]);
    assert_eq!(
        notes(),
        [
            "top End(1, 7)",
            "ending twig 10",
            "end twig 10 Above",
            "ending twig 11",
            "end twig 11 Above",
            "ending leaf 1",
            "ending leaf here 1",
            "drop call 1",
            "end 1 Reason(7)",
            "top: Ok(())",
        ]
    );
}

#[test]
fn an_ending_loan_gives_each_reaction_an_owned_clone_of_the_key() {
    use alloc::rc::Rc;

    #[derive(Clone)]
    struct LinkId(Rc<u32>);

    struct LinkView {
        key: LinkId,
    }

    crate::driver::compile_loans! {
        EndLinkLoan [ancestors LinkView] {
            release ReleaseLinkFields { clone key as link: LinkId }
            forget ForgetLinkFields { clone key: LinkId }
        }
    }

    let id = Rc::new(7);
    let mut loan = EndLinkLoan::from_view(LinkView {
        key: LinkId(id.clone()),
    });
    assert_eq!(Rc::strong_count(&id), 2);
    let release = loan.release().link;
    let forget = loan.forget().key;
    drop(loan);
    assert!(Rc::ptr_eq(&release.0, &id));
    assert!(Rc::ptr_eq(&forget.0, &id));
    assert_eq!(Rc::strong_count(&id), 3);
}

/// a: `replace` ends the node, then adds the new one: both fire.
#[test]
fn replace_fires_ending_and_started() {
    let mut d = watched();
    ask(&mut d, vec![TopAsk::Add(1, vec![Step::Guard], Level::Low)]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    notes();
    ask(&mut d, vec![TopAsk::Replace(1, vec![], 5, Level::Low)]);
    assert_eq!(
        notes(),
        [
            "top Replace(1, [], 5, Low)",
            "ending leaf 1",
            "ending leaf here 1",
            "drop call 1",
            "end 1 Reason(5)",
            "started leaf 1",
            "top: Ok(())",
        ]
    );
}

/// a: a move changes neither the node's start nor its end.
#[test]
fn a_move_fires_neither() {
    let mut d = watched();
    ask(
        &mut d,
        vec![
            TopAsk::Add(1, vec![], Level::Low),
            TopAsk::Add(2, vec![], Level::Low),
            TopAsk::AddTwig(1, 10, false),
        ],
    );
    notes();
    ask(
        &mut d,
        vec![TopAsk::Move {
            twig: 10,
            from: 1,
            to: 2,
        }],
    );
    assert_eq!(
        notes(),
        ["top Move { twig: 10, from: 1, to: 2 }", "top: Ok(())"]
    );
}

/// S3: the root ends in `Driver::new` (a reaction of one of its parts to
/// its own start asks it to): the driver is done at once.
#[test]
fn a_root_ended_in_new_is_done_at_once() {
    notes();
    let mut d = Driver::<QE>::new(clock(), (), list![(), ()], Level::Low);
    assert_eq!(
        notes(),
        ["started top", "top EndSelf", "end top Reason(())"]
    );
    let out = d.operate::<Top, _>(&KeyAddress::here(), |_| ());
    assert_eq!(out, Err(OperateError::Ended));
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    drop(d);
    assert!(notes().is_empty());
}

#[test]
fn separate_branches_reborrow_a_field_and_its_member() {
    struct Field {
        value: u32,
    }
    struct State {
        field: Field,
    }

    crate::driver::compile_loans! {
        Loan [storage State] {
            whole Whole { ref field: Field }
            member Member { mut field.value: u32 }
        }
    }

    let mut state = State {
        field: Field { value: 1 },
    };
    let mut loan = Loan::from_storage(&mut state);
    assert_eq!(loan.whole().field.value, 1);
    *loan.member().value = 2;
    assert_eq!(loan.whole().field.value, 2);
}
