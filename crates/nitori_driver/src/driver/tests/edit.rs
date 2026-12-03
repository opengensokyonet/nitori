//! Requests handled by their kinds' handlers with edit handles: adding,
//! ending, replacing and moving children, a node ending itself, the root
//! ending the driver, and the order of what a handler puts in.
use alloc::{vec, vec::Vec};

use nitori_hetero::{list, list::List0, list_pat, position::In};

use super::{
    core,
    fixture::{
        Ask, Ctl, FixtureRootView, Leaf, Level, QT, Step, Tip, Top, TopAsk, Twig, clock, notes,
    },
    outer, poll,
};
use crate::{
    driver::{
        AddChildError, ChildEditAt, Driver, Edit, NoChildError, OperateError, ReplaceChildError,
        SerialsExhaustedError, ViewField,
    },
    request::NodeRequest,
    structure::{KeyAddress, OccupiedError, with_test_serials},
};

/// A driver with the leaves `leaves`, each with nothing to do, and the
/// notes dropped.
fn with_leaves(leaves: &[u32]) -> Driver<QT> {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    for &k in leaves {
        core(&mut d)
            .add::<Leaf, _>(nitori_hetero::list![k], vec![], Level::Low)
            .expect("the key is free");
    }
    d
}
/// The address of the leaf `k`.
fn leaf_at(k: u32) -> KeyAddress<Top, Leaf> {
    KeyAddress::<Top, Top>::child::<Leaf, _>(k)
}
/// The address of the twig `t` below the leaf `l`.
fn twig_at(l: u32, t: u32) -> KeyAddress<Top, Twig> {
    KeyAddress::<Top, Top>::below::<Leaf, _, Twig>(l, KeyAddress::<Leaf, Leaf>::child::<Twig, _>(t))
}
/// Ask the top `asks`, in order, from outside.
fn ask(d: &mut Driver<QT>, asks: Vec<TopAsk>) {
    let out = d.operate(
        &KeyAddress::here(),
        |FixtureRootView { requests: tops, .. }| {
            for a in asks {
                tops.push(NodeRequest::new(KeyAddress::here(), a));
            }
        },
    );
    assert_eq!(out, Ok(Some(())));
}
/// Ask the leaf `k` the codes `codes`, in order, from outside.
fn ask_leaf(d: &mut Driver<QT>, k: u32, codes: &[u8]) {
    let out = d
        .operate_named()
        .leaf_requests(&KeyAddress::here(), |leaves| {
            for &c in codes {
                leaves.push(NodeRequest::new(leaf_at(k), c));
            }
        });
    assert_eq!(out, Ok(Some(())));
}

#[test]
fn an_ended_child_reports_undelivered_in_the_same_batch() {
    let mut d = with_leaves(&[1]);
    ask_leaf(&mut d, 1, &[200, 201]);
    assert_eq!(
        notes(),
        [
            "leaf 1 asked 200",
            "end 1 Reason(200)",
            "leaf request 201 undelivered: EndedThisBatch",
        ],
    );
    let trace: Vec<bool> = core(&mut d).trace.iter().map(|t| t.2).collect();
    assert_eq!(trace, [true, false]);
}

#[test]
fn absent_addresses_report_no_node_in_a_later_batch() {
    let mut d = with_leaves(&[1]);
    ask_leaf(&mut d, 1, &[200]);
    notes();

    ask_leaf(&mut d, 1, &[201]);
    ask_leaf(&mut d, 2, &[7]);
    assert_eq!(
        notes(),
        [
            "leaf request 201 undelivered: NoNode",
            "leaf request 7 undelivered: NoNode",
        ],
    );
}

#[test]
fn adding_under_a_key_kept_is_refused() {
    let mut d = with_leaves(&[]);
    ask(
        &mut d,
        vec![
            TopAsk::Add(1, vec![], Level::Low),
            TopAsk::Add(1, vec![], Level::Low),
        ],
    );
    assert_eq!(
        notes(),
        [
            "top Add(1, [], Low)",
            "top: Ok(())",
            "top Add(1, [], Low)",
            "top: Err(Occupied { source: OccupiedError })"
        ]
    );
}

#[test]
fn a_node_added_runs_at_the_priority_it_was_added_with() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let add = TopAsk::Add(5, vec![], Level::High);
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::Settle(Ask::Top(add), Level::Low)],
            Level::Low,
        )
        .unwrap();
    core(&mut d)
        .add::<Leaf, _>(nitori_hetero::list![2], vec![], Level::Low)
        .unwrap();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    // the request is handled before any other call; the new leaf's call
    // runs first, at the priority it was added with; the call that
    // settled low, after the low one queued before
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "top Add(5, [], High)",
            "top: Ok(())",
            "call 5 #1",
            "call 2 #1",
            "call 1 settled",
            "call 1 #2"
        ]
    );
}

