//! Deferred reaction points: recorded by `Defer` with other borrows, run
//! by the driver at the end of the step, once for each point and node,
//! in the order first recorded, before the requests, and passed over when
//! the node ended first.
#![allow(
    dead_code,
    reason = "the generated views expose more fields than the deferral tests use"
)]

extern crate std;

use alloc::{format, string::String, vec, vec::Vec};
use core::{future::poll_fn, task::Poll};

use nitori_call::{LentAccess, call};
use nitori_hetero::{List, list, list_pat};

use super::{fixture::*, outer, poll};
use crate::{
    call::{CallFamily, CallKind, Composition, Declared, LoanNeeds},
    component::Part,
    composition,
    driver::{Driver, ViewField},
    export_needs,
    id::Numbered,
    need::{At, Defer, Deferring, Mut, OwnKey, Pos, Ref, Requests, SequentialNeeds, Under, View},
    part,
    react::{Deferred, NodeEnding, NodeStarted, Reaction, ReactionPoint},
    request::NodeRequest,
    structure::KeyAddress,
    test_fixtures::fixtures::TestClock,
};

/// The leaf's count is to be recomputed: the reactions add one to it.
#[derive(Numbered)]
pub struct Bump;
impl ReactionPoint for Bump {
    type Payload<'a> = ();
    type Timing = Deferred;
}
/// Three points whose reactions record each other, without a cycle: the
/// first records the third, the second records the first and the third.
#[derive(Numbered)]
pub struct First;
impl ReactionPoint for First {
    type Payload<'a> = ();
    type Timing = Deferred;
}
#[derive(Numbered)]
pub struct Second;
impl ReactionPoint for Second {
    type Payload<'a> = ();
    type Timing = Deferred;
}
#[derive(Numbered)]
pub struct Third;
impl ReactionPoint for Third {
    type Payload<'a> = ();
    type Timing = Deferred;
}
/// A deferred point nothing reacts to.
#[derive(Numbered)]
pub struct Quiet;
impl ReactionPoint for Quiet {
    type Payload<'a> = ();
    type Timing = Deferred;
}

/// The part that reacts to the deferred points, records them when a leaf
/// from 100 starts and ends, and pokes each leaf from a call.
#[derive(Numbered)]
struct Recompute;
part! {
    impl<L> Part<L> for Recompute {
        type Args = ();
        components [];
        calls [Leaf: [Poke]];
        reactions [
            Top: [Bump => BumpSeenAtTop],
            Leaf: [
                Bump => BumpLeaf,
                First => OnFirst,
                Second => OnSecond,
                Third => OnThird,
                NodeStarted<Leaf> => StartedDefers,
                NodeEnding<Leaf> => EndingDefers,
            ],
        ];
    }
}

/// At the top, to `Bump` at a leaf: before the leaf's own reaction.
struct BumpSeenAtTop;
#[export_needs]
impl Reaction<Bump> for BumpSeenAtTop {
    type Needs = Ref<Hub>;
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {
        note("top sees bump".into());
    }
}
/// At the leaf, to `Bump`: one more poll counted.
struct BumpLeaf;
#[export_needs]
impl Reaction<Bump> for BumpLeaf {
    type Needs = Mut<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: ()) {
        ctl.polls += 1;
        note(format!("bump {} to {}", ctl.key, ctl.polls));
    }
}
struct OnFirst;
#[export_needs]
impl Reaction<First> for OnFirst {
    type Needs = List![Ref<Ctl>, Defer<Third>];
    fn run<P: Pos>(list_pat![ctl, third]: View<'_, Self::Needs, P>, _: ()) {
        note(format!("first {}", ctl.key));
        third.defer();
    }
}
struct OnSecond;
#[export_needs]
impl Reaction<Second> for OnSecond {
    type Needs = List![Defer<First>, Ref<Ctl>, Defer<Third>];
    fn run<P: Pos>(list_pat![first, ctl, third]: View<'_, Self::Needs, P>, _: ()) {
        note(format!("second {}", ctl.key));
        first.defer();
        third.defer();
    }
}
struct OnThird;
#[export_needs]
impl Reaction<Third> for OnThird {
    type Needs = Ref<Ctl>;
    fn run<P: Pos>(ctl: View<'_, Self::Needs, P>, _: ()) {
        note(format!("third {}", ctl.key));
    }
}
/// A leaf from 100 records `Bump` at itself as it starts.
struct StartedDefers;
#[export_needs]
impl Reaction<NodeStarted<Leaf>> for StartedDefers {
    type Needs = List![OwnKey<u32>, Defer<Bump>];
    fn run<P: Pos>(list_pat![key, bump]: View<'_, Self::Needs, P>, _: ()) {
        if key >= 100 {
            note(format!("started {key} defers"));
            bump.defer();
        }
    }
}
/// A leaf from 100 records `Bump` at itself as it ends: the driver passes
/// over it, since the leaf is gone by then.
struct EndingDefers;
#[export_needs]
impl Reaction<NodeEnding<Leaf>> for EndingDefers {
    type Needs = List![OwnKey<u32>, Defer<Bump>];
    fn run<P: Pos>(list_pat![key, bump]: View<'_, Self::Needs, P>, _: ()) {
        if key >= 100 {
            note(format!("ending {key} defers"));
            bump.defer();
        }
    }
}

