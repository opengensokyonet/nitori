//! An At selector must choose a live node, whatever the need reads from it.
//!
//! The needs here read nothing from the selected node itself: its address,
//! or only a row of the root above it. The driver must still report a
//! selector that chose a node that does not exist.

use nitori_driver::{nitori_hetero::list_pat, structure::KeyAddress};

use crate::*;

#[test]
fn address_of_a_live_target_from_the_lend_point() {
    let mut driver = tree(&[7]);
    let (keys, entry) = driver
        .operate_named()
        .entry_address(&link_at(1, 7), |list_pat![keys, entry]| (keys.len(), entry))
        .unwrap()
        .unwrap();
    assert_eq!((keys, entry), (3, entry_at(7)));
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn address_of_a_missing_target_from_the_lend_point() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .entry_address(&link_at(1, 7), |list_pat![keys, _entry]| keys.len());
}

#[test]
fn root_row_of_a_live_target_from_the_lend_point() {
    let mut driver = tree(&[7]);
    let (keys, root) = driver
        .operate_named()
        .entry_root(&link_at(1, 7), |list_pat![keys, root]| (keys.len(), root.0))
        .unwrap()
        .unwrap();
    assert_eq!((keys, root), (3, 0));
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn root_row_of_a_missing_target_from_the_lend_point() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .entry_root(&link_at(1, 7), |list_pat![keys, _root]| keys.len());
}

#[test]
fn address_of_a_live_target_from_each_member() {
    let mut driver = tree(&[7, 8, 9]);
    let mut seen = driver
        .operate_named()
        .member_entry_address(&KeyAddress::here(), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, _value, entry])| (*key, entry.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable_by_key(|(key, _)| *key);
    assert_eq!(seen, [(7, entry_at(7)), (8, entry_at(8)), (9, entry_at(9))]);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn address_of_a_missing_target_from_each_member() {
    let mut driver = tree(&[7, 9]);
    let _ = driver
        .operate_named()
        .member_entry_address(&KeyAddress::here(), |members| members.len());
}

#[test]
fn root_row_of_a_live_target_from_each_member() {
    let mut driver = tree(&[7, 8, 9]);
    let count = driver
        .operate_named()
        .member_entry_root(&KeyAddress::here(), |members| members.len())
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn root_row_of_a_missing_target_from_each_member() {
    let mut driver = tree(&[7, 8]);
    let _ = driver
        .operate_named()
        .member_entry_root(&KeyAddress::here(), |members| members.len());
}

#[test]
fn address_of_a_live_target_next_to_exclusive_borrows() {
    let mut driver = tree(&[7]);
    let (count, entry) = driver
        .operate_named()
        .write_entry_address(&link_at(1, 7), |list_pat![note, mut values, entry]| {
            note.0 = 1;
            values.iter_mut().for_each(|(_, value)| value.0 += 1);
            (values.len(), entry)
        })
        .unwrap()
        .unwrap();
    assert_eq!((count, entry), (3, entry_at(7)));
    assert_eq!(link_value(&mut driver, 1, 7), 3);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn address_of_a_missing_target_next_to_exclusive_borrows() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .write_entry_address(&link_at(1, 7), |list_pat![_note, values, _entry]| {
            values.len()
        });
}

#[test]
fn root_row_of_a_live_target_next_to_exclusive_borrows() {
    let mut driver = tree(&[7]);
    let count = driver
        .operate_named()
        .write_entry_root(&link_at(1, 7), |list_pat![note, mut values, root]| {
            note.0 = root.0 + 1;
            values.iter_mut().for_each(|(_, value)| value.0 += 1);
            values.len()
        })
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(link_value(&mut driver, 2, 9), 6);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn root_row_of_a_missing_target_next_to_exclusive_borrows() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .write_entry_root(&link_at(1, 7), |list_pat![_note, values, _root]| {
            values.len()
        });
}

#[test]
fn address_of_a_live_target_from_each_member_next_to_exclusive_borrows() {
    let mut driver = tree(&[7, 8, 9]);
    let entries = driver
        .operate_named()
        .write_member_entry_address(&KeyAddress::here(), |list_pat![report, mut members]| {
            let mut entries = Vec::new();
            members.iter_mut().for_each(|(_, list_pat![entry, value])| {
                value.0 += 1;
                report.0 += 1;
                entries.push(entry.clone());
            });
            entries
        })
        .unwrap()
        .unwrap();
    assert_eq!(entries.len(), 3);
    for key in [7, 8, 9] {
        assert!(entries.contains(&entry_at(key)));
    }
    assert_eq!(link_value(&mut driver, 1, 7), 3);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn address_of_a_missing_target_from_each_member_next_to_exclusive_borrows() {
    let mut driver = tree(&[7, 9]);
    let _ = driver
        .operate_named()
        .write_member_entry_address(&KeyAddress::here(), |list_pat![_report, members]| {
            members.len()
        });
}
