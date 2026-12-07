//! Plans without an `Under`: rows of the lend point's route, At targets,
//! capabilities and the requests of a node. The tree is borrowed once along
//! the lend point's route (and the At target's), and no member is walked.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

fn root_mark(driver: &mut Driver<Q>) -> u32 {
    driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<RootMark>::field(&view).0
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

fn entry_value(driver: &mut Driver<Q>, key: u32) -> u32 {
    driver
        .operate(&entry_at(key), |view| {
            ViewField::<EntryValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

#[test]
fn rows_keys_and_addresses_of_the_lend_point_and_its_at_targets() {
    let mut driver = tree(&[7]);
    let seen = driver
        .operate_named()
        .no_under_shared(
            &link_at(1, 7),
            |list_pat![
                key,
                value,
                own,
                list_pat![path_key, mark, path],
                list_pat![entry, root]
            ]| { (key, value.0, own, path_key, mark.0, path, entry.0, root.0) },
        )
        .unwrap()
        .unwrap();
    assert_eq!(seen, (7, 2, link_at(1, 7), 1, 0, path_at(1), 700, 0),);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn a_missing_at_target_is_reported_for_shared_rows() {
    let mut driver = tree(&[]);
    let _ = driver
        .operate_named()
        .no_under_shared(&link_at(1, 7), |_| ());
}

#[test]
fn an_at_target_beside_the_lend_point_gives_its_own_rows_and_ancestors() {
    let mut driver = tree(&[]);
    let seen = driver
        .operate_named()
        .no_under_other(&link_at(1, 7), |list_pat![key, value, mark]| {
            (key, value.0, mark.0)
        })
        .unwrap()
        .unwrap();
    assert_eq!(seen, (8, 4, 0));
}

#[test]
#[should_panic(expected = "Link` returned None although its anchor is live")]
fn a_missing_at_target_beside_the_lend_point_is_reported() {
    let mut driver = tree(&[]);
    let _ = driver
        .operate_named()
        .no_under_other(&link_at(2, 9), |_| ());
}

#[test]
fn a_capability_context_and_requests_without_a_member() {
    let mut driver = tree(&[]);
    let seen = driver
        .operate_named()
        .no_under_cap(
            &link_at(1, 7),
            |list_pat![BothRead(value, note), _clock, _wakes, requests]| {
                requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    AddUnderConn::Entry(5, 50),
                ));
                (value.0, note.0)
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(seen, (2, 20));
    assert_eq!(entry_value(&mut driver, 5), 50);
}

#[test]
fn exclusive_rows_of_the_lend_point_route_are_written_in_place() {
    let mut driver = tree(&[]);
    let (path, key, own) = driver
        .operate_named()
        .no_under_mut(&link_at(1, 8), |list_pat![root, path, note, key, own]| {
            root.0 += 1;
            note.0 += 5;
            (path.0, key, own)
        })
        .unwrap()
        .unwrap();
    assert_eq!((path, key, own), (0, 8, link_at(1, 8)));
    assert_eq!(root_mark(&mut driver), 1);
    assert_eq!(link_note(&mut driver, 1, 8), 45);
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    assert_eq!(link_note(&mut driver, 2, 9), 50);
}

#[test]
fn the_root_is_borrowed_exclusively_through_an_at() {
    let mut driver = tree(&[]);
    driver
        .operate_named()
        .at_root_mut(&link_at(2, 9), |list_pat![note, root]| {
            note.0 = 1;
            root.0 += 7;
        })
        .unwrap()
        .unwrap();
    assert_eq!(root_mark(&mut driver), 7);
    assert_eq!(link_note(&mut driver, 2, 9), 1);
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    assert_eq!(link_note(&mut driver, 1, 8), 40);
}
