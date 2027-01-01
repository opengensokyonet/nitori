//! Integration tests for `nitori_io` (unit write buffer alloc).

#![feature(impl_trait_in_assoc_type)]
//! `UnitWriteBuffer` allocates nothing: its storage is given and its unit
//! write runs in a slot it holds inline. Alone in its binary, so that no
//! other test allocates meanwhile.
mod units;

use core::pin::pin;
use nitori_io::{adapters::UnitWriteBuffer, prelude::*};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use units::{Units, run};

/// Counts allocations and passes them to the system allocator.
struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

#[allow(unsafe_code)]
// SAFETY: forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Relaxed);
        // SAFETY: the caller upholds `alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller upholds `dealloc`'s contract.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const BYTES: usize = 1000;
const CAPACITY: usize = 16;

#[test]
fn buffering_allocates_nothing() {
    let input: Vec<u8> = (0..BYTES).map(|index| index as u8).collect();
    // A head, the bytes and an end per unit, and a flush.
    let mut units = Units::with_capacity(BYTES + 2 * BYTES.div_ceil(CAPACITY) + 1);
    units.paced = true;

    let before = ALLOCATIONS.load(Relaxed);
    {
        let mut buffer = pin!(UnitWriteBuffer::new(&mut units, [0u8; CAPACITY]).unwrap());
        run(buffer.as_mut().write_all(&input[..], ())).0.unwrap();
        run(buffer.as_mut().flush()).0.unwrap();
    }
    let allocations = ALLOCATIONS.load(Relaxed) - before;

    assert_eq!(allocations, 0);
    assert_eq!(units.units().concat(), input);
    assert_eq!(units.units().len(), BYTES.div_ceil(CAPACITY));
    assert_eq!(units.flushes(), 1);
}