/// A call of every leaf: on its first poll it notes the count it sees and
/// records `Bump`; then it waits for good.
#[export_needs]
impl<Q: Composition<Root = Top, Priority = Level>> CallKind<Q, Leaf> for Poke {
    type Needs = List![Ref<Ctl>, Defer<Bump>];
    type Plan = Declared<Self>;
    type Op = Self;
    fn start(_: &mut Vec<Step>) -> Self {
        Poke::new()
    }
}
#[call]
pub async fn poke<
    W: CallFamily<C = Poke, K = Leaf, Q: Composition<Root = Top, Priority = Level>>,
>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let list_pat![ctl, bump] = view.needs();
        note(format!("poke {} sees {}", ctl.key, ctl.polls));
        bump.defer();
    });
    poll_fn(|_| Poll::<()>::Pending).await;
}

mod defer_driver {
    use super::*;

    /// The fixture with the `Recompute` part.
    pub(super) struct QD;

    composition! {
        impl for QD: Top, TestClock, Level;
        parts [Run, Recompute];
        views {
            pub(super) DeferRootView for Top;
            pub(super) DeferLeafView for Leaf under Top key u32;
            pub(super) DeferTwigView for Twig under Leaf key u32;
        }
        handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
        locators {
            [Ctl] on [Leaf] => |_, _| KeyAddress::child::<Leaf, _>(3);
        }
        scoped {
            bump_here [BumpHere] on [Leaf] needs [List![Mut<Ctl>, Defer<Bump>]];
            bump_twice [BumpTwice] on [Leaf] needs [List![Defer<Bump>, Ref<Ctl>, Defer<Bump>]];
            bump_in_order [BumpInOrder] on [Leaf]
                needs [SequentialNeeds<List![Defer<Bump>, Ref<Ctl>]>];
            bump_all [BumpAll] on [Top] needs [Under<Hub, List![Ref<Ctl>, Defer<Bump>]>];
            bump_all_mut [BumpAllMut] on [Top] needs [Under<Hub, List![Mut<Ctl>, Defer<Bump>]>];
            bump_at [BumpAt] on [Top] needs [At<Ctl, Defer<Bump>>];
            bump_at_mut [BumpAtMut] on [Top] needs [List![Mut<Hub>, At<Ctl, Defer<Bump>>]];
            first_second [FirstSecond] on [Leaf] needs [List![Defer<First>, Defer<Second>]];
            ask_then_bump [AskThenBump] on [Leaf]
                needs [List![Requests<NodeRequest<Top, Top>>, Defer<Bump>]];
            quiet [QuietHere] on [Leaf] needs [List![Ref<Ctl>, Defer<Quiet>]];
        }
    }
}
use defer_driver::{DeferRootView, QD};

