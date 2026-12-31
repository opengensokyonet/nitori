//! What ended is dropped when the caller takes and drops it, or as the
//! next entry begins, or with the driver: never in the entry it ended in.
//!
//! The part `Drops` has a component at every node that notes its drop; it
//! is composed beside the fixture's part `Run`, whose components note
//! their ends and whose calls note their drops.
#![allow(
    dead_code,
    reason = "the generated views expose more fields than these tests use"
)]

extern crate std;

mod claim;

use alloc::{format, string::String, vec, vec::Vec};
use core::sync::atomic::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind};

use nitori_hetero::{List, list, list_pat};

use super::{fixture::*, outer, poll};
use crate::{
    clock::NoClock,
    component::{ArgsOf, Build, Component, EndCause, Part, PartList},
    composition,
    driver::{Driver, EndedNodes, OperateError},
    export_needs,
    id::Numbered,
    need::{OwnKey, Pos, Ref, Requests, View},
    part,
    react::{NodeStarted, Reaction},
    request::NodeRequest,
    structure::KeyAddress,
};

/// Notes its drop, as the args of a part do.
struct NotedArgs {
    /// Whether the root ends in `Driver::new`.
    ends_at_once: bool,
}
impl Drop for NotedArgs {
    fn drop(&mut self) {
        note(String::from("drop args"));
    }
}

/// The key of the leaf whose component panics when dropped.
const PANICS: u32 = 99;
/// The key of the leaf whose component panics when it ends.
const ENDS_WITH_PANIC: u32 = 98;
/// The key of the leaf whose component, when dropped, wakes the call of
/// the leaf 2 by the waker it handed out.
const WAKES: u32 = 5;

#[derive(Numbered)]
struct Drops;
part! {
    impl<L> Part<L> for Drops {
        type Args = NotedArgs;
        components [Top: [TopDrop], Leaf: [LeafDrop], Twig: [TwigDrop]];
        reactions [Top: [NodeStarted<Top> => EndAtOnce]];
    }
}

