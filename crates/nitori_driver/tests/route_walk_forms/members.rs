//! Member values that read contexts, assemble capabilities or take the key
//! of an anchor that is its own member, and routes lent to three needs.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

fn link_note(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&link_at(path, key), |view| {
            ViewField::<LinkNote>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

fn link_tag(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&link_at(path, key), |view| {
            ViewField::<LinkTag>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

#[test]
fn contexts_are_lent_to_every_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .member_context(&KeyAddress::here(), |members| {
            members
                .iter()
                .map(|(_, list_pat![key, clock, _wakes, value])| {
                    (*key, clock.now().as_secs(), value.0)
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(7, 0, 2), (8, 0, 4), (9, 0, 5)]);
}

#[test]
fn contexts_next_to_an_exclusive_borrow() {
    let mut driver = tree(&[]);
    let count = driver
        .operate_named()
        .write_member_context(&path_at(2), |list_pat![path, mut members]| {
            path.0 = 4;
            members.iter_mut().for_each(|(_, list_pat![clock, value])| {
                value.0 += 10 + clock.now().as_secs() as u32;
            });
            members.len()
        })
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(link_value(&mut driver, 1, 7), 12);
    assert_eq!(link_value(&mut driver, 1, 8), 14);
    assert_eq!(link_value(&mut driver, 2, 9), 15);
}

#[test]
fn a_capability_assembles_at_each_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .member_cap(&KeyAddress::here(), |members| {
            members
                .iter()
                .map(|(_, list_pat![_, BothRead(value, note)])| (value.0, note.0))
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(2, 20), (4, 40), (5, 50)]);
}

#[test]
fn a_capability_writes_at_each_member() {
    let mut driver = tree(&[]);
    let mut seen = driver
        .operate_named()
        .write_member_cap(&KeyAddress::here(), |list_pat![report, mut members]| {
            report.0 = 9;
            members
                .iter_mut()
                .map(|(_, list_pat![key, _, Bumper(value, note)])| {
                    value.0 += note.0;
                    *key
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [7, 8, 9]);
    assert_eq!(link_value(&mut driver, 1, 7), 22);
    assert_eq!(link_value(&mut driver, 1, 8), 44);
    assert_eq!(link_value(&mut driver, 2, 9), 55);
    let report = driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<Report>::field(&view).0
        })
        .unwrap()
        .unwrap();
    assert_eq!(report, 9);
}

#[test]
fn an_anchor_that_is_its_own_member_has_its_key() {
    let mut driver = tree(&[]);
    let (key, mark) = driver
        .operate_named()
        .anchor_key(&link_at(2, 9), |members| {
            let list_pat![key, mark] = members.into_inner();
            (key, mark.0)
        })
        .unwrap()
        .unwrap();
    assert_eq!((key, mark), (2, 0));
}

#[test]
fn an_anchor_that_is_its_own_member_is_written_with_its_key() {
    let mut driver = tree(&[]);
    driver
        .operate_named()
        .write_anchor_key(&link_at(1, 8), |list_pat![note, members]| {
            note.0 += 1;
            let list_pat![key, mark] = members.into_inner();
            mark.0 = key + 40;
        })
        .unwrap()
        .unwrap();
    assert_eq!(link_note(&mut driver, 1, 8), 41);
    assert_eq!(link_note(&mut driver, 1, 7), 20);
    let marks = [1, 2].map(|path| {
        driver
            .operate(&link_at(path, if path == 1 { 7 } else { 9 }), |view| {
                ViewField::<PathMark>::field(&view).0
            })
            .unwrap()
            .unwrap()
    });
    assert_eq!(marks, [41, 0]);
}

#[test]
fn one_route_lent_three_times() {
    let mut driver = tree(&[]);
    let mut tags = driver
        .operate_named()
        .write_thrice(
            &path_at(2),
            |list_pat![path, mut values, mut notes, tags]| {
                path.0 = 5;
                values.iter_mut().for_each(|(_, value)| value.0 += 1);
                notes.iter_mut().for_each(|(_, note)| note.0 += 2);
                tags.iter().map(|(_, tag)| tag.0).collect::<Vec<_>>()
            },
        )
        .unwrap()
        .unwrap();
    tags.sort_unstable();
    assert_eq!(tags, [102, 104, 105]);
    assert_eq!(link_value(&mut driver, 1, 7), 3);
    assert_eq!(link_value(&mut driver, 1, 8), 5);
    assert_eq!(link_value(&mut driver, 2, 9), 6);
    assert_eq!(link_note(&mut driver, 1, 7), 22);
    assert_eq!(link_note(&mut driver, 2, 9), 52);
    assert_eq!(link_tag(&mut driver, 2, 9), 105);
}
