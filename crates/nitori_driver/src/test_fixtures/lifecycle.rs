//! Lifecycle reactions on both placements of a link path.
use alloc::{string::String, vec::Vec};

use super::{fixtures::*, parts::take_log};
use crate::{
    call::{
        node_ending, node_started,
        tests::{Q1, Q2, cx},
    },
    driver::{OperationView, ViewField},
    structure::KeyAddress,
};

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|s| String::from(*s)).collect()
}

/// Starting and ending link 2 both run the reactions of the connection
/// and the link path.
#[test]
fn started_and_ending() {
    let mut root = tree_one_as_two();
    let mut context = cx::<Q1>();
    let at = nitori_hetero::list![PathKey(10), LinkId(2)];
    let started = node_started::<Q1, LinkPath, _>(&mut root, &at, &mut context);
    let ending = node_ending::<Q1, LinkPath, _>(&mut root, &at, &mut context);
    let absent = node_started::<Q1, LinkPath, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(9)],
        &mut context,
    );
    let core =
        <Q1 as OperationView<Conn1>>::view(root.view_root_mut(), &KeyAddress::here(), &mut context)
            .map(|view| ViewField::<ConnCore>::field(&view).rx);
    let one = (started, ending, absent, take_log(), core);
    let mut root = tree_two();
    let mut context = cx::<Q2>();
    let at = nitori_hetero::list![LinkId(2)];
    let started = node_started::<Q2, LinkPath, _>(&mut root, &at, &mut context);
    let ending = node_ending::<Q2, LinkPath, _>(&mut root, &at, &mut context);
    let absent =
        node_started::<Q2, LinkPath, _>(&mut root, &nitori_hetero::list![LinkId(9)], &mut context);
    let core =
        <Q2 as OperationView<Conn2>>::view(root.view_root_mut(), &KeyAddress::here(), &mut context)
            .map(|view| ViewField::<ConnCore>::field(&view).rx);
    let two = (started, ending, absent, take_log(), core);
    same_on_both(
        one,
        two,
        (
            Some(()),
            Some(()),
            None,
            lines(&[
                "started@conn 2",
                "started@link 200",
                "ending@conn 0",
                "ending@link 200",
            ]),
            Some(101),
        ),
    );
}