#[derive(Numbered)]
struct TopDrop {
    ends_at_once: bool,
}
impl Drop for TopDrop {
    fn drop(&mut self) {
        note(String::from("drop top"));
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Drops, L, Top> for TopDrop {
    fn build<P: Pos>(
        _: &mut (),
        args: &NotedArgs,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self {
            ends_at_once: args.ends_at_once,
        }
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Drops, L, Top> for TopDrop {}

#[derive(Numbered)]
struct LeafDrop(u32);
impl Drop for LeafDrop {
    fn drop(&mut self) {
        note(format!("drop leaf {}", self.0));
        if self.0 == WAKES {
            take_wakers(2)
                .iter()
                .for_each(core::task::Waker::wake_by_ref);
        }
        assert_ne!(self.0, PANICS, "the component panics when dropped");
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Drops, L, Leaf> for LeafDrop {
    type BuildNeeds = List![OwnKey<u32>];
    fn build<P: Pos>(
        _: &mut Vec<Step>,
        _: &NotedArgs,
        _: &ArgsOf<L>,
        list_pat![key]: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(key)
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Drops, L, Leaf> for LeafDrop {
    type Needs = List![Ref<Self>];
    fn end<P: Pos>(list_pat![me]: View<'_, Self::Needs, P>, _: EndCause<'_, u8>) {
        assert_ne!(me.0, ENDS_WITH_PANIC, "the component panics when it ends");
    }
}

#[derive(Numbered)]
struct TwigDrop(u32);
impl Drop for TwigDrop {
    fn drop(&mut self) {
        note(format!("drop twig {}", self.0));
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Drops, L, Twig> for TwigDrop {
    type BuildNeeds = List![OwnKey<u32>];
    fn build<P: Pos>(
        _: &mut bool,
        _: &NotedArgs,
        _: &ArgsOf<L>,
        list_pat![key]: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(key)
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Drops, L, Twig> for TwigDrop {}

struct EndAtOnce;
#[export_needs]
impl Reaction<NodeStarted<Top>> for EndAtOnce {
    type Needs = List![Ref<TopDrop>, Requests<NodeRequest<Top, Top>>];
    fn run<P: Pos>(list_pat![top, tops]: View<'_, Self::Needs, P>, _: ()) {
        if top.ends_at_once {
            tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::EndSelf));
        }
    }
}

struct QD;
composition! {
    impl for QD: Top, NoClock, Level;
    parts [Run, Drops];
    views {
        TopView for Top;
        LeafView for Leaf under Top key u32;
        TwigView for Twig under Leaf key u32;
    }
    handlers [Top: TopHandler, Leaf: LeafHandler, Twig: TwigHandler];
    scoped {
        ask_top [AskTop] on [Top] needs [Requests<NodeRequest<Top, Top>>];
    }
}

fn driver(ends_at_once: bool) -> Driver<QD> {
    notes();
    Driver::new(
        NoClock,
        (),
        list![(), NotedArgs { ends_at_once }],
        Level::Low,
    )
}

/// The leaf 1, whose call holds a guard, with the twigs 10 and 11; its
/// call was polled.
fn grown() -> Driver<QD> {
    let mut d = driver(false);
    ask(
        &mut d,
        [
            TopAsk::Add(1, vec![Step::Guard], Level::Low),
            TopAsk::AddTwig(1, 10, false),
            TopAsk::AddTwig(1, 11, false),
        ],
    );
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    notes();
    d
}

/// Ask the top through an external operation, noting when it runs.
fn ask(d: &mut Driver<QD>, asks: impl IntoIterator<Item = TopAsk>) {
    d.operate(&KeyAddress::here(), |view| {
        note(String::from("operate"));
        for ask in asks {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), ask));
        }
    })
    .unwrap()
    .unwrap();
}

const LEAF_ENDS: [&str; 3] = ["end twig 10 Above", "end twig 11 Above", "end 1 Reason(7)"];
const LEAF_DROPS: [&str; 4] = ["drop twig 10", "drop twig 11", "drop call 1", "drop leaf 1"];

#[test]
fn a_subtree_that_ended_in_an_operation_is_dropped_by_who_takes_it() {
    let mut d = grown();
    ask(&mut d, [TopAsk::End(1, 7)]);
    assert_eq!(notes()[2..], LEAF_ENDS);

    let ended = d.take_ended().expect("three nodes ended");
    assert_eq!(
        format!("{ended:?}"),
        "EndedNodes { nodes: 3, root: false, .. }"
    );
    assert!(d.take_ended().is_none(), "taken once");
    // out of the tree, though not dropped
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(1);
    assert_eq!(d.operate(&leaf, |_| ()), Ok(None));
    assert!(notes().is_empty(), "the next entry drops nothing taken");
    drop(ended);
    assert_eq!(notes(), LEAF_DROPS);
}

#[test]
fn a_subtree_that_ended_in_a_poll_is_dropped_by_who_takes_it() {
    let mut d = grown();
    let ends = vec![Step::Ask(vec![Ask::Top(TopAsk::End(1, 7))])];
    ask(&mut d, [TopAsk::Add(2, ends, Level::Low)]);
    assert!(d.take_ended().is_none(), "none ended");
    notes();
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let noted = notes();
    assert!(noted.ends_with(&LEAF_ENDS.map(String::from)), "{noted:?}");
    drop(d.take_ended());
    assert_eq!(notes(), LEAF_DROPS);
}

#[test]
fn nodes_not_taken_are_dropped_as_the_next_operation_begins() {
    let mut d = grown();
    ask(&mut d, [TopAsk::End(1, 7)]);
    notes();
    ask(&mut d, []);
    assert_eq!(notes(), [&LEAF_DROPS[..], &["operate"]].concat());
    assert!(d.take_ended().is_none());
}

#[test]
fn nodes_not_taken_are_dropped_as_the_next_poll_begins() {
    let mut d = grown();
    ask(
        &mut d,
        [TopAsk::Add(2, vec![], Level::Low), TopAsk::End(1, 7)],
    );
    notes();
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(notes(), [&LEAF_DROPS[..], &["call 2 #1"]].concat());
}

#[test]
fn nodes_not_taken_are_dropped_with_the_driver() {
    let mut d = grown();
    ask(&mut d, [TopAsk::End(1, 7)]);
    notes();
    drop(d);
    assert_eq!(
        notes(),
        [
            &["end top Dropped"],
            &LEAF_DROPS[..],
            &["drop top", "drop args"]
        ]
        .concat()
    );
}

/// The nodes below the root, the root and what the driver kept, in the
/// order they ended.
const TREE_DROPS: [&str; 6] = [
    "drop twig 10",
    "drop twig 11",
    "drop call 1",
    "drop leaf 1",
    "drop top",
    "drop args",
];

#[test]
fn the_tree_is_dropped_by_who_takes_it_once_the_root_ended() {
    let mut d = grown();
    ask(&mut d, [TopAsk::EndSelf]);
    assert_eq!(
        notes()[2..],
        [
            "end twig 10 Above",
            "end twig 11 Above",
            "end 1 Above",
            "end top Reason(())"
        ]
    );
    let ended = d.take_ended().expect("the root ended");
    assert_eq!(
        format!("{ended:?}"),
        "EndedNodes { nodes: 4, root: true, .. }"
    );
    assert!(d.take_ended().is_none(), "taken once");
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    assert_eq!(
        d.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Ended)
    );
    drop(d);
    assert!(notes().is_empty(), "the driver has nothing left");
    drop(ended);
    assert_eq!(notes(), TREE_DROPS);
}

#[test]
fn the_tree_that_ended_in_a_poll_is_there_once_it_is_ready() {
    let mut d = grown();
    let ends = vec![Step::Ask(vec![Ask::Top(TopAsk::EndSelf)])];
    ask(&mut d, [TopAsk::Add(2, ends, Level::Low)]);
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    let noted = notes();
    assert!(!noted.iter().any(|n| n.starts_with("drop")), "{noted:?}");
    drop(d.take_ended().expect("the root ended"));
    assert_eq!(
        notes(),
        [&LEAF_DROPS[..], &["drop leaf 2", "drop top", "drop args"]].concat()
    );
}

#[test]
fn a_tree_not_taken_is_dropped_by_the_next_poll_or_operation_or_the_driver() {
    let mut polled = grown();
    ask(&mut polled, [TopAsk::EndSelf]);
    notes();
    let (_, w) = outer();
    assert!(poll(&mut polled, &w).is_ready());
    assert_eq!(notes(), TREE_DROPS);
    assert!(polled.take_ended().is_none());

    let mut operated = grown();
    ask(&mut operated, [TopAsk::EndSelf]);
    notes();
    let refused = operated.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Ended));
    assert_eq!(notes(), TREE_DROPS);

    let mut dropped = grown();
    ask(&mut dropped, [TopAsk::EndSelf]);
    notes();
    drop(dropped);
    assert_eq!(notes(), TREE_DROPS);
}

#[test]
fn a_root_that_ended_in_new_is_there_to_take() {
    let mut d = driver(true);
    assert_eq!(notes(), ["top EndSelf", "end top Reason(())"]);
    drop(d.take_ended().expect("the root ended"));
    assert_eq!(notes(), ["drop top", "drop args"]);
}

const TREE_ENDS: [&str; 4] = [
    "end twig 10 Dropped",
    "end twig 11 Dropped",
    "end 1 Dropped",
    "end top Dropped",
];

#[test]
fn a_driver_told_to_end_ends_the_tree_as_its_drop_does_and_keeps_it_to_take() {
    let mut d = grown();
    d.end();
    assert_eq!(notes(), TREE_ENDS);
    assert_eq!(
        d.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Ended)
    );
    assert_eq!(notes(), TREE_DROPS, "not taken, dropped by the next entry");

    let mut d = grown();
    d.end();
    notes();
    let ended = d.take_ended().expect("the root ended");
    assert_eq!(
        format!("{ended:?}"),
        "EndedNodes { nodes: 4, root: true, .. }"
    );
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    drop(d);
    assert!(notes().is_empty(), "the driver has nothing left");
    drop(ended);
    assert_eq!(notes(), TREE_DROPS);
}

/// What ended before and was not taken is not dropped as `end` begins.
#[test]
fn what_ended_before_a_driver_was_told_to_end_is_taken_with_the_tree() {
    let mut d = grown();
    ask(&mut d, [TopAsk::End(1, 7)]);
    notes();
    d.end();
    assert_eq!(notes(), ["end top Dropped"]);
    drop(d.take_ended());
    assert_eq!(notes(), TREE_DROPS);
}

#[test]
fn a_driver_that_ended_keeps_its_tree_when_told_to_end() {
    let mut d = grown();
    ask(&mut d, [TopAsk::EndSelf]);
    notes();
    d.end();
    assert!(notes().is_empty());
    drop(d.take_ended().expect("the root ended"));
    assert_eq!(notes(), TREE_DROPS);
    d.end();
    assert!(d.take_ended().is_none());
}

#[test]
fn a_driver_that_panicked_ends_nothing_when_told_to_end() {
    let mut d = grown();
    let unwound = catch_unwind(AssertUnwindSafe(|| ask(&mut d, [TopAsk::Panic])));
    assert!(unwound.is_err());
    notes();
    d.end();
    assert!(d.take_ended().is_none());
    assert!(notes().is_empty(), "the tree is dropped by the next entry");
    let refused = d.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Panicked));
    let dropped = notes();
    assert!(!dropped.iter().any(|n| n.starts_with("end")), "{dropped:?}");
    assert!(dropped.contains(&String::from("drop top")), "{dropped:?}");
}

/// Whoever polls the driver learns that it is done.
#[test]
fn a_driver_told_to_end_wakes_the_last_poll() {
    let mut d = driver(false);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);
    d.end();
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    d.end();
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert!(poll(&mut d, &w).is_ready());
}