#[test]
fn a_call_settled_sees_the_node_added_before_it_settled() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let add = Ask::Top(TopAsk::AddTwig(1, 7, false));
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::SettleSee(add, Level::Low)],
            Level::Low,
        )
        .unwrap();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    // before settling the leaf has no twig; the request is handled first,
    // and the call, back from settling, reads the twig in its own lending
    assert_eq!(
        notes(),
        [
            "call 1 #1",
            "call 1 sees twigs []",
            "top AddTwig(1, 7, false)",
            "top: Ok(())",
            "call 1 sees twigs [7]",
            "call 1 settled",
            "call 1 #2"
        ]
    );
}

#[test]
fn moved_a_twig_is_the_same_node_under_another_leaf() {
    let mut d = with_leaves(&[1, 2]);
    ask(&mut d, vec![TopAsk::AddTwig(1, 7, false)]);
    let waker = d
        .operate(&twig_at(1, 7), |view| ViewField::<Tip>::waker(&view))
        .unwrap()
        .unwrap();
    notes();
    ask(
        &mut d,
        vec![
            TopAsk::Move {
                twig: 7,
                from: 1,
                to: 2,
            },
            TopAsk::Move {
                twig: 7,
                from: 1,
                to: 2,
            },
            TopAsk::Move {
                twig: 7,
                from: 2,
                to: 3,
            },
        ],
    );
    let outcomes: Vec<_> = notes()
        .into_iter()
        .filter(|n| n.starts_with("top:"))
        .collect();
    assert_eq!(
        outcomes,
        [
            "top: Ok(())",
            "top: Err(NoSource)",
            "top: Err(NoDestination)"
        ]
    );
    let at = |d: &mut Driver<QT>, l| {
        d.operate(&twig_at(l, 7), |view| ViewField::<Tip>::waker(&view))
            .unwrap()
    };
    assert_eq!(at(&mut d, 1), None);
    // the same node: its waker from before wakes it, lent where it is now
    assert_eq!(at(&mut d, 2), Some(waker));
    d.operate(&KeyAddress::here(), |FixtureRootView { wakes, .. }| {
        wakes.wake(&waker, Level::Low)
    })
    .unwrap();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert!(notes().iter().any(|n| n == "tip 7 under 2"));
    // a twig under the key at the destination: nothing moves
    ask(
        &mut d,
        vec![
            TopAsk::AddTwig(1, 7, false),
            TopAsk::Move {
                twig: 7,
                from: 1,
                to: 2,
            },
        ],
    );
    assert_eq!(
        notes().last().map(|s| s.as_str()),
        Some("top: Err(Occupied { source: OccupiedError })")
    );
    // it ends with the leaf it moved to
    ask(&mut d, vec![TopAsk::End(2, 3)]);
    assert_eq!(
        notes(),
        ["top End(2, 3)", "end twig 7 Above", "end 2 Reason(3)"]
    );
    assert_eq!(at(&mut d, 1).map(|_| ()), Some(()));
    assert_eq!(at(&mut d, 2), None);
}

#[test]
fn replaced_a_leaf_ends_then_starts_again() {
    let mut d = with_leaves(&[1]);
    ask(&mut d, vec![TopAsk::AddTwig(1, 4, false)]);
    notes();
    ask(
        &mut d,
        vec![
            TopAsk::Replace(1, vec![], 9, Level::High),
            TopAsk::Replace(6, vec![], 9, Level::High),
        ],
    );
    assert_eq!(
        notes(),
        [
            "top Replace(1, [], 9, High)",
            "end twig 4 Above",
            "end 1 Reason(9)",
            "top: Ok(())",
            "top Replace(6, [], 9, High)",
            "top: Err(NoChild { source: NoChildError })"
        ]
    );
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1"]);
}

#[test]
fn a_request_queued_before_replacement_reaches_the_new_child() {
    let mut d = with_leaves(&[1]);
    let root = KeyAddress::here();
    let result = d.operate_named().request_batch(&root, |sequence| {
        let ((), _) = sequence.skip().next(|list_pat![tops, leaves]| {
            tops.push(NodeRequest::new(
                root.clone(),
                TopAsk::Replace(1, vec![], 9, Level::High),
            ));
            leaves.push(NodeRequest::new(leaf_at(1), 200));
        });
    });
    assert_eq!(result, Ok(Some(())));
    assert_eq!(
        notes(),
        [
            "top Replace(1, [], 9, High)",
            "end 1 Reason(9)",
            "top: Ok(())",
            "leaf 1 asked 200",
            "end 1 Reason(200)",
        ],
    );
    assert_eq!(d.operate(&leaf_at(1), |_| ()), Ok(None));
}

