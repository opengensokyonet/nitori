//! One `#[call]` function written for any structure, composed on both and
//! polled once on each: a send beside a branch whose reaction point fires
//! the reactions of two parts.
use alloc::{string::String, vec::Vec};

use super::{
    Q1, Q2,
    calls::Sending,
    cx, host,
    link::{LinkLoans, one_address, two_address},
    noop,
};
use crate::{
    call::{RootNode, RootOf, poll_call, start_calls},
    structure::KeyAddress,
    test_fixtures::{
        fixtures::{LinkId, LinkPath, PathKey, same_on_both, tree_one_as_two, tree_two},
        parts::take_log,
    },
};

/// What a send did: the poll, the log, the link's count with its
/// recovery's congestion, and the sent records.
type Sent = (
    Option<bool>,
    Vec<String>,
    Option<(u32, Vec<u32>)>,
    Option<Vec<u64>>,
);

type State = (Option<(u32, Vec<u32>)>, Option<Vec<u64>>);

fn after_send<Q: LinkLoans>(root: &mut RootNode<Q>, at: &KeyAddress<RootOf<Q>, LinkPath>) -> State {
    let Some(fields) = Q::link_fields(root.view_root_mut(), at) else {
        return (None, None);
    };
    let recovery = fields.congestion.into_iter().map(|c| c.in_flight).collect();
    (
        Some((fields.core.rx, recovery)),
        Some(fields.sent.sent.clone()),
    )
}

#[test]
fn one_function_on_both() {
    let mut root = tree_one_as_two();
    let mut cx1 = cx::<Q1>();
    let at = nitori_hetero::list![PathKey(10), LinkId(1)];
    let nitori_hetero::list_pat![sending, _, _, _, _, _] = start_calls::<Q1, LinkPath, _>(&mut 5);
    take_log();
    let mut sending = core::pin::pin!(sending);
    let polled = poll_call::<Q1, LinkPath, Sending, _, _>(
        &mut root,
        &at,
        &mut cx1,
        sending.as_mut(),
        &mut host(0),
        &mut noop(),
    )
    .map(|p| p.is_ready());
    let log = take_log();
    let (link, sent) = after_send::<Q1>(&mut root, &one_address(PathKey(10), LinkId(1)));
    let one: Sent = (polled, log, link, sent);

    let mut root = tree_two();
    let mut cx2 = cx::<Q2>();
    let at = nitori_hetero::list![LinkId(1)];
    let nitori_hetero::list_pat![sending, _, _, _, _, _] = start_calls::<Q2, LinkPath, _>(&mut 5);
    take_log();
    let mut sending = core::pin::pin!(sending);
    let polled = poll_call::<Q2, LinkPath, Sending, _, _>(
        &mut root,
        &at,
        &mut cx2,
        sending.as_mut(),
        &mut host(0),
        &mut noop(),
    )
    .map(|p| p.is_ready());
    let log = take_log();
    let (link, sent) = after_send::<Q2>(&mut root, &two_address(LinkId(1)));
    let two: Sent = (polled, log, link, sent);

    same_on_both(
        one,
        two,
        (
            Some(true),
            [
                "RA1 count=3 congestion=1",
                "RA2 epoch=3 sent=1 count=3",
                "sent 100",
            ]
            .map(String::from)
            .to_vec(),
            Some((3, alloc::vec![3])),
            Some(alloc::vec![100]),
        ),
    );
}