#[test]
fn an_end_that_panics_when_the_driver_is_told_to_end_stops_it() {
    let mut d = driver(false);
    ask(&mut d, [TopAsk::Add(ENDS_WITH_PANIC, vec![], Level::Low)]);
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    let before = count.0.load(Ordering::SeqCst);
    assert!(catch_unwind(AssertUnwindSafe(|| d.end())).is_err());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert!(d.take_ended().is_none());
    let refused = d.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Panicked));
}

#[test]
fn nothing_is_taken_after_a_panic() {
    let mut d = grown();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        ask(&mut d, [TopAsk::End(1, 7), TopAsk::Panic]);
    }));
    assert!(unwound.is_err());
    let noted = notes();
    assert!(
        noted.contains(&String::from("end 1 Reason(7)")),
        "{noted:?}"
    );
    assert!(d.take_ended().is_none());
    assert!(notes().is_empty(), "the tree is dropped by the next entry");
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    let dropped = notes();
    for line in TREE_DROPS {
        assert!(dropped.iter().any(|n| n == line), "{line}: {dropped:?}");
    }
    assert!(d.take_ended().is_none());
}

/// The callback is an entry as any other: it drops the tree of a driver that
/// panicked before, as it is and as a whole.
#[test]
fn a_callback_with_named_operations_after_a_panic_drops_the_tree_first() {
    let (count, w) = outer();
    let mut d = waiting(&w);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        ask(&mut d, [TopAsk::End(WAKES, 7), TopAsk::Panic]);
    }));
    assert!(unwound.is_err());
    notes();
    let before = count.0.load(Ordering::SeqCst);

    assert_eq!(
        d.with_named_operations::<()>(|_| panic!("stopped")),
        Err(OperateError::Panicked)
    );
    let noted = notes();
    for line in ["drop leaf 5", "drop leaf 2", "drop top", "drop args"] {
        assert!(noted.iter().any(|n| n == line), "{line}: {noted:?}");
    }
    assert_eq!(
        count.0.load(Ordering::SeqCst),
        before,
        "a drop in the tree wakes nobody any more"
    );

    let refused =
        d.with_named_operations(|mut operations| operations.ask_top(&KeyAddress::here(), |_| ()));
    assert_eq!(refused, Err(OperateError::Panicked));
    assert!(notes().is_empty());
}

