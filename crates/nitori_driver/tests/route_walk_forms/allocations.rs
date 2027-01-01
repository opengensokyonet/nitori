//! The split of a keyed view into its own branch and the others borrows the
//! members where they are.

use nitori_driver::{need::OwnSplit, nitori_hetero::list_pat};
use nitori_driver_allocations::{CountAllocations, without_allocations};

use crate::*;

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

#[test]
fn splitting_members_with_several_in_each_part_does_not_allocate() {
    let mut driver = tree(&[]);
    // Path 1 has links 7 and 8, path 2 links 9, 10 and 11.
    assert_eq!(
        driver.operate(&path_at(2), |view| {
            for link in [(10, 6), (11, 7)] {
                view.requests.push(NodeRequest::new(
                    path_at(2),
                    AddUnderPath::Link(link.0, link.1),
                ));
            }
        }),
        Ok(Some(()))
    );
    let mut seen = driver
        .operate_named()
        .nested_above(&KeyAddress::here(), |mut paths| {
            paths
                .iter_mut()
                .map(|(_, list_pat![path, _, links])| {
                    // The links of the path being visited are its own.
                    let (own, others, total) = without_allocations(|| {
                        let OwnSplit { own, others } = links.split_own();
                        (own.len(), others.len(), own.len() + others.len())
                    });
                    (*path, own, others, total)
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
        .unwrap();
    seen.sort_unstable();
    assert_eq!(seen, [(1, 2, 3, 5), (2, 3, 2, 5)]);
}
