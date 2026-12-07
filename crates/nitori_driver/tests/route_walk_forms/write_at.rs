//! Exclusive borrows through an At: the loan descends along the selected
//! node's route, in an Under member the selected node must be the member,
//! and an At next to other rows of the lend point's route is not covered by
//! the route code.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

fn entry_value(driver: &mut Driver<Q>, key: u32) -> u32 {
    driver
        .operate(&entry_at(key), |view| {
            ViewField::<EntryValue>::field(&view).0
        })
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

#[test]
fn an_entry_is_written_and_nothing_else() {
    let mut driver = tree(&[7, 9]);
    let key = driver
        .operate_named()
        .at_entry_mut(&link_at(1, 7), |list_pat![key, entry, root]| {
            entry.0 += root.0 + 1;
            key
        })
        .unwrap()
        .unwrap();
    assert_eq!(key, 7);
    assert_eq!(entry_value(&mut driver, 7), 701);
    assert_eq!(entry_value(&mut driver, 9), 900);
    assert_eq!(link_value(&mut driver, 1, 7), 2);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn a_missing_entry_is_reported() {
    let mut driver = tree(&[9]);
    let _ = driver.operate_named().at_entry_mut(&link_at(1, 7), |_| ());
}

#[test]
fn a_link_beside_the_lend_point_is_written_with_its_path() {
    let mut driver = tree(&[]);
    let (mark, key, address) = driver
        .operate_named()
        .at_other_link_mut(&link_at(1, 7), |list_pat![value, path, key, address]| {
            value.0 += 10;
            (path.0, key, address)
        })
        .unwrap()
        .unwrap();
    assert_eq!((mark, key, address), (0, 8, link_at(1, 8)));
    assert_eq!(link_value(&mut driver, 1, 8), 14);
    assert_eq!(link_value(&mut driver, 1, 7), 2);
    assert_eq!(link_value(&mut driver, 2, 9), 5);
}

#[test]
#[should_panic(expected = "Link` returned None although its anchor is live")]
fn a_missing_link_beside_the_lend_point_is_reported() {
    let mut driver = tree(&[]);
    let _ = driver
        .operate_named()
        .at_other_link_mut(&link_at(2, 9), |_| ());
}

#[test]
fn the_lend_point_itself_is_written_through_an_at() {
    let mut driver = tree(&[]);
    let key = driver
        .operate_named()
        .at_own_link_mut(&link_at(1, 8), |list_pat![value, note, key]| {
            value.0 += 1;
            note.0 += 1;
            key
        })
        .unwrap()
        .unwrap();
    assert_eq!(key, 8);
    assert_eq!(link_value(&mut driver, 1, 8), 5);
    assert_eq!(link_note(&mut driver, 1, 8), 41);
    assert_eq!(link_value(&mut driver, 1, 7), 2);
    assert_eq!(link_value(&mut driver, 2, 9), 5);
}

#[test]
fn an_at_next_to_a_row_of_the_lend_point_route() {
    let mut driver = tree(&[7]);
    driver
        .operate_named()
        .at_mut_beside(&link_at(1, 7), |list_pat![note, entry]| {
            note.0 += 1;
            entry.0 += 1;
        })
        .unwrap()
        .unwrap();
    assert_eq!(entry_value(&mut driver, 7), 701);
    assert_eq!(link_note(&mut driver, 1, 7), 21);
}

#[test]
fn an_exclusive_at_and_an_under_in_either_order() {
    let mut driver = tree(&[7]);
    let (count,) = driver
        .operate_named()
        .at_mut_then_under(&link_at(1, 7), |list_pat![entry, links]| {
            entry.0 += 1;
            (links.len(),)
        })
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    let (count,) = driver
        .operate_named()
        .under_then_at_mut(&link_at(1, 7), |list_pat![links, entry]| {
            entry.0 += 10;
            (links.len(),)
        })
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(entry_value(&mut driver, 7), 711);
    assert_eq!(link_value(&mut driver, 1, 7), 2);
}

#[test]
fn an_at_that_selects_the_member_writes_it_with_the_root_row() {
    let mut driver = tree(&[]);
    driver
        .operate_named()
        .write_at_member(&KeyAddress::here(), |mut members| {
            members
                .iter_mut()
                .for_each(|(_, RootBumper(root, value))| value.0 += root.0 + 1);
        })
        .unwrap()
        .unwrap();
    assert_eq!(link_value(&mut driver, 1, 7), 3);
    assert_eq!(link_value(&mut driver, 1, 8), 5);
    assert_eq!(link_value(&mut driver, 2, 9), 6);
}

#[test]
fn owned_values_and_rows_of_the_member_come_from_one_at() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .write_at_member_owned(&KeyAddress::here(), |list_pat![report, mut members]| {
            report.0 = 3;
            members
                .iter_mut()
                .map(
                    |(_, list_pat![tag, list_pat![key, address, value, note, root]])| {
                        value.0 += note.0 + root.0;
                        (*key, address.clone(), tag.0)
                    },
                )
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_by_key(|&(key, ..)| key);
    assert_eq!(
        seen,
        [
            (7, link_at(1, 7), 102),
            (8, link_at(1, 8), 104),
            (9, link_at(2, 9), 105),
        ]
    );
    assert_eq!(link_value(&mut driver, 1, 7), 22);
    assert_eq!(link_value(&mut driver, 1, 8), 44);
    assert_eq!(link_value(&mut driver, 2, 9), 55);
}

#[test]
#[should_panic(expected = "left an Under member's subtree")]
fn an_at_that_leaves_the_member_is_reported() {
    let mut driver = tree(&[]);
    let _ = driver
        .operate_named()
        .write_at_other_member(&KeyAddress::here(), |_| ());
}

#[test]
fn an_at_below_the_member_writes_the_target() {
    let mut driver = tree_with_tails(&[]);
    assert_eq!(
        driver.operate(&link_at(2, 9), |view| {
            view.requests.push(NodeRequest::new(link_at(2, 9), (5, 50)));
        }),
        Ok(Some(()))
    );
    let mut seen = driver
        .operate_named()
        .write_tail_at_member(&KeyAddress::here(), |list_pat![report, mut members]| {
            report.0 += 1;
            members
                .iter_mut()
                .map(
                    |(_, list_pat![link, _, list_pat![tail, value, link_value, root]])| {
                        value.0 += 1;
                        (*link, *tail, value.0, link_value.0, root.0)
                    },
                )
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(7, 2, 21, 2, 0), (8, 3, 31, 4, 0), (9, 5, 51, 5, 0)]);
    // Only the picked tails were written.
    for (path, link, key, value) in [(1, 7, 1, 10), (1, 7, 2, 21), (1, 8, 3, 31), (2, 9, 5, 51)] {
        assert_eq!(tail_value(&mut driver, path, link, key), value);
    }
}

#[test]
#[should_panic(expected = "left an Under member's subtree")]
fn an_at_below_a_member_that_picks_another_members_tail_is_reported() {
    let mut driver = tree_with_tails(&[]);
    let _ = driver
        .operate_named()
        .write_tail_outside_member(&KeyAddress::here(), |_| ());
}

fn tail_value(driver: &mut Driver<Q>, path: u32, link: u32, key: u32) -> u32 {
    driver
        .operate(&tail_at(path, link, key), |view| {
            ViewField::<TailValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}