/// The driver with the leaf 2, whose call waits for the drop of the leaf
/// `WAKES`.
fn waiting(w: &core::task::Waker) -> Driver<QD> {
    let mut d = driver(false);
    ask(
        &mut d,
        [
            TopAsk::Add(2, vec![Step::Hand(Level::Low)], Level::Low),
            TopAsk::Add(WAKES, vec![], Level::Low),
        ],
    );
    assert!(poll(&mut d, w).is_pending());
    notes();
    d
}

/// Nobody takes what ended, and only its drop wakes the call that waits: a
/// poll that ends a node is followed by another.
#[test]
fn a_call_woken_by_a_drop_goes_on_after_a_poll_that_nobody_follows() {
    let (count, w) = outer();
    let mut d = waiting(&w);
    let ends = vec![Step::Ask(vec![Ask::Top(TopAsk::End(WAKES, 7))])];
    ask(&mut d, [TopAsk::Add(3, ends, Level::Low)]);
    let before = count.0.load(Ordering::SeqCst);
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    notes();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(notes(), ["drop leaf 5", "call 2 #2"]);
    let before = count.0.load(Ordering::SeqCst);
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(count.0.load(Ordering::SeqCst), before, "nothing more ended");
}

#[test]
fn a_call_woken_by_a_drop_goes_on_after_an_operation() {
    let (count, w) = outer();
    let mut d = waiting(&w);
    let before = count.0.load(Ordering::SeqCst);
    ask(&mut d, [TopAsk::End(WAKES, 7)]);
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    notes();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(notes(), ["drop leaf 5", "call 2 #2"]);
}

