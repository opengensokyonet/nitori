//! An Under inside an At: the target of the At is the anchor of the Under.

use nitori_driver::{nitori_hetero::list_pat, structure::KeyAddress};

use crate::*;

#[test]
fn an_under_in_an_at_walks_below_the_selected_node() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .at_under(&link_at(1, 8), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, value])| (*key, value.0))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    // The selected path is the lend point's own; path 2 is not walked.
    assert_eq!(seen, [(7, 2), (8, 4)]);
    let mut seen = driver
        .operate_named()
        .at_under(&link_at(2, 9), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, value])| (*key, value.0))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(9, 5)]);
}

#[test]
fn an_under_in_an_at_leaves_the_tree_alone() {
    let mut driver = tree(&[]);
    driver
        .operate_named()
        .at_under(
            &KeyAddress::<Conn, Conn>::below::<Path, _, Link>(
                1,
                KeyAddress::<Path, Path>::child::<Link, _>(7),
            ),
            |members| members.len(),
        )
        .unwrap()
        .unwrap();
    for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
}
