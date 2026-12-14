//! The split of a keyed view into its own branch and the others borrows the
//! members where they are.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

use nitori_driver::{need::OwnSplit, nitori_hetero::list_pat};

use crate::*;

struct CountAllocations;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

fn count_allocation() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get().map(|n| n + 1)));
}

// The wrapper preserves the system allocator's allocation contracts.
unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        // SAFETY: the caller supplied the system allocator's required layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        // SAFETY: the caller supplied the system allocator's required layout.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: all allocations and layouts are forwarded to the same allocator.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_allocation();
        // SAFETY: the system allocator allocated the original block.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn without_allocations<T>(f: impl FnOnce() -> T) -> T {
    ALLOCATIONS.set(Some(0));
    let output = f();
    let allocations = ALLOCATIONS.replace(None);
    assert_eq!(allocations, Some(0));
    output
}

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
