//! Addresses of the lend point, of members and of At targets.

use nitori_driver::nitori_hetero::list_pat;

use crate::*;

#[test]
fn addresses_of_the_lend_point_members_and_at_targets() {
    let mut driver = tree(&[]);
    let (own, members, path) = driver
        .operate_named()
        .addresses(&link_at(2, 9), |list_pat![own, members, path]| {
            let members = members
                .iter()
                .map(|(_, list_pat![address, value])| (address.clone(), value.0))
                .collect::<Vec<_>>();
            (own, members, path)
        })
        .unwrap()
        .unwrap();
    assert_eq!(own, link_at(2, 9));
    assert_eq!(path, path_at(2));
    assert_eq!(members.len(), 3);
    for (path, key, value) in [(1, 7, 2), (1, 8, 4), (2, 9, 5)] {
        assert!(members.contains(&(link_at(path, key), value)));
    }
}

#[test]
fn member_addresses_next_to_an_exclusive_borrow() {
    let mut driver = tree(&[]);
    let (own, members) = driver
        .operate_named()
        .addresses_mut(&path_at(1), |list_pat![mark, own, mut members]| {
            mark.0 = 1;
            let mut addresses = Vec::new();
            members
                .iter_mut()
                .for_each(|(_, list_pat![address, value])| {
                    value.0 *= 2;
                    addresses.push(address.clone());
                });
            (own, addresses)
        })
        .unwrap()
        .unwrap();
    assert_eq!(own, path_at(1));
    assert_eq!(members.len(), 2);
    assert!(members.contains(&link_at(1, 7)));
    assert!(members.contains(&link_at(1, 8)));
    assert_eq!(link_value(&mut driver, 1, 7), 4);
    assert_eq!(link_value(&mut driver, 2, 9), 5);
}
