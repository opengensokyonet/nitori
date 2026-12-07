//! A lend point that is not in the tree is not an error: the operation
//! returns `None` and no closure runs, whichever generator made the loan.
//!
//! `Driver::operate_named` resolves the address before it calls the plan, so
//! these tests cover the entry; the plan's own check (the descent that serves
//! as the liveness check) is reached only by a loan that bypasses the entry,
//! which the integration tests cannot make (`RootMut` is crate-private).

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat, structure::KeyAddress};

use crate::*;

#[test]
fn a_missing_lend_point_lends_nothing_to_a_shared_plan() {
    let mut driver = tree(&[7]);
    let mut ran = false;
    // No link 99 below path 1, and no path 5.
    for address in [link_at(1, 99), link_at(5, 7)] {
        let lent = driver
            .operate_named()
            .entry_address(&address, |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
    }
    assert!(!ran);
    let lent = driver
        .operate_named()
        .entry_address(&link_at(1, 7), |list_pat![_, entry]| entry)
        .unwrap();
    assert_eq!(lent, Some(entry_at(7)));
}

#[test]
fn a_missing_lend_point_lends_nothing_to_an_exclusive_plan() {
    let mut driver = tree(&[7]);
    let mut ran = false;
    for address in [link_at(1, 99), link_at(5, 7)] {
        let lent = driver
            .operate_named()
            .write_all(&address, |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
    }
    assert!(!ran);
    // Nothing was written on the way.
    for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    let lent = driver
        .operate_named()
        .write_all(&link_at(1, 7), |list_pat![root, _, _, _, _, _]| root.0)
        .unwrap();
    assert_eq!(lent, Some(0));
    let _ = KeyAddress::<Conn, Conn>::here();
}

const MISSING: [fn() -> KeyAddress<Conn, Link>; 2] = [|| link_at(1, 99), || link_at(5, 7)];

fn root_mark(driver: &mut Driver<Q>) -> u32 {
    driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<RootMark>::field(&view).0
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

/// Nothing of the tree changed since `tree`.
fn assert_untouched(driver: &mut Driver<Q>) {
    assert_eq!(root_mark(driver), 0);
    assert_eq!(path_mark(driver, 1), 0);
    assert_eq!(path_mark(driver, 2), 0);
    for (path, link, note) in [(1, 7, 20), (1, 8, 40), (2, 9, 50)] {
        assert_eq!(link_note(driver, path, link), note);
    }
    for (path, link, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert_eq!(link_value(driver, path, link), value);
    }
}

#[test]
fn a_missing_lend_point_lends_nothing_to_a_shared_plan_without_a_selector() {
    // The owned waker is read at the lend point, which is not the root.
    let mut driver = tree(&[7]);
    let mut ran = false;
    for address in MISSING {
        let lent = driver
            .operate_named()
            .own_waker(&address(), |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
    }
    assert!(!ran);
    let lent = driver
        .operate_named()
        .own_waker(&link_at(1, 7), |_| ())
        .unwrap();
    assert!(lent.is_some());
}

#[test]
fn a_missing_lend_point_lends_nothing_to_an_exclusive_plan_with_owned_values() {
    let mut driver = tree(&[7]);
    let mut ran = false;
    for address in MISSING {
        let lent = driver
            .operate_named()
            .no_under_mut(&address(), |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
        let lent = driver
            .operate_named()
            .own_many_mut(&address(), |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
    }
    assert!(!ran);
    assert_untouched(&mut driver);
}

#[test]
fn a_missing_lend_point_lends_nothing_beside_an_exclusive_at() {
    let mut driver = tree(&[7]);
    let mut ran = false;
    for address in MISSING {
        // The owned key is read at the lend point, the At target is below
        // the root.
        let lent = driver
            .operate_named()
            .at_own_key_mut(&address(), |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
        // The waker is that of the path, which exists for the first address;
        // the At target is that path.
        let lent = driver
            .operate_named()
            .waker_at_path(&address(), |_| ran = true)
            .unwrap();
        assert!(lent.is_none());
    }
    assert!(!ran);
    assert_untouched(&mut driver);
    assert_eq!(
        driver
            .operate(&entry_at(7), |view| ViewField::<EntryValue>::field(&view).0)
            .unwrap(),
        Some(700)
    );
}
