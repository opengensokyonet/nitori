//! An Under in the value of an Under member.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

#[test]
fn a_nested_under_walks_the_children_of_each_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .nested_links(&KeyAddress::here(), |paths| {
            paths
                .iter()
                .map(|(_, list_pat![path, links])| {
                    let mut links = links
                        .iter()
                        .map(|(_, list_pat![key, value])| (*key, value.0))
                        .collect::<Vec<_>>();
                    links.sort_unstable();
                    (*path, links)
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(1, vec![(7, 2), (8, 4)]), (2, vec![(9, 5)])]);
}

#[test]
fn a_nested_under_above_its_member_takes_the_member_as_the_lend_point() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .nested_above(&KeyAddress::here(), |mut paths| {
            paths
                .iter_mut()
                .map(|(_, list_pat![path, _, links])| {
                    let (own, other) = links.split_own();
                    (*path, own.len(), other.len())
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    // Each path counts the links below it as its own and the others as
    // other: the lend point does not matter.
    assert_eq!(seen, [(1, 2, 1), (2, 1, 2)]);
}

#[test]
fn a_nested_exclusive_under_writes_the_children_of_each_member() {
    let mut driver = tree_with_tails(&[]);
    let seen = driver
        .operate_named()
        .write_nested(&link_at(1, 8), |list_pat![note, mut links]| {
            note.0 += 5;
            let mut seen = Vec::new();
            for (_, list_pat![link, tails]) in links.iter_mut() {
                for (_, tail) in tails.iter_mut() {
                    tail.0 += 1;
                    seen.push((*link, tail.0));
                }
            }
            seen.sort_unstable();
            seen
        })
        .unwrap()
        .unwrap();
    assert_eq!(seen, [(7, 11), (7, 21), (8, 31)]);
    for (path, link, key, value) in [(1, 7, 1, 11), (1, 7, 2, 21), (1, 8, 3, 31)] {
        let tail = driver
            .operate(&tail_at(path, link, key), |view| {
                ViewField::<TailValue>::field(&view).0
            })
            .unwrap()
            .unwrap();
        assert_eq!(tail, value);
    }
    let note = driver
        .operate(&link_at(1, 8), |view| ViewField::<LinkNote>::field(&view).0)
        .unwrap()
        .unwrap();
    assert_eq!(note, 45);
}
