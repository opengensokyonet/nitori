//! Integration tests for `nitori_io` (segment join alloc).

#![feature(impl_trait_in_assoc_type)]
//! `SegmentJoin` allocates nothing, with a slot of its own or a borrowed
//! one. Alone in its binary, so that no other test allocates meanwhile.
mod frames;

use core::pin::pin;
use frames::{DATA, Frames, NextData, run};
use nitori_call::CallSlot;
use nitori_io::{adapters::SegmentJoin, prelude::*};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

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

const SEGMENTS: usize = 200;

/// Segments of one byte each, every other one preceded by one to skip.
fn data() -> Vec<u8> {
    let mut data = Vec::new();
    for index in 0..SEGMENTS {
        if index % 2 == 0 {
            data.extend_from_slice(&[7, 1, b'x']);
        }
        data.extend_from_slice(&[DATA, 1, index as u8]);
    }
    data
}

fn allocations(read: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.load(Relaxed);
    read();
    ALLOCATIONS.load(Relaxed) - before
}

#[test]
fn joining_allocates_nothing() {
    let data = data();
    let expected: Vec<u8> = (0..SEGMENTS).map(|index| index as u8).collect();
    let mut out = Vec::with_capacity(SEGMENTS + 1);

    let mut stream = pin!(SegmentJoin::new(Frames::new(&data)));
    let owned = allocations(|| {
        for _ in 0..SEGMENTS {
            let value = run(stream.as_mut().read_array::<1>()).0.unwrap().value;
            out.extend_from_slice(&value);
        }
        assert_eq!(
            run(stream.as_mut().read_to_end(&mut out)).0.unwrap().count,
            0
        );
    });
    assert_eq!(out, expected);

    out.clear();
    let mut source = Frames::new(&data);
    let mut slot = pin!(CallSlot::<Frames<'_>, NextData>::new());
    let borrowed = allocations(|| {
        let mut stream = SegmentJoin::borrowing(&mut source, slot.as_mut());
        assert_eq!(
            run(stream.read_to_end_unpin(&mut out)).0.unwrap().count,
            SEGMENTS
        );
    });
    assert_eq!(out, expected);

    assert_eq!((owned, borrowed), (0, 0));
}
