//! An Under in the value of an Under member.

use nitori_driver::{
    driver::ViewField,
    nitori_hetero::{list, list_pat},
};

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

#[test]
fn a_nested_under_above_a_written_member_reads_every_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .nested_above_mut(&KeyAddress::here(), |mut paths| {
            paths
                .iter_mut()
                .map(|(_, list_pat![path, mark, links])| {
                    mark.0 = 10 * *path;
                    let (own, other) = links.split_own();
                    (
                        *path,
                        own.len(),
                        other.len(),
                        own.iter().map(|(_, value)| value.0).sum::<u32>(),
                        other.iter().map(|(_, value)| value.0).sum::<u32>(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    // Each path reads all three links; the ones below it are its own.
    assert_eq!(seen, [(1, 2, 1, 6, 5), (2, 1, 2, 5, 6)]);
    assert_eq!(path_mark(&mut driver, 1), 10);
    assert_eq!(path_mark(&mut driver, 2), 20);
    // Nothing else was written.
    for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
}

#[test]
fn a_nested_under_above_a_member_lends_every_key() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .write_nested_above(&link_at(1, 8), |list_pat![report, mut paths]| {
            report.0 += 5;
            paths
                .iter_mut()
                .map(|(_, list_pat![mark, links])| {
                    mark.0 += 7;
                    [(1, 7), (1, 8), (2, 9), (2, 7)].map(|(path, link)| {
                        links.get(&list![path, link]).map(|view| {
                            let list_pat![key, value] = view;
                            assert_eq!(*key, link);
                            value.0
                        })
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    for found in &seen {
        assert_eq!(found, &[Some(2), Some(4), Some(5), None]);
    }
    assert_eq!(seen.len(), 2);
    assert_eq!(path_mark(&mut driver, 1), 7);
    assert_eq!(path_mark(&mut driver, 2), 7);
    let report = driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<Report>::field(&view).0
        })
        .unwrap()
        .unwrap();
    assert_eq!(report, 5);
    // The links keep their notes.
    for (path, link, note) in [(1, 7, 20), (1, 8, 40), (2, 9, 50)] {
        let seen = driver
            .operate(&link_at(path, link), |view| {
                ViewField::<LinkNote>::field(&view).0
            })
            .unwrap()
            .unwrap();
        assert_eq!(seen, note);
    }
}

fn path_mark(driver: &mut Driver<Q>, path: u32) -> u32 {
    driver
        .operate(&path_at(path), |view| ViewField::<PathMark>::field(&view).0)
        .unwrap()
        .unwrap()
}

#[test]
fn a_nested_under_anchored_at_its_member_writes_the_member() {
    let mut driver = tree(&[]);
    let seen = driver
        .operate_named()
        .degenerate_under(&link_at(1, 8), |list_pat![report, mut paths]| {
            report.0 += 3;
            let mut seen = Vec::new();
            for (_, list_pat![key, inner]) in paths.iter_mut() {
                inner.0 += 10 * *key;
                seen.push(*key);
            }
            seen.sort_unstable();
            seen
        })
        .unwrap()
        .unwrap();
    assert_eq!(seen, [1, 2]);
    assert_eq!(path_mark(&mut driver, 1), 10);
    assert_eq!(path_mark(&mut driver, 2), 20);
    let report = driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<Report>::field(&view).0
        })
        .unwrap()
        .unwrap();
    assert_eq!(report, 3);
    // No other node was written.
    for (path, link, value, note) in [(1, 7, 2, 20), (1, 8, 4, 40), (2, 9, 5, 50)] {
        assert_eq!(link_value(&mut driver, path, link), value);
        let seen = driver
            .operate(&link_at(path, link), |view| {
                ViewField::<LinkNote>::field(&view).0
            })
            .unwrap()
            .unwrap();
        assert_eq!(seen, note);
    }
}

#[test]
fn three_nested_unders_read_the_tails_of_each_link() {
    let mut driver = tree_with_tails(&[]);
    let seen = driver
        .operate_named()
        .three_deep(&KeyAddress::here(), |mut paths| {
            let mut seen = Vec::new();
            for (_, links) in paths.iter_mut() {
                for (_, list_pat![note, tails]) in links.iter_mut() {
                    let (own, other) = tails.split_own();
                    seen.push((
                        note.0,
                        (own.len(), own.iter().map(|(_, tail)| tail.0).sum::<u32>()),
                        (
                            other.len(),
                            other.iter().map(|(_, tail)| tail.0).sum::<u32>(),
                        ),
                    ));
                }
            }
            seen.sort_unstable();
            seen
        })
        .unwrap()
        .unwrap();
    // The tails below the link are its own, the others below its path are
    // other, and path 2 has no tails.
    assert_eq!(
        seen,
        [
            (20, (2, 30), (1, 30)),
            (40, (1, 30), (2, 30)),
            (50, (0, 0), (0, 0))
        ]
    );
}

#[test]
fn a_nested_under_above_the_anchor_of_its_enclosing_under() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .nested_above_anchor(&link_at(1, 8), |mut links| {
            links
                .iter_mut()
                .map(|(_, list_pat![key, note, paths])| {
                    let (own, other) = paths.split_own();
                    let own = own
                        .iter()
                        .map(|(_, list_pat![path, _])| *path)
                        .collect::<Vec<_>>();
                    let mut other = other
                        .iter()
                        .map(|(_, list_pat![path, _])| *path)
                        .collect::<Vec<_>>();
                    other.sort_unstable();
                    (*key, note.0, own, other)
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    // The members are the links of the lend point's path. Each takes itself
    // as the lend point of the paths below the root: its own path is own.
    assert_eq!(seen, [(7, 20, vec![1], vec![2]), (8, 40, vec![1], vec![2])]);
}
