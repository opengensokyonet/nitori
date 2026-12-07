//! An At selected from each member of an Under.

use nitori_driver::{nitori_hetero::list_pat, structure::KeyAddress};

use crate::*;

#[test]
fn at_in_under_selects_from_each_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .link_paths(&KeyAddress::here(), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, path, value])| (*key, *path, value.0))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(7, 1, 2), (8, 1, 4), (9, 2, 5)]);
}

#[test]
fn at_in_under_reads_the_selected_node() {
    let mut driver = tree(&[7, 8, 9]);
    let mut seen = driver
        .operate_named()
        .link_entries(&KeyAddress::here(), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, value, entry])| (*key, value.0, entry.0))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(7, 2, 700), (8, 4, 800), (9, 5, 900)]);
}

#[test]
#[should_panic(expected = "At selector")]
fn at_in_under_requires_the_selected_node() {
    let mut driver = tree(&[7, 9]);
    let _ = driver
        .operate_named()
        .link_entries(&KeyAddress::here(), |members| members.len());
}

#[test]
fn at_in_under_next_to_an_exclusive_borrow() {
    let mut driver = tree(&[]);
    let count = driver
        .operate_named()
        .add_path_keys(&KeyAddress::here(), |list_pat![report, mut members]| {
            members
                .iter_mut()
                .for_each(|(_, list_pat![path, key, value])| {
                    value.0 += 1000 * *path + *key;
                });
            report.0 = members.len() as u32;
            members.len()
        })
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(link_value(&mut driver, 1, 7), 1007 + 2);
    assert_eq!(link_value(&mut driver, 1, 8), 1008 + 4);
    assert_eq!(link_value(&mut driver, 2, 9), 2009 + 5);
}