#[test]
fn a_call_woken_by_a_drop_outside_the_driver_wakes_it() {
    let (count, w) = outer();
    let mut d = waiting(&w);
    ask(&mut d, [TopAsk::End(WAKES, 7)]);
    let ended = d.take_ended();
    let before = count.0.load(Ordering::SeqCst);
    drop(ended);
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    notes();
    assert!(poll(&mut d, &w).is_pending());
    assert_eq!(notes(), ["call 2 #2"]);
}

/// The waker of the last poll goes with the tree when an operation or
/// `end` ended the root: it is not dropped in the entry.
#[test]
fn the_outer_waker_is_dropped_with_the_tree() {
    let ends: [fn(&mut Driver<QD>); 2] = [|d| ask(d, [TopAsk::EndSelf]), Driver::end];
    for end in ends {
        let (count, w) = outer();
        let mut d = grown();
        assert!(poll(&mut d, &w).is_pending());
        drop(w);
        end(&mut d);
        assert!(alloc::sync::Arc::strong_count(&count) > 1);
        drop(d.take_ended());
        assert_eq!(alloc::sync::Arc::strong_count(&count), 1);
    }
}

/// The waker of the last poll is woken once by an entry that panicked, and is
/// not dropped in it: it stays with the tree.
#[test]
fn the_outer_waker_is_kept_when_an_entry_panics() {
    type Entry = fn(&mut Driver<QD>);
    let entries: [(&str, Entry); 6] = [
        ("end", Driver::end),
        ("operate", |d| ask(d, [TopAsk::Panic])),
        ("lend", |d| {
            let _ = d.lend::<_, Ref<Hub>, ()>(&KeyAddress::here(), |_| panic!("lend"));
        }),
        ("operation", |d| {
            let _ = d
                .operate_named()
                .ask_top(&KeyAddress::here(), |_| -> () { panic!("operation") });
        }),
        ("callback", |d| {
            let _ = d.with_named_operations(|_| panic!("callback"));
        }),
        ("operation in a callback", |d| {
            let _ = d.with_named_operations(|mut operations| {
                let _ = operations.ask_top(&KeyAddress::here(), |_| -> () { panic!("operation") });
            });
        }),
    ];
    for (name, entry) in entries {
        let mut d = driver(false);
        let (count, w) = outer();
        assert!(poll(&mut d, &w).is_pending());
        drop(w);
        ask(&mut d, [TopAsk::Add(ENDS_WITH_PANIC, vec![], Level::Low)]);
        let before = count.0.load(Ordering::SeqCst);
        let kept = alloc::sync::Arc::strong_count(&count);
        assert!(
            catch_unwind(AssertUnwindSafe(|| entry(&mut d))).is_err(),
            "{name}"
        );
        assert_eq!(count.0.load(Ordering::SeqCst), before + 1, "{name}");
        assert_eq!(alloc::sync::Arc::strong_count(&count), kept, "{name}");
        assert_eq!(
            d.operate(&KeyAddress::here(), |_| ()),
            Err(OperateError::Panicked)
        );
        drop(d);
        assert_eq!(alloc::sync::Arc::strong_count(&count), 1, "{name}");
        assert_eq!(count.0.load(Ordering::SeqCst), before + 1, "{name}");
    }
}

