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

use super::{core, fixture::*, outer, poll};
use crate::{
    component::Part,
    composition,
    driver::{Driver, OperateError, ViewField},
    export_needs,
    id::Numbered,
    need::{
        At, EachChild, Fire, Members, Mut, OwnKey, Pos, Ref, RequestBox, Requests, SequentialNeeds,
        Under, View,
    },
    part,
    react::{NodeEnding, NodeStarted, Reaction, ReactionPoint},
    request::NodeRequest,
    structure::KeyAddress,
    test_fixtures::fixtures::TestClock,
};

/// Notes the nodes added and ending, below the top.
#[derive(Numbered)]
struct Watch;
part! {
    impl<L> Part<L> for Watch {
        type Args = ();
        components [];
        reactions [
            Top: [
                NodeStarted<Leaf> => LeafStarted,
                NodeEnding<Leaf> => LeafEnding,
                ObserveLeaves => CountLeaves,
                ObserveLeaves => FinishObservation,
                InspectLeaf => WatchFromTop,
            ],
            Leaf: [
                NodeEnding<Leaf> => LeafEndingHere,
                NodeStarted<Twig> => TwigStarted,
                NodeEnding<Twig> => TwigEnding,
                InspectLeaf => WatchFromLeaf,
                AdjustLeaf => AdjustPolls,
            ],
        ];
    }
}
/// Notes the top added, and ends it.
#[derive(Numbered)]
pub struct Quit;
part! {
    impl<L> Part<L> for Quit {
        type Args = ();
        components [];
        reactions [Top: [NodeStarted<Top> => EndTopAtStart]];
    }
}

/// At the top, to a leaf added.
pub struct LeafStarted;
#[export_needs]
impl Reaction<NodeStarted<Leaf>> for LeafStarted {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("started leaf {key}"));
    }
}
/// At the top, to a leaf ending.
pub struct LeafEnding;
#[export_needs]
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
#[export_needs]
impl Reaction<NodeEnding<Leaf>> for LeafEndingHere {
    type Needs = List![OwnKey<u32>, Ref<Ctl>];
    fn run<P: Pos>(view: View<'_, Self::Needs, P>, _: ()) {
        let list_pat![key, ctl] = view;
        assert_eq!(key, ctl.key);
        note(format!("ending leaf here {key}"));
    }
}
/// At a leaf, to a twig added.
pub struct TwigStarted;
#[export_needs]
impl Reaction<NodeStarted<Twig>> for TwigStarted {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("started twig {key}"));
    }
}
/// At a leaf, to a twig ending.
pub struct TwigEnding;
#[export_needs]
impl Reaction<NodeEnding<Twig>> for TwigEnding {
    type Needs = List![OwnKey<u32>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![key] = view;
        note(format!("ending twig {key}"));
    }
}
/// At the top, to the top added: it asks the top to end.
pub struct EndTopAtStart;
#[export_needs]
impl Reaction<NodeStarted<Top>> for EndTopAtStart {
    type Needs = nitori_hetero::List![Requests<NodeRequest<Top, Top>>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let nitori_hetero::list_pat![tops] = view;
        note("started top".into());
        tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::EndSelf));
    }
}

mod quit_driver {
    use super::*;

    /// The fixture whose root ends as it starts.
    pub(super) struct QE;

    composition! {
        impl for QE: Top, TestClock, Level;
        parts [Run, Quit];
        views {
            pub(super) QuitRootView for Top;
            pub(super) QuitLeafView for Leaf under Top key u32;
            pub(super) QuitTwigView for Twig under Leaf key u32;
        }
        handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
    }
}
use quit_driver::QE;
#[derive(Numbered)]
struct ObserveLeaves;
impl crate::react::ReactionPoint for ObserveLeaves {
    type Payload<'a> = &'a str;
}

struct CountLeaves;
#[export_needs]
impl Reaction<ObserveLeaves> for CountLeaves {
    type Needs = Under<Hub, Ref<Ctl>>;
    fn run<P: Pos>(leaves: View<'_, Self::Needs, P>, tag: &str) {
        note(format!("{tag} leaves={}", leaves.len()));
    }
}