#[test]
fn a_call_for_any_structure_ends_its_own_node_by_its_address() {
    let mut d = with_leaves(&[1]);
    ask(&mut d, vec![TopAsk::AddTwig(1, 8, true)]);
    notes();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    assert_eq!(notes(), ["call 1 #1", "tidy 8", "end twig 8 Reason(())"]);
    let gone = d.operate(&twig_at(1, 8), |view| ViewField::<Tip>::waker(&view));
    assert_eq!(gone, Ok(None));
}

#[test]
fn what_a_handler_puts_in_comes_after_what_was_put_in_before() {
    let mut d = with_leaves(&[1]);
    ask_leaf(&mut d, 1, &[150, 2]);
    assert_eq!(
        notes(),
        [
            "leaf 1 asked 150",
            "leaf 1 asked 2",
            "leaf 1 asked 50",
            "top Note(150)"
        ]
    );
}

#[test]
fn the_root_ended_the_driver_is_done() {
    let mut d = with_leaves(&[1]);
    let root = KeyAddress::here();
    let result = d.operate_named().request_batch(&root, |sequence| {
        let ((), _) = sequence.skip().next(|list_pat![tops, leaves]| {
            tops.push(NodeRequest::new(root.clone(), TopAsk::EndSelf));
            tops.push(NodeRequest::new(root.clone(), TopAsk::Note(1)));
            leaves.push(NodeRequest::new(leaf_at(1), 2));
        });
    });
    assert_eq!(result, Ok(Some(())));
    assert_eq!(
        notes(),
        [
            "top EndSelf",
            "end 1 Above",
            "end top Reason(())",
            "top request Note(1) undelivered: EndedThisBatch",
            "leaf request 2 undelivered: EndedThisBatch",
        ],
    );
    let again = d.operate(&KeyAddress::here(), |_| ());
    assert_eq!(again, Err(OperateError::Ended));
    let (_, w) = outer();
    assert!(poll(&mut d, &w).is_ready());
    drop(d);
    assert!(notes().is_empty());
}

#[test]
fn adding_after_the_last_serial_leaves_the_tree_as_it_was() {
    let mut d = with_leaves(&[]);
    with_test_serials(u64::MAX - 1, || {
        let c = core(&mut d);
        let root = c.root.ident.number;
        let mut edit = Edit::<Top, ChildEditAt<QT, In<0>>>::new(c, root, List0);

        assert_eq!(edit.add::<Leaf, _>(1, vec![]), Ok(()));
        assert_eq!(
            edit.add::<Leaf, _>(1, vec![]),
            Err(AddChildError::Occupied {
                source: OccupiedError
            }),
        );
        let exhausted = Err(AddChildError::SerialsExhausted {
            source: SerialsExhaustedError,
        });
        assert_eq!(edit.add::<Leaf, _>(2, vec![]), exhausted);
        assert_eq!(
            edit.add_at::<Leaf, _>(2, vec![Step::Pend], Level::High),
            exhausted,
        );
    });

    assert_eq!(d.operate(&leaf_at(1), |_| ()), Ok(Some(())));
    assert_eq!(d.operate(&leaf_at(2), |_| ()), Ok(None));
}

#[test]
fn replacing_without_a_serial_does_not_end_the_child_or_its_subtree() {
    let mut d = with_leaves(&[1]);
    ask(&mut d, vec![TopAsk::AddTwig(1, 8, false)]);
    let leaf = d
        .operate(&leaf_at(1), |view| ViewField::<Ctl>::waker(&view))
        .unwrap();
    let twig = d
        .operate(&twig_at(1, 8), |view| ViewField::<Tip>::waker(&view))
        .unwrap();
    notes();

    with_test_serials(u64::MAX, || {
        let c = core(&mut d);
        let root = c.root.ident.number;
        let mut edit = Edit::<Top, ChildEditAt<QT, In<0>>>::new(c, root, List0);
        let exhausted = Err(ReplaceChildError::SerialsExhausted {
            source: SerialsExhaustedError,
        });
        assert_eq!(edit.replace::<Leaf, _>(1, vec![Step::Pend], 7), exhausted);
        assert_eq!(
            edit.replace_at::<Leaf, _>(1, vec![Step::Pend], 7, Level::High),
            exhausted,
        );
        assert_eq!(
            edit.replace_at::<Leaf, _>(2, vec![], 7, Level::High),
            Err(ReplaceChildError::NoChild {
                source: NoChildError
            }),
        );
    });

    assert!(notes().is_empty());
    assert_eq!(
        d.operate(&leaf_at(1), |view| ViewField::<Ctl>::waker(&view)),
        Ok(leaf)
    );
    assert_eq!(
        d.operate(&twig_at(1, 8), |view| { ViewField::<Tip>::waker(&view) }),
        Ok(twig)
    );
}
