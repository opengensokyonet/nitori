//! Plans that lend several exclusive borrows next to each other.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

#[test]
fn exclusive_rows_and_members_in_one_plan() {
    let mut driver = tree(&[3, 4]);
    let result = driver
        .operate_named()
        .write_all(
            &link_at(1, 7),
            |list_pat![root, path, note, mut links, mut entries, path_key]| {
                root.0 += 1;
                path.0 += 2;
                note.0 += 3;
                links
                    .iter_mut()
                    .for_each(|(_, list_pat![key, value])| value.0 += *key);
                entries
                    .iter_mut()
                    .for_each(|(_, list_pat![key, value])| value.0 += *key);
                (links.len(), entries.len(), path_key)
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(result, (3, 2, 1));
    assert_eq!(link_value(&mut driver, 1, 7), 9);
    assert_eq!(link_value(&mut driver, 1, 8), 12);
    assert_eq!(link_value(&mut driver, 2, 9), 14);
    let rows = driver
        .operate(&link_at(1, 7), |view| {
            (
                ViewField::<RootMark>::field(&view).0,
                ViewField::<PathMark>::field(&view).0,
                ViewField::<LinkNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(rows, (1, 2, 23));
    let other = driver
        .operate(&link_at(2, 9), |view| {
            (
                ViewField::<PathMark>::field(&view).0,
                ViewField::<LinkNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(other, (0, 50));
    for key in [3, 4] {
        let value = driver
            .operate(&entry_at(key), |view| {
                ViewField::<EntryValue>::field(&view).0
            })
            .unwrap()
            .unwrap();
        assert_eq!(value, key * 100 + key);
    }
}

#[test]
fn one_route_lent_twice() {
    let mut driver = tree(&[]);
    let notes = driver
        .operate_named()
        .write_twice(&path_at(2), |list_pat![path, mut values, notes]| {
            path.0 = 5;
            values.iter_mut().for_each(|(_, value)| value.0 += 1);
            let mut notes = notes.iter().map(|(_, note)| note.0).collect::<Vec<_>>();
            notes.sort_unstable();
            notes
        })
        .unwrap()
        .unwrap();
    assert_eq!(notes, [20, 40, 50]);
    assert_eq!(link_value(&mut driver, 1, 7), 3);
    assert_eq!(link_value(&mut driver, 2, 9), 6);
}

#[test]
fn at_target_row_beside_exclusive_borrows() {
    let mut driver = tree(&[7, 9]);
    let (entry, count) = driver
        .operate_named()
        .entry_beside(
            &link_at(1, 7),
            |list_pat![note, mut values, list_pat![key, entry], root]| {
                note.0 = entry.0 + root.0;
                values.iter_mut().for_each(|(_, value)| value.0 += 1);
                ((key, entry.0), values.len())
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!((entry, count), ((7, 700), 3));
    let note = driver
        .operate(&link_at(1, 7), |view| ViewField::<LinkNote>::field(&view).0)
        .unwrap()
        .unwrap();
    assert_eq!(note, 700);
    assert_eq!(link_value(&mut driver, 2, 9), 6);
}

#[test]
#[should_panic(expected = "At selector")]
fn at_target_row_beside_exclusive_borrows_must_be_live() {
    let mut driver = tree(&[9]);
    let _ = driver
        .operate_named()
        .entry_beside(&link_at(1, 7), |list_pat![_note, values, _entry, _root]| {
            values.len()
        });
}