#[test]
fn a_replaced_node_is_dropped_after_the_new_one_was_built() {
    let mut d = grown();
    ask(&mut d, [TopAsk::Replace(1, vec![], 5, Level::Low)]);
    let noted = notes();
    assert!(noted.ends_with(&[String::from("top: Ok(())")]), "{noted:?}");
    assert!(!noted.iter().any(|n| n.starts_with("drop")), "{noted:?}");
    drop(d.take_ended());
    assert_eq!(notes(), LEAF_DROPS);
}

#[test]
fn nodes_not_taken_are_dropped_as_a_loan_or_an_operation_on_no_node_begins() {
    let mut lent = grown();
    ask(&mut lent, [TopAsk::End(1, 7)]);
    notes();
    let hub = lent.lend::<_, Ref<Hub>, _>(&KeyAddress::here(), |_| note(String::from("lent")));
    assert_eq!(hub, Ok(Some(())));
    assert_eq!(notes(), [&LEAF_DROPS[..], &["lent"]].concat());

    let mut absent = grown();
    ask(&mut absent, [TopAsk::End(1, 7)]);
    notes();
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(1);
    assert_eq!(absent.operate(&leaf, |_| ()), Ok(None));
    assert_eq!(notes(), LEAF_DROPS);
}

/// The leaf whose drop panics ended, not taken.
fn about_to_panic() -> Driver<QD> {
    let mut d = driver(false);
    ask(
        &mut d,
        [
            TopAsk::Add(PANICS, vec![], Level::Low),
            TopAsk::End(PANICS, 7),
        ],
    );
    d
}

#[test]
fn a_drop_that_panics_as_a_poll_or_a_callback_begins_stops_the_driver() {
    let mut polled = about_to_panic();
    let (_, w) = outer();
    let unwound = catch_unwind(AssertUnwindSafe(|| poll(&mut polled, &w)));
    assert!(unwound.is_err());
    let refused = polled.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Panicked));

    let mut called = about_to_panic();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _ = called.with_named_operations(|_| unreachable!("the callback does not run"));
    }));
    assert!(unwound.is_err());
    let refused = called.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Panicked));
}

