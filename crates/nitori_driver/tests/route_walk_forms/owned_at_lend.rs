//! Owned values of the lend point, or of one of its ancestors, next to an
//! exclusive At: they are read at the lend point, wherever the At target
//! takes the loan.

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

fn path_mark(driver: &mut Driver<Q>, key: u32) -> u32 {
    driver
        .operate(&path_at(key), |view| ViewField::<PathMark>::field(&view).0)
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
fn the_key_of_the_lend_point_beside_an_exclusive_at_target_elsewhere() {
    let mut driver = tree(&[7, 9]);
    let key = driver
        .operate_named()
        .at_own_key_mut(&link_at(1, 7), |list_pat![key, entry]| {
            entry.0 += key + 1;
            key
        })
        .unwrap()
        .unwrap();
    assert_eq!(key, 7);
    // Only the entry under the key of the lend point's link was written.
    assert_eq!(entry_value(&mut driver, 7), 708);
    assert_eq!(entry_value(&mut driver, 9), 900);
    for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    let key = driver
        .operate_named()
        .at_own_key_mut(&link_at(2, 9), |list_pat![key, entry]| {
            entry.0 = 1;
            key
        })
        .unwrap()
        .unwrap();
    assert_eq!(key, 9);
    assert_eq!(entry_value(&mut driver, 9), 1);
    assert_eq!(entry_value(&mut driver, 7), 708);
}

#[test]
#[should_panic(expected = "Entry` returned None although its anchor is live")]
fn a_missing_entry_beside_an_owned_key_is_reported() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .at_own_key_mut(&link_at(1, 7), |_| ());
}

#[test]
fn the_waker_of_an_ancestor_beside_an_exclusive_at_on_that_ancestor() {
    let mut driver = tree(&[]);
    let (waker, before) = driver
        .operate_named()
        .waker_at_path(&link_at(1, 7), |list_pat![waker, path]| {
            let before = path.0;
            path.0 += 5;
            (waker, before)
        })
        .unwrap()
        .unwrap();
    assert_eq!(before, 0);
    assert_eq!(path_mark(&mut driver, 1), 5);
    assert_eq!(path_mark(&mut driver, 2), 0);
    // The waker belongs to the path component: the same for the other link
    // of the path, another one for the link of the other path.
    let beside = driver
        .operate_named()
        .waker_at_path(&link_at(1, 8), |list_pat![waker, _]| waker)
        .unwrap()
        .unwrap();
    let other = driver
        .operate_named()
        .waker_at_path(&link_at(2, 9), |list_pat![waker, _]| waker)
        .unwrap()
        .unwrap();
    assert_eq!(waker, beside);
    assert_ne!(waker, other);
    assert_eq!(path_mark(&mut driver, 1), 5);
}

#[test]
fn several_owned_values_and_an_ancestor_waker_of_an_exclusive_plan() {
    let mut driver = tree(&[]);
    let (key, address, link_waker, path_waker) = driver
        .operate_named()
        .own_many_mut(
            &link_at(1, 7),
            |list_pat![key, address, link_waker, path_waker, note]| {
                note.0 += 5;
                (key, address, link_waker, path_waker)
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!((key, address), (7, link_at(1, 7)));
    let own = driver
        .operate_named()
        .own_waker(&link_at(1, 7), |waker| waker)
        .unwrap()
        .unwrap();
    assert_eq!(link_waker, own);
    assert_ne!(link_waker, path_waker);
    let (beside_key, beside_waker) = driver
        .operate_named()
        .own_many_mut(&link_at(1, 8), |list_pat![key, _, _, path_waker, _]| {
            (key, path_waker)
        })
        .unwrap()
        .unwrap();
    let (_, other_waker) = driver
        .operate_named()
        .own_many_mut(&link_at(2, 9), |list_pat![key, _, _, path_waker, _]| {
            (key, path_waker)
        })
        .unwrap()
        .unwrap();
    assert_eq!(beside_key, 8);
    assert_eq!(path_waker, beside_waker);
    assert_ne!(path_waker, other_waker);
    // The note of the lend point was written, and nothing else.
    assert_eq!(link_note(&mut driver, 1, 7), 25);
    assert_eq!(link_note(&mut driver, 1, 8), 40);
    assert_eq!(link_note(&mut driver, 2, 9), 50);
}
