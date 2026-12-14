//! Routes of one anchor that share their first edge and part below it: one
//! walk takes the shared part, and the closure of its members walks the rest
//! of each route, so the keys of those members start with the shared keys.

use nitori_driver::{
    driver::ViewField,
    need::OwnSplit,
    nitori_hetero::{list, list_pat},
};

use crate::*;

fn path_mark(driver: &mut Driver<Q>, path: u32) -> u32 {
    driver
        .operate(&path_at(path), |view| ViewField::<PathMark>::field(&view).0)
        .unwrap()
        .unwrap()
}

fn link_note(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&link_at(path, key), |view| {
            ViewField::<LinkNote>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

fn stamp_value(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&stamp_at(path, key), |view| {
            ViewField::<StampValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

fn tail_value(driver: &mut Driver<Q>, path: u32, link: u32, key: u32) -> u32 {
    driver
        .operate(&tail_at(path, link, key), |view| {
            ViewField::<TailValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

#[test]
fn a_member_and_the_members_below_it_are_walked_together() {
    let mut driver = tree_with_stamps(&[]);
    let (paths, links) = driver
        .operate_named()
        .fork_member_and_below(&KeyAddress::here(), |list_pat![mut paths, mut links]| {
            for (_, list_pat![key, mark]) in paths.iter_mut() {
                mark.0 = 10 + *key;
            }
            for (_, list_pat![key, value]) in links.iter_mut() {
                value.0 += 100 * *key;
            }
            (paths.len(), links.len())
        })
        .unwrap()
        .unwrap();
    assert_eq!((paths, links), (2, 3));
    for (path, mark) in [(1, 11), (2, 12)] {
        assert_eq!(path_mark(&mut driver, path), mark);
    }
    for (path, link, value) in [(1, 7, 702), (1, 8, 804), (2, 9, 905)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    // Nothing else was written.
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    assert_eq!(stamp_value(&mut driver, 1, 5), 50);
}

#[test]
fn the_members_below_a_member_are_found_by_their_whole_key() {
    let mut driver = tree(&[]);
    driver
        .operate_named()
        .fork_member_and_below(&KeyAddress::here(), |list_pat![paths, mut links]| {
            assert_eq!(paths.len(), 2);
            for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
                let member = links
                    .get_mut(&list![path, link])
                    .expect("each link is under its path's key");
                let list_pat![key, borrowed] = member;
                assert_eq!((*key, borrowed.0), (link, value));
            }
            assert!(links.get(&list![2, 7]).is_none());
        })
        .unwrap()
        .unwrap();
}

#[test]
fn a_fork_on_the_lend_route_writes_the_rows_of_the_route() {
    let mut driver = tree_with_stamps(&[]);
    let (links, stamps) = driver
        .operate_named()
        .fork_on_route(
            &link_at(1, 7),
            |list_pat![note, path, mut links, mut stamps]| {
                note.0 += 1;
                path.0 += 2;
                links
                    .iter_mut()
                    .for_each(|(_, list_pat![key, value])| value.0 += *key);
                stamps
                    .iter_mut()
                    .for_each(|(_, list_pat![key, value])| value.0 += *key);
                (links.len(), stamps.len())
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!((links, stamps), (3, 3));
    assert_eq!(link_note(&mut driver, 1, 7), 21);
    // The other links keep their notes: only the lend point's row is lent.
    assert_eq!(link_note(&mut driver, 1, 8), 40);
    assert_eq!(link_note(&mut driver, 2, 9), 50);
    assert_eq!(path_mark(&mut driver, 1), 2);
    assert_eq!(path_mark(&mut driver, 2), 0);
    for (path, link, value) in [(1, 7, 9), (1, 8, 12), (2, 9, 14)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    for (path, key, value) in [(1, 5, 55), (1, 6, 66), (2, 5, 505)] {
        assert_eq!(stamp_value(&mut driver, path, key), value);
    }
}

#[test]
fn a_fork_on_the_route_of_another_path_leaves_the_first_path_alone() {
    let mut driver = tree_with_stamps(&[]);
    driver
        .operate_named()
        .fork_on_route(
            &link_at(2, 9),
            |list_pat![note, path, mut links, mut stamps]| {
                note.0 = 1;
                path.0 = 2;
                assert_eq!((links.len(), stamps.len()), (3, 3));
                // The lend point's link is the only own member below the
                // paths; no stamp is on its route.
                let OwnSplit { own, others: other } = links.split_own();
                assert_eq!((own.len(), other.len()), (1, 2));
                let OwnSplit { own, others: other } = stamps.split_own();
                assert_eq!((own.len(), other.len()), (0, 3));
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(path_mark(&mut driver, 1), 0);
    assert_eq!(path_mark(&mut driver, 2), 2);
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    assert_eq!(link_note(&mut driver, 2, 9), 1);
}

#[test]
fn a_member_and_one_below_it_are_borrowed_next_to_a_lend_route_row() {
    let mut driver = tree_with_tails(&[]);
    let seen = driver
        .operate_named()
        .fork_link_and_tail(&link_at(1, 8), |list_pat![note, mut links, mut tails]| {
            note.0 += 5;
            links
                .iter_mut()
                .for_each(|(_, list_pat![key, value])| value.0 += *key);
            let mut seen = Vec::new();
            for (_, list_pat![key, value]) in tails.iter_mut() {
                value.0 += 1;
                seen.push((*key, value.0));
            }
            seen.sort_unstable();
            seen
        })
        .unwrap()
        .unwrap();
    assert_eq!(seen, [(1, 11), (2, 21), (3, 31)]);
    assert_eq!(link_note(&mut driver, 1, 8), 45);
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    for (path, link, value) in [(1, 7, 9), (1, 8, 12), (2, 9, 14)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    for (path, link, key, value) in [(1, 7, 1, 11), (1, 7, 2, 21), (1, 8, 3, 31)] {
        assert_eq!(tail_value(&mut driver, path, link, key), value);
    }
}

#[test]
fn three_shared_forks_read_every_member() {
    let mut driver = tree_with_stamps(&[]);
    let (paths, links, stamps) = driver
        .operate_named()
        .fork_shared(&KeyAddress::here(), |list_pat![paths, links, stamps]| {
            let mut paths = paths
                .iter()
                .map(|(key, list_pat![own, mark])| (*key, *own, mark.0))
                .collect::<Vec<_>>();
            paths.sort_unstable();
            let sum = |view: &mut Vec<u32>| view.iter().sum::<u32>();
            let mut links = links
                .iter()
                .map(|(_, list_pat![key, value])| *key + value.0)
                .collect::<Vec<_>>();
            let mut stamps = stamps
                .iter()
                .map(|(_, list_pat![key, value])| *key + value.0)
                .collect::<Vec<_>>();
            (paths, sum(&mut links), sum(&mut stamps))
        })
        .unwrap()
        .unwrap();
    assert_eq!(paths, [(1, 1, 0), (2, 2, 0)]);
    assert_eq!(links, (7 + 2) + (8 + 4) + (9 + 5));
    assert_eq!(stamps, (5 + 50) + (6 + 60) + (5 + 500));
}