/// A driver with the leaves `keys`, the notes dropped.
fn with_leaves(keys: &[u32]) -> Driver<QD> {
    let mut d = Driver::<QD>::new(clock(), (), list![(), ()], Level::Low);
    let out = d.operate(&KeyAddress::here(), |DeferRootView { requests, .. }| {
        for &k in keys {
            requests.push(NodeRequest::new(
                KeyAddress::here(),
                TopAsk::Add(k, vec![], Level::Low),
            ));
        }
    });
    assert_eq!(out, Ok(Some(())));
    notes();
    d
}
fn leaf(key: u32) -> KeyAddress<Top, Leaf> {
    KeyAddress::<Top, Top>::child::<Leaf, _>(key)
}
fn polls(d: &mut Driver<QD>, key: u32) -> u32 {
    d.operate(&leaf(key), |view| ViewField::<Ctl>::field(&view).polls)
        .unwrap()
        .expect("the leaf is present")
}

#[test]
fn a_deferred_point_runs_at_the_end_of_the_operation() {
    let mut d = with_leaves(&[3]);
    let seen = d
        .operate_named()
        .bump_here(&leaf(3), |list_pat![ctl, bump]| {
            bump.defer();
            // Recorded, not run: the reactions have not counted yet.
            assert!(notes().is_empty());
            ctl.polls
        });
    assert_eq!(seen, Ok(Some(0)));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 1"]);
    assert_eq!(polls(&mut d, 3), 1);
}

#[test]
fn a_later_branch_of_the_step_does_not_see_the_reactions() {
    let mut d = with_leaves(&[3]);
    let seen = d.operate_named().bump_in_order(&leaf(3), |sequence| {
        let ((), sequence) = sequence.next(|bump| bump.defer());
        sequence.next(|ctl| ctl.polls).0
    });
    assert_eq!(seen, Ok(Some(0)));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 1"]);
}

#[test]
fn a_point_recorded_several_times_at_a_node_runs_once() {
    let mut d = with_leaves(&[3]);
    let out = d
        .operate_named()
        .bump_twice(&leaf(3), |list_pat![bump, _ctl, again]| {
            bump.defer();
            again.defer();
            bump.defer();
            let copy: Deferring<'_, Bump> = bump;
            copy.defer();
        });
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 1"]);
    // A later step records it again: it runs again.
    let out = d
        .operate_named()
        .bump_twice(&leaf(3), |list_pat![bump, _, _]| bump.defer());
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 2"]);
}

#[test]
fn each_node_runs_once_in_the_order_first_recorded() {
    let mut d = with_leaves(&[3, 7]);
    let out = d.operate_named().bump_all(&KeyAddress::here(), |leaves| {
        let mut handles = leaves
            .iter()
            .map(|(&k, list_pat![_, b])| (k, *b))
            .collect::<Vec<_>>();
        handles.sort_by_key(|&(k, _)| core::cmp::Reverse(k));
        // 7 first, then 3, then 7 again: 7 keeps its first place.
        for (_, bump) in handles.iter().chain(&handles) {
            bump.defer();
        }
    });
    assert_eq!(out, Ok(Some(())));
    assert_eq!(
        notes(),
        [
            "top sees bump",
            "bump 7 to 1",
            "top sees bump",
            "bump 3 to 1"
        ]
    );
    let out = d
        .operate_named()
        .bump_all_mut(&KeyAddress::here(), |mut leaves| {
            for (_, list_pat![ctl, bump]) in leaves.iter_mut() {
                ctl.polls += 10;
                bump.defer();
            }
        });
    assert_eq!(out, Ok(Some(())));
    let mut log = notes();
    log.sort();
    assert_eq!(
        log,
        [
            "bump 3 to 12",
            "bump 7 to 12",
            "top sees bump",
            "top sees bump"
        ]
    );
}

#[test]
fn an_at_records_at_the_selected_node() {
    let mut d = with_leaves(&[3, 7]);
    let out = d
        .operate_named()
        .bump_at(&KeyAddress::here(), |bump| bump.defer());
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 1"]);
    let out = d
        .operate_named()
        .bump_at_mut(&KeyAddress::here(), |list_pat![_hub, bump]| bump.defer());
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["top sees bump", "bump 3 to 2"]);
    assert_eq!(polls(&mut d, 7), 0);
}