struct FinishObservation;
#[export_needs]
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
#[export_needs]
impl Reaction<InspectLeaf> for WatchFromTop {
    type Needs = Mut<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        ctl.polls += 1;
        note(format!("watch top wrote {}", ctl.polls));
    }
}

struct WatchFromLeaf;
#[export_needs]
impl Reaction<InspectLeaf> for WatchFromLeaf {
    type Needs = SequentialNeeds<List![Ref<Ctl>, Fire<AdjustLeaf>, Ref<Ctl>]>;

    fn run<P: Pos>(sequence: View<'_, Self::Needs, P>, adjustment: Option<Adjustment>) {
        let (_, sequence) = sequence.next(|ctl| note(format!("watch leaf read {}", ctl.polls)));
        if let Some(adjustment) = adjustment {
            let (_, sequence) = sequence.next(|mut firing| firing.fire(adjustment));
            sequence.next(|ctl| note(format!("watch leaf resumed {}", ctl.polls)));
        }
    }
}

struct AdjustPolls;
#[export_needs]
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
part! {
    impl<L> Part<L> for Audit {
        type Args = ();
        components [];
        reactions [Top: [InspectLeaf => AuditFromTop], Leaf: [InspectLeaf => AuditFromLeaf]];
    }
}

struct AuditFromTop;
#[export_needs]
impl Reaction<InspectLeaf> for AuditFromTop {
    type Needs = Ref<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        note(format!("audit top read {}", ctl.polls));
    }
}

struct AuditFromLeaf;
#[export_needs]
impl Reaction<InspectLeaf> for AuditFromLeaf {
    type Needs = Ref<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: Option<Adjustment>) {
        note(format!("audit leaf read {}", ctl.polls));
    }
}

mod watch_driver {
    use super::*;

    /// The fixture with the Watch part.
    pub(super) struct QW;

