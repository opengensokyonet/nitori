//! A walk whose member is the anchor of another Under: the member on the
//! lend point's route opens the second walk from its own children.

use nitori_driver::{driver::ViewField, nitori_hetero::list_pat};

use crate::*;

fn tail_value(driver: &mut Driver<Q>, address: &KeyAddress<Conn, Tail>) -> u32 {
    driver
        .operate(address, |view| ViewField::<TailValue>::field(&view).0)
        .unwrap()
        .unwrap()
}

#[test]
fn a_member_on_the_lend_route_anchors_a_second_walk() {
    let mut driver = tree_with_tails(&[]);
    let (links, mut tails) = driver
        .operate_named()
        .write_tails(
            &link_at(1, 7),
            |list_pat![path, note, mut links, mut tails]| {
                path.0 += 1;
                note.0 += 2;
                links.iter_mut().for_each(|(_, value)| value.0 += 100);
                let mut seen = Vec::new();
                tails.iter_mut().for_each(|(_, list_pat![key, value])| {
                    value.0 += 1000;
                    seen.push((*key, value.0));
                });
                (links.len(), seen)
            },
        )
        .unwrap()
        .unwrap();
    tails.sort_unstable();
    assert_eq!(links, 3);
    // Only the tails of the lend point's own link.
    assert_eq!(tails, [(1, 1010), (2, 1020)]);
    for (path, key, value) in [(1, 7, 102), (1, 8, 104), (2, 9, 105)] {
        assert_eq!(link_value(&mut driver, path, key), value);
    }
    let rows = driver
        .operate(&link_at(1, 7), |view| {
            (
                ViewField::<PathMark>::field(&view).0,
                ViewField::<LinkNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(rows, (1, 22));
    // The tails of other links and the rows of other nodes are not written.
    assert_eq!(tail_value(&mut driver, &tail_at(1, 7, 1)), 1010);
    assert_eq!(tail_value(&mut driver, &tail_at(1, 7, 2)), 1020);
    assert_eq!(tail_value(&mut driver, &tail_at(1, 8, 3)), 30);
    let other = driver
        .operate(&link_at(1, 8), |view| {
            (
                ViewField::<PathMark>::field(&view).0,
                ViewField::<LinkNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(other, (1, 40));
}

#[test]
fn a_link_without_tails_gives_an_empty_second_walk() {
    let mut driver = tree_with_tails(&[]);
    let (links, tails) = driver
        .operate_named()
        .write_tails(&link_at(2, 9), |list_pat![_, _, links, tails]| {
            (links.len(), tails.len())
        })
        .unwrap()
        .unwrap();
    assert_eq!((links, tails), (3, 0));
}

#[test]
fn the_second_walk_goes_on_through_the_lend_route() {
    let mut driver = tree_with_tails(&[]);
    let (links, tails) = driver
        .operate_named()
        .write_deep_tails(
            &tail_at(1, 8, 3),
            |list_pat![tail_note, link_note, mut links, mut tails]| {
                tail_note.0 += 1;
                link_note.0 += 2;
                links.iter_mut().for_each(|(_, value)| value.0 += 100);
                tails.iter_mut().for_each(|(_, value)| value.0 += 1000);
                (links.len(), tails.len())
            },
        )
        .unwrap()
        .unwrap();
    // The second walk starts at the lend point's link, which has one tail.
    assert_eq!((links, tails), (3, 1));
    assert_eq!(link_value(&mut driver, 1, 7), 102);
    let values = driver
        .operate(&tail_at(1, 8, 3), |view| {
            (
                ViewField::<TailValue>::field(&view).0,
                ViewField::<TailNote>::field(&view).0,
                ViewField::<LinkNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(values, (1030, 301, 42));
    let sibling = driver
        .operate(&tail_at(1, 7, 1), |view| {
            (
                ViewField::<TailValue>::field(&view).0,
                ViewField::<TailNote>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!(sibling, (10, 100));
}