/// Taken, a node's drop panics outside the driver, which goes on; so does
/// a driver whose root ended before, as one that ended.
#[test]
fn a_drop_that_panics_outside_an_entry_or_after_the_root_leaves_the_driver_as_it_is() {
    let mut taken = about_to_panic();
    let ended = taken.take_ended();
    assert!(catch_unwind(AssertUnwindSafe(|| drop(ended))).is_err());
    assert_eq!(taken.operate(&KeyAddress::here(), |_| ()), Ok(Some(())));

    let mut done = driver(false);
    ask(
        &mut done,
        [TopAsk::Add(PANICS, vec![], Level::Low), TopAsk::EndSelf],
    );
    notes();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        done.operate(&KeyAddress::here(), |_| ())
    }));
    assert!(unwound.is_err());
    assert_eq!(notes(), ["drop leaf 99", "drop top", "drop args"]);
    let refused = done.operate(&KeyAddress::here(), |_| ());
    assert_eq!(refused, Err(OperateError::Ended));
}

/// The leaf whose drop panics ended first, then a leaf with a twig, and
/// another leaf.
fn panics_first() -> Driver<QD> {
    let mut d = driver(false);
    ask(
        &mut d,
        [
            TopAsk::Add(PANICS, vec![], Level::Low),
            TopAsk::Add(1, vec![], Level::Low),
            TopAsk::AddTwig(1, 10, false),
            TopAsk::Add(2, vec![], Level::Low),
        ],
    );
    d
}

/// The nodes left keep their order, before what the driver keeps of the
/// root and for itself.
#[test]
fn a_drop_that_panics_leaves_the_other_drops_in_order() {
    let nodes = ["drop leaf 99", "drop twig 10", "drop leaf 1", "drop leaf 2"];

    let mut d = panics_first();
    d.end();
    notes();
    let ended = d.take_ended();
    assert!(catch_unwind(AssertUnwindSafe(|| drop(ended))).is_err());
    assert_eq!(notes(), [&nodes[..], &["drop top", "drop args"]].concat());

    // below a root that lives on: taken, and as the next entry begins
    let end_leaves = [PANICS, 1, 2].map(|key| TopAsk::End(key, 7));
    let mut d = panics_first();
    ask(&mut d, end_leaves);
    notes();
    let ended = d.take_ended();
    assert!(catch_unwind(AssertUnwindSafe(|| drop(ended))).is_err());
    assert_eq!(notes(), nodes);

    let end_leaves = [PANICS, 1, 2].map(|key| TopAsk::End(key, 7));
    let mut d = panics_first();
    ask(&mut d, end_leaves);
    notes();
    assert!(catch_unwind(AssertUnwindSafe(|| ask(&mut d, []))).is_err());
    assert_eq!(notes(), nodes);
    drop(d);
    assert_eq!(notes(), ["drop top", "drop args"]);
}

/// What ended is behind a pointer: a driver is moved for little.
#[test]
fn a_driver_stays_small() {
    assert!(size_of::<Driver<QD>>() <= 4 * size_of::<usize>());
}

/// A component that panics when dropped as an entry begins stops the
/// driver, as any panic in an entry does.
#[test]
fn a_drop_that_panics_as_an_entry_begins_stops_the_driver() {
    let mut d = grown();
    let (count, w) = outer();
    assert!(poll(&mut d, &w).is_pending());
    ask(
        &mut d,
        [
            TopAsk::Add(PANICS, vec![], Level::Low),
            TopAsk::End(PANICS, 7),
        ],
    );
    notes();
    let before = count.0.load(Ordering::SeqCst);
    let unwound = catch_unwind(AssertUnwindSafe(|| ask(&mut d, [])));
    assert!(unwound.is_err());
    assert_eq!(notes(), ["drop leaf 99"], "the operation did not run");
    assert_eq!(count.0.load(Ordering::SeqCst), before + 1);
    assert_eq!(
        d.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Panicked)
    );
}