    composition! {
        impl for QW: Top, TestClock, Level;
        parts [Run, Watch, Audit];
        views {
            pub(super) WatchRootView for Top;
            pub(super) WatchLeafView for Leaf under Top key u32;
            pub(super) WatchTwigView for Twig under Leaf key u32;
        }
        handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
        locators {
            [Ctl] on [Leaf] => |_, _| KeyAddress::child::<Leaf, _>(3);
            [Hub] on [Top] => |_, _| KeyAddress::here();
        }
        scoped {
            inspect_at [InspectAt] on [Top] needs [At<Ctl, Fire<InspectLeaf>>];
            inspect_at_in_order [InspectAtInOrder] on [Top]
                needs [At<Ctl, SequentialNeeds<List![Ref<Ctl>, Fire<InspectLeaf>]>>];
            children_at [ChildrenAt] on [Leaf]
                needs [At<Hub, EachChild<Hub, Ctl, OwnKey<u32>>>];
            observe [ObserveLeafBatch] on [Top] needs [SequentialNeeds<List![Fire<ObserveLeaves>]>];
            reborrow_field [ReborrowField] on [Leaf] needs [SequentialNeeds<List![Ref<Ctl>, Mut<Ctl>, Ref<Ctl>]>];
            inspect [InspectLeafBatch] on [Leaf] needs [SequentialNeeds<List![
                Requests<NodeRequest<Top, Top>>, Fire<InspectLeaf>, Requests<NodeRequest<Top, Top>>
            ]>];
        }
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

    let result = d.operate_named().observe(&KeyAddress::here(), |sequence| {
        sequence
            .next(|mut firing| {
                firing.fire("short");
                Some(())
            })
            .0
    });
    assert_eq!(result, Ok(Some(Some(()))));
    assert_eq!(notes(), ["short leaves=1", "short done"]);
}

fn inspect_leaf(adjustment: Option<Adjustment>) -> (Vec<alloc::string::String>, u32) {
    let mut d = watched();
    ask(&mut d, vec![TopAsk::Add(3, vec![], Level::Low)]);
    notes();

    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(3);
    let result = d.operate_named().inspect(&at, |sequence| {
        sequence
            .skip()
            .next(|mut firing| {
                firing.fire(adjustment);
                Some(())
            })
            .0
    });
    assert_eq!(result, Ok(Some(Some(()))));
    let polls = d
        .operate(&at, |view| ViewField::<Ctl>::field(&view).polls)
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
fn at_fires_from_the_selected_leaf_in_part_then_kind_order() {
    let mut d = watched();
    ask(
        &mut d,
        vec![
            TopAsk::Add(3, vec![], Level::Low),
            TopAsk::Add(7, vec![], Level::Low),
        ],
    );
    notes();
    assert_eq!(
        d.operate_named()
            .inspect_at(&KeyAddress::here(), |mut firing| firing.fire(None)),
        Ok(Some(())),
    );
    assert_eq!(
        notes(),
        [
            "watch top wrote 1",
            "watch leaf read 1",
            "audit top read 1",
            "audit leaf read 1",
        ]
    );
    assert_eq!(
        d.operate_named()
            .inspect_at_in_order(&KeyAddress::here(), |sequence| {
                let (before, sequence) = sequence.next(|ctl| ctl.polls);
                sequence.next(|mut firing| firing.fire(None));
                before
            }),
        Ok(Some(1)),
    );
    assert_eq!(
        notes(),
        [
            "watch top wrote 2",
            "watch leaf read 2",
            "audit top read 2",
            "audit leaf read 2",
        ]
    );
    let other = KeyAddress::child::<Leaf, _>(7);
    assert_eq!(
        d.operate(&other, |view| ViewField::<Ctl>::field(&view).polls),
        Ok(Some(0))
    );
    assert_eq!(
        d.operate_named().children_at(&other, |mut scope| {
            let mut keys = Vec::new();
            scope.for_each_mut(|&key, own| {
                assert_eq!(key, own);
                keys.push(key);
            });
            keys
        }),
        Ok(Some(vec![3, 7]))
    );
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
    let result = d.operate_named().inspect(&at, |sequence| {
        let enqueue = |requests: RequestBox<'_, NodeRequest<Top, Top>>, code| {
            requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(code)));
        };
        let (before, sequence) = sequence.next(|requests| enqueue(requests, 1));
        assert_eq!(before, ());
        let (fired, sequence) = sequence.next(|mut firing| {
            firing.fire(Some(Adjustment {
                amount: 70,
                note: Some(2),
            }));
            Some(())
        });
        assert_eq!(fired, Some(()));
        let (after, _) = sequence.next(|requests| enqueue(requests, 3));
        assert_eq!(after, ());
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
/// before its components end; its calls are dropped with what ended.
#[test]
fn a_subtree_ends_children_first_each_ending_then_end_then_call_dropped() {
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
    ask(&mut d, vec![TopAsk::End(1, 7), TopAsk::End(1, 8)]);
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
            "end 1 Reason(7)",
            "top End(1, 8)",
        ]
    );
    drop(d.take_ended());
    assert_eq!(notes(), ["drop call 1"]);
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(1);
    assert_eq!(d.operate(&leaf, |_| ()), Ok(None));
}

#[test]
fn an_ending_loan_gives_each_reaction_an_owned_clone_of_the_key() {
    use alloc::rc::Rc;

    use crate::{
        driver::{Edit, HandlerFor},
        request::{HandleRequest, UndeliveredReason},
        structure::{NodeKind, SlotVec},
    };

    #[derive(Clone, PartialEq, Eq)]
    struct LinkId(Rc<u32>);

    #[derive(Numbered)]
    struct Parent;
    #[derive(Numbered)]
    struct Link;
    impl NodeKind for Parent {
        type Children = List![SlotVec<LinkId, Link>];
        type Request = LinkId;
        type Handler = AddLink;
    }
    impl NodeKind for Link {
        type Children = List![];
    }

    struct AddLink;
    #[export_needs]
    impl HandleRequest<Parent, u8> for AddLink {
        type Needs = List![];

        fn handle<P: HandlerFor<Parent, Self, u8>>(mut editor: Edit<'_, Parent, P>, key: LinkId) {
            editor.add::<Link, _>(key, ()).unwrap();
        }

        fn undelivered<R: NodeKind>(_: NodeRequest<R, Parent>, _: UndeliveredReason) {}
    }

    #[derive(Numbered)]
    struct Empty;
    part! {
        impl<L> Part<L> for Empty {
            type Args = ();
            components [];
        }
    }
    struct CloneKeys;
    composition! {
        impl for CloneKeys: Parent, TestClock, u8;
        parts [Empty];
        views {
            ParentView for Parent;
            LinkView for Link under Parent key LinkId;
        }
        handlers [Parent: AddLink];
        scoped {
            keys [Keys] on [Link] needs [SequentialNeeds<List![OwnKey<LinkId>, OwnKey<LinkId>]>];
        }
    }

    let id = Rc::new(7);
    let mut driver = Driver::<CloneKeys>::new(clock(), (), list![()], 0);
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), LinkId(id.clone())));
        })
        .unwrap()
        .unwrap();
    let before = Rc::strong_count(&id);
    let at = KeyAddress::<Parent, Parent>::child::<Link, _>(LinkId(Rc::new(7)));
    let (release, forget) = driver
        .operate_named()
        .keys(&at, |sequence| {
            let (release, remaining) = sequence.next(core::convert::identity);
            let (forget, _) = remaining.next(core::convert::identity);
            (release, forget)
        })
        .unwrap()
        .unwrap();
    // The driver also retains keys for routing. Each branch gives us one more owner.
    assert_eq!(Rc::strong_count(&id), before + 2);
    drop(driver);
    assert!(Rc::ptr_eq(&release.0, &id));
    assert!(Rc::ptr_eq(&forget.0, &id));
    assert_eq!(Rc::strong_count(&id), 3);
}

