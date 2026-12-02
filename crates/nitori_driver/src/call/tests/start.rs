//! A new node's calls start after its components are built, from what
//! the components left of its start, in the order of the parts and then
//! of each part's calls: the core's budget, then its waiting call, then
//! the loss part's budget.
use alloc::{string::String, vec::Vec};

use nitori_hetero::list;

use super::{
    Q1, Q2,
    calls::BudgetA,
    cx, host,
    link::{LinkLoans, one_address, two_address},
    noop,
};
use crate::{
    call::{Composition, PartsOf, build, poll_call, start_calls},
    component::ArgsOf,
    structure::{End, Node, insert},
    test_fixtures::{
        fixtures::{LinkId, LinkPath, LogicalPath, Parts, PathKey, same_on_both},
        parts::{CoreArgs, LossArgs, WatchArgs, take_log},
    },
};

pub fn args() -> ArgsOf<Parts> {
    list![CoreArgs, LossArgs { window: 4 }, WatchArgs]
}

/// What starting link 7's calls did: what they noted of the start, the
/// start after them, and the planner after the first budget's poll.
type Started = (Vec<String>, u64, Option<u64>);

#[test]
fn components_first_then_calls() {
    let mut cx1 = cx::<Q1>();
    let mut root = Q1::root(&mut (), &args());
    let data = build::<Q1, LogicalPath, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10)],
        &mut (),
        &args(),
        &mut cx1,
    )
    .expect("the root is there");
    let path = insert(
        &mut root,
        End,
        PathKey(10),
        Node::<LogicalPath, PartsOf<Q1>>::new(data),
    )
    .ok()
    .expect("the key is free");
    let at = nitori_hetero::list![PathKey(10), LinkId(7)];
    let mut start = 5;
    let data = build::<Q1, LinkPath, _>(&mut root, &at, &mut start, &args(), &mut cx1)
        .expect("the logical path is there");
    insert(
        &mut root,
        path,
        LinkId(7),
        Node::<LinkPath, PartsOf<Q1>>::new(data),
    )
    .ok()
    .expect("the key is free");
    let nitori_hetero::list_pat![_, budget_a, _, _, _, _] =
        start_calls::<Q1, LinkPath, _>(&mut start);
    let log = take_log();
    let mut budget_a = core::pin::pin!(budget_a);
    poll_call::<Q1, LinkPath, BudgetA, _, _>(
        &mut root,
        &at,
        &mut cx1,
        budget_a.as_mut(),
        &mut host(0),
        &mut noop(),
    );
    let pn = Q1::link_fields(root.view_root_mut(), &one_address(PathKey(10), LinkId(7)))
        .map(|fields| fields.planner.next_pn);
    let one: Started = (log, start, pn);

    let mut cx2 = cx::<Q2>();
    let mut root = Q2::root(&mut (), &args());
    let at = nitori_hetero::list![LinkId(7)];
    let mut start = 5;
    let data = build::<Q2, LinkPath, _>(&mut root, &at, &mut start, &args(), &mut cx2)
        .expect("the root is there");
    insert(
        &mut root,
        End,
        LinkId(7),
        Node::<LinkPath, PartsOf<Q2>>::new(data),
    )
    .ok()
    .expect("the key is free");
    let nitori_hetero::list_pat![_, budget_a, _, _, _, _] =
        start_calls::<Q2, LinkPath, _>(&mut start);
    let log = take_log();
    let mut budget_a = core::pin::pin!(budget_a);
    poll_call::<Q2, LinkPath, BudgetA, _, _>(
        &mut root,
        &at,
        &mut cx2,
        budget_a.as_mut(),
        &mut host(0),
        &mut noop(),
    );
    let pn = Q2::link_fields(root.view_root_mut(), &two_address(LinkId(7)))
        .map(|fields| fields.planner.next_pn);
    let two: Started = (log, start, pn);

    // The planner counts from the start and takes one of it; the core's
    // budget gets what is left and takes ten, the core's waiting call
    // doubles what is left after it, and the loss part's budget comes last.
    same_on_both(
        one,
        two,
        (
            ["start a 6", "start waiting 16", "start b 32"]
                .map(String::from)
                .to_vec(),
            32,
            Some(711),
        ),
    );
}
