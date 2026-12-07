//! The wakers of the members of an exclusive Under are those of the member
//! nodes' own components, the same ones the lend point of a member gets.

use nitori_driver::{nitori_hetero::list_pat, structure::KeyAddress};

use crate::*;

#[test]
fn the_wakers_of_exclusive_members_are_the_wakers_of_their_nodes() {
    let mut driver = tree(&[]);
    let mut members = driver
        .operate_named()
        .write_member_waker(&link_at(1, 8), |list_pat![report, mut members]| {
            report.0 += 1;
            let mut seen = Vec::new();
            for (_, list_pat![key, waker, value]) in members.iter_mut() {
                value.0 += 100;
                seen.push((*key, *waker));
            }
            seen
        })
        .unwrap()
        .unwrap();
    members.sort_unstable_by_key(|(key, _)| *key);
    assert_eq!(
        members.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
        [7, 8, 9]
    );
    // Every member has its own waker, and each is the one that its node's
    // component gets when the node is the lend point.
    for (key, waker) in &members {
        let path = if *key == 9 { 2 } else { 1 };
        let own = driver
            .operate_named()
            .own_waker(&link_at(path, *key), |waker| waker)
            .unwrap()
            .unwrap();
        assert_eq!(*waker, own);
    }
    assert_ne!(members[0].1, members[1].1);
    assert_ne!(members[1].1, members[2].1);
    assert_ne!(members[0].1, members[2].1);
    // The members' values were written, and nothing else.
    for (path, link, value) in [(1, 7, 102), (1, 8, 104), (2, 9, 105)] {
        assert_eq!(link_value(&mut driver, path, link), value);
    }
    let report = driver
        .operate(&KeyAddress::here(), |view| {
            nitori_driver::driver::ViewField::<Report>::field(&view).0
        })
        .unwrap()
        .unwrap();
    assert_eq!(report, 1);
}