#[test]
fn points_recorded_while_running_go_last_and_can_run_again() {
    let mut d = with_leaves(&[3]);
    let out = d
        .operate_named()
        .first_second(&leaf(3), |list_pat![first, second]| {
            first.defer();
            second.defer();
        });
    assert_eq!(out, Ok(Some(())));
    // First records Third. Second records First, which ran (so it goes
    // last), and Third, which waits (so it keeps its place). The second
    // run of First records Third again, which ran by then.
    assert_eq!(
        notes(),
        ["first 3", "second 3", "third 3", "first 3", "third 3"]
    );
}

#[test]
fn deferred_points_run_before_the_requests_and_again_after_them() {
    let mut d = with_leaves(&[3]);
    let out = d
        .operate_named()
        .ask_then_bump(&leaf(3), |list_pat![tops, bump]| {
            tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::Note(1)));
            tops.push(NodeRequest::new(
                KeyAddress::here(),
                TopAsk::Add(100, vec![], Level::Low),
            ));
            bump.defer();
        });
    assert_eq!(out, Ok(Some(())));
    // The leaf 100 records Bump as it starts, in the requests: it runs
    // after them, before the step ends.
    assert_eq!(
        notes(),
        [
            "top sees bump",
            "bump 3 to 1",
            "top Note(1)",
            "top Add(100, [], Low)",
            "started 100 defers",
            "top: Ok(())",
            "top sees bump",
            "bump 100 to 1",
        ]
    );
}

#[test]
fn a_point_recorded_at_a_node_that_ends_is_passed_over() {
    let mut d = with_leaves(&[100]);
    assert_eq!(polls(&mut d, 100), 1);
    let out = d.operate(&KeyAddress::here(), |DeferRootView { requests, .. }| {
        requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::End(100, 5)));
    });
    assert_eq!(out, Ok(Some(())));
    let log = notes();
    assert!(log.contains(&String::from("ending 100 defers")), "{log:?}");
    assert!(log.iter().all(|line| !line.contains("bump")), "{log:?}");

    // Replaced, the leaf under the same key is another node: the point
    // recorded as the old one ends is passed over too, and the new one
    // records its own as it starts.
    let mut d = with_leaves(&[100]);
    let out = d.operate(&KeyAddress::here(), |DeferRootView { requests, .. }| {
        requests.push(NodeRequest::new(
            KeyAddress::here(),
            TopAsk::Replace(100, vec![], 5, Level::Low),
        ));
    });
    assert_eq!(out, Ok(Some(())));
    let log = notes();
    assert!(log.contains(&String::from("ending 100 defers")), "{log:?}");
    assert!(log.contains(&String::from("started 100 defers")), "{log:?}");
    assert_eq!(
        log.iter()
            .filter(|line| line.starts_with("bump"))
            .collect::<Vec<_>>(),
        ["bump 100 to 1"],
    );
}

#[test]
fn a_poll_of_a_call_is_a_step() {
    let mut d = with_leaves(&[3]);
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    let log = notes();
    let at = log
        .iter()
        .position(|line| line.starts_with("poke 3 sees "))
        .expect("the call was polled");
    let seen: u32 = log[at]["poke 3 sees ".len()..].parse().unwrap();
    // The call does not see the reactions; they run as its poll ends,
    // before another item.
    assert_eq!(
        log[at + 1..at + 3],
        [
            String::from("top sees bump"),
            format!("bump 3 to {}", seen + 1)
        ],
        "{log:?}",
    );
}

#[test]
fn a_point_without_reactions_records_nothing() {
    let mut d = with_leaves(&[3]);
    let out = d
        .operate_named()
        .quiet(&leaf(3), |list_pat![_ctl, quiet]| quiet.defer());
    assert_eq!(out, Ok(Some(())));
    assert!(notes().is_empty());
    assert!(super::core(&mut d).cx.deferred.is_empty());
}