/// a: `replace` ends the node, then adds the new one: both fire. The old
/// node is dropped with what ended, after the new one was built.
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
            "end 1 Reason(5)",
            "started leaf 1",
            "top: Ok(())",
        ]
    );
    drop(d.take_ended());
    assert_eq!(notes(), ["drop call 1"]);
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
    let mut driver = watched();
    ask(&mut driver, vec![TopAsk::Add(1, vec![], Level::Low)]);
    let at = KeyAddress::<Top, Top>::child::<Leaf, _>(1);
    driver
        .operate(&at, |mut view| {
            ViewField::<Ctl>::field_mut(&mut view).polls = 1
        })
        .unwrap();

    let result = driver.operate_named().reborrow_field(&at, |sequence| {
        let (first, sequence) = sequence.next(|whole| whole.polls);
        assert_eq!(first, 1);
        let (_, sequence) = sequence.next(|whole| {
            let member = &mut whole.polls;
            *member = 2;
        });
        let (last, _) = sequence.next(|whole| whole.polls);
        assert_eq!(last, 2);
    });
    assert_eq!(result, Ok(Some(())));
}

pub(super) mod dropped_requests {
    use core::{any::Any, cell::RefCell};

    use super::*;
    use crate::{
        component::{ArgsOf, Build, Component, EndCause, PartList},
        need::OwnAddress,
        request::UndeliveredReason,
        structure::NodeKind,
    };

    #[derive(Debug, PartialEq)]
    enum Delivery {
        Top(NodeRequest<Top, Top>, UndeliveredReason),
        Leaf(NodeRequest<Top, Leaf>, UndeliveredReason),
    }

    std::thread_local! {
        static DELIVERIES: RefCell<Option<Vec<Delivery>>> = const { RefCell::new(None) };
    }

    fn observe<R: NodeKind, K: NodeKind>(
        at: &KeyAddress<R, K>,
        delivery: impl FnOnce(KeyAddress<Top, K>) -> Delivery,
    ) {
        DELIVERIES.with_borrow_mut(|deliveries| {
            if let Some(deliveries) = deliveries {
                // The handlers are generic over the root. Here the test enables
                // recording only for the composition rooted at Top.
                let at = (at as &dyn Any)
                    .downcast_ref::<KeyAddress<Top, K>>()
                    .unwrap();
                deliveries.push(delivery(at.clone()));
            }
        });
    }

    pub(in crate::driver::tests) fn observe_top<R: NodeKind>(
        request: &NodeRequest<R, Top>,
        reason: UndeliveredReason,
    ) {
        observe(&request.at, |at| {
            Delivery::Top(NodeRequest::new(at, request.request.clone()), reason)
        });
    }

    pub(in crate::driver::tests) fn observe_leaf<R: NodeKind>(
        request: &NodeRequest<R, Leaf>,
        reason: UndeliveredReason,
    ) {
        observe(&request.at, |at| {
            Delivery::Leaf(NodeRequest::new(at, request.request), reason)
        });
    }

