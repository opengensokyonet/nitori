//! A lend point that is not in the tree is not an error: the operation
//! returns `None` and no closure runs, whichever generator made the loan.

use nitori_driver::{nitori_hetero::list_pat, structure::KeyAddress};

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