/// A callback with the named operations is one entry: what ends in one
/// operation is still there to take after the callback.
#[test]
fn what_ended_in_a_callback_with_named_operations_is_dropped_after_it() {
    let mut d = grown();
    ask(
        &mut d,
        [TopAsk::Add(2, vec![], Level::Low), TopAsk::End(1, 7)],
    );
    notes();
    d.with_named_operations(|mut operations| {
        note(String::from("callback"));
        for ask in [TopAsk::End(2, 8), TopAsk::EndSelf] {
            operations
                .ask_top(&KeyAddress::here(), |tops| {
                    tops.push(NodeRequest::new(KeyAddress::here(), ask));
                })
                .unwrap()
                .unwrap();
        }
        let refused = operations.ask_top(&KeyAddress::here(), |_| ());
        assert_eq!(refused, Err(OperateError::Ended));
    })
    .unwrap();
    assert_eq!(
        notes(),
        [
            &LEAF_DROPS[..],
            &[
                "callback",
                "top End(2, 8)",
                "end 2 Reason(8)",
                "top EndSelf",
                "end top Reason(())",
            ]
        ]
        .concat()
    );
    drop(d.take_ended().expect("the leaf 2 and the root ended"));
    assert_eq!(notes(), ["drop leaf 2", "drop top", "drop args"]);
}

/// The driver goes on as before after the callback.
#[test]
fn an_operation_after_the_callback_drops_what_ended_in_it() {
    let mut d = grown();
    d.with_named_operations(|mut operations| {
        operations
            .ask_top(&KeyAddress::here(), |tops| {
                tops.push(NodeRequest::new(KeyAddress::here(), TopAsk::End(1, 7)));
            })
            .unwrap()
            .unwrap();
    })
    .unwrap();
    notes();
    ask(&mut d, []);
    assert_eq!(notes(), [&LEAF_DROPS[..], &["operate"]].concat());
}

#[cfg(feature = "std")]
#[test]
fn what_ended_is_send_as_the_driver_is() {
    fn send<T: Send>() {}
    send::<EndedNodes<QT>>();
    send::<EndedNodes<crate::call::tests::Q1>>();
}

#[test]
fn deferred_runs_five_stages_in_order() {
    use crate::host::Deferred;
    use alloc::{sync::Arc, task::Wake};
    use core::task::Waker;

    struct Record(&'static str);
    impl Wake for Record {
        fn wake(self: Arc<Self>) {
            note(self.0.into());
        }
    }

    let mut tree = driver(false);
    ask(
        &mut tree,
        [TopAsk::Add(1, vec![], Level::Low), TopAsk::End(1, 7)],
    );
    let mut deferred = Deferred::with_wakes_capacity(3);
    deferred
        .wakes()
        .wake(Waker::from(Arc::new(Record("waiter"))));
    deferred
        .outer()
        .branch(Waker::from(Arc::new(Record("outer"))));
    deferred.push_ended(tree.take_ended().unwrap());
    deferred.retire_tree(tree);
    deferred.later().defer(|| note("later".into()));
    notes();
    deferred.release();
    assert_eq!(
        notes(),
        [
            "later",
            "drop leaf 1",
            "end top Dropped",
            "drop top",
            "drop args",
            "outer",
            "waiter"
        ]
    );
}

#[test]
fn host_collects_constructor_and_intermediate_ended_nodes() {
    use crate::host::{DriverHost, Termination};
    use core::cell::RefCell;
    let stopped = DriverHost::new(driver(true), ());
    assert_eq!(stopped.termination(), Some(Termination::Completed));
    assert!(notes().iter().any(|line| line == "drop top"));

    let state = RefCell::new(DriverHost::new(grown(), ()));
    let _claim = DriverHost::claim(&state).unwrap();
    DriverHost::transact(&state, |tx| {
        tx.with_named_operations(|mut ops| {
            ops.ask_top(&KeyAddress::here(), |requests| {
                requests.push(NodeRequest::new(KeyAddress::here(), TopAsk::End(1, 7)));
            })
            .unwrap()
            .unwrap();
        })
        .unwrap();
        tx.operate(&KeyAddress::here(), |_| ()).unwrap().unwrap();
        assert_eq!(
            notes(),
            [
                "top End(1, 7)",
                "end twig 10 Above",
                "end twig 11 Above",
                "end 1 Reason(7)"
            ]
        );
    });
    assert_eq!(notes(), LEAF_DROPS);
}