    #[derive(Numbered)]
    struct QueueOnDrop;

    part! {
        impl<L> Part<L> for QueueOnDrop {
            type Args = ();
            components [Leaf: [QueueFromEnd]];
            reactions [Top: [NodeEnding<Leaf> => QueueFromLeafEnding, NodeEnding<Top> => QueueFromTopEnding]];
        }
    }

    struct QueueFromLeafEnding;
    #[export_needs]
    impl Reaction<NodeEnding<Leaf>> for QueueFromLeafEnding {
        type Needs = List![
            OwnAddress<KeyAddress<Top, Leaf>>,
            Requests<NodeRequest<Top, Top>>,
            Requests<NodeRequest<Top, Leaf>>,
        ];

        fn run<P: Pos>(list_pat![at, tops, leaves]: View<'_, Self::Needs, P>, _: ()) {
            tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(1)));
            leaves.push(NodeRequest::new(at, 2));
        }
    }

    struct QueueFromTopEnding;
    #[export_needs]
    impl Reaction<NodeEnding<Top>> for QueueFromTopEnding {
        type Needs = Requests<NodeRequest<Top, Top>>;

        fn run<P: Pos>(tops: View<'_, Self::Needs, P>, _: ()) {
            tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(5)));
        }
    }

    #[derive(Numbered)]
    struct QueueFromEnd;

    #[export_needs]
    impl<L: PartList<L>> Build<QueueOnDrop, L, Leaf> for QueueFromEnd {
        fn build<P: Pos>(
            _: &mut Vec<Step>,
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<QueueOnDrop, L, Leaf> for QueueFromEnd {
        type Needs = List![
            OwnAddress<KeyAddress<Top, Leaf>>,
            Requests<NodeRequest<Top, Top>>,
            Requests<NodeRequest<Top, Leaf>>,
        ];

        fn end<P: Pos>(view: View<'_, Self::Needs, P>, cause: EndCause<'_, u8>) {
            assert_eq!(cause, EndCause::Dropped);
            let list_pat![at, tops, leaves] = view;
            leaves.push(NodeRequest::new(at, 3));
            tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(4)));
        }
    }

    struct Q;
    composition! {
        impl for Q: Top, TestClock, Level;
        parts [Run, QueueOnDrop];
        views {
            RootView for Top;
            LeafView for Leaf under Top key u32;
            TwigView for Twig under Leaf key u32;
        }
        handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
    }

    /// Runs `end` on a driver with a leaf, and checks that the requests the
    /// ending actions queue come back undelivered, each once.
    fn check_requests_from_ending_actions(end: impl FnOnce(Driver<Q>)) {
        let mut driver = Driver::<Q>::new(clock(), (), list![(), ()], Level::Low);
        core(&mut driver)
            .add::<Leaf, _>(list![42], vec![], Level::Low)
            .unwrap();

        DELIVERIES.with_borrow_mut(|deliveries| *deliveries = Some(Vec::new()));
        end(driver);
        let delivered = DELIVERIES.with_borrow_mut(|deliveries| deliveries.take().unwrap());

        let root = KeyAddress::<Top, Top>::here();
        let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(42);
        let reason = UndeliveredReason::DriverDropped;
        assert_eq!(
            delivered,
            [
                Delivery::Top(NodeRequest::new(root.clone(), TopAsk::Note(1)), reason),
                Delivery::Leaf(NodeRequest::new(leaf.clone(), 2), reason),
                Delivery::Leaf(NodeRequest::new(leaf, 3), reason),
                Delivery::Top(NodeRequest::new(root.clone(), TopAsk::Note(4)), reason),
                Delivery::Top(NodeRequest::new(root, TopAsk::Note(5)), reason),
            ]
        );
        notes();
    }

    #[test]
    fn drop_reports_requests_from_ending_actions_in_queue_order() {
        check_requests_from_ending_actions(drop);
    }

    #[test]
    fn end_reports_requests_from_ending_actions_as_drop_does() {
        check_requests_from_ending_actions(|mut driver| {
            driver.end();
            drop(driver.take_ended());
        });
    }
}
