//! Allocation checks shared by driver integration tests.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

/// System allocator that counts requests on the current test thread.
pub struct CountAllocations;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

fn count_allocation() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get().map(|n| n.saturating_add(1))));
}

#[allow(unsafe_code)]
// SAFETY: every operation forwards its arguments unchanged to System.
// The thread-local counter holds no resources and cannot unwind.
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

/// Runs a closure and asserts that the installed `CountAllocations`
/// allocator saw no allocation or reallocation on this thread.
pub fn without_allocations<T>(f: impl FnOnce() -> T) -> T {
    ALLOCATIONS.set(Some(0));
    let output = f();
    let allocations = ALLOCATIONS.replace(None);
    assert_eq!(allocations, Some(0));
    output
}
