//! `AtomicWaker` of `futures-core` 0.3.34 over loom's atomics and cell, with
//! the same states, orderings and order of steps. The copyright is that of the
//! futures-rs authors, licensed under Apache-2.0 OR MIT.
use core::task::Waker;

use loom::{
    cell::UnsafeCell,
    sync::atomic::{
        AtomicUsize,
        Ordering::{AcqRel, Acquire, Release},
    },
};

const WAITING: usize = 0;
const REGISTERING: usize = 0b01;
const WAKING: usize = 0b10;

#[derive(Debug)]
pub(crate) struct AtomicWaker {
    state: AtomicUsize,
    waker: UnsafeCell<Option<Waker>>,
    /// The clone callback can unwind while the slot holds REGISTERING.
    pub(crate) clone_waker: fn(&Waker) -> Waker,
}

// SAFETY: `state` lets one thread at a time at the cell, which loom checks,
// and a `Waker` is `Send` and `Sync`.
unsafe impl Send for AtomicWaker {}
// SAFETY: as above.
unsafe impl Sync for AtomicWaker {}

impl AtomicWaker {
    pub(crate) fn new() -> Self {
        Self {
            state: AtomicUsize::new(WAITING),
            waker: UnsafeCell::new(None),
            clone_waker: Waker::clone,
        }
    }

    pub(crate) fn register(&self, waker: &Waker) {
        match self
            .state
            .compare_exchange(WAITING, REGISTERING, Acquire, Acquire)
            .unwrap_or_else(|state| state)
        {
            WAITING => {
                self.waker.with_mut(|slot| {
                    // SAFETY: `REGISTERING` is held.
                    let slot = unsafe { &mut *slot };
                    match slot {
                        Some(old) if old.will_wake(waker) => {}
                        _ => *slot = Some((self.clone_waker)(waker)),
                    }
                });
                if let Err(actual) =
                    self.state
                        .compare_exchange(REGISTERING, WAITING, AcqRel, Acquire)
                {
                    assert_eq!(actual, REGISTERING | WAKING);
                    // SAFETY: `REGISTERING` is still held.
                    let waker = self.waker.with_mut(|slot| unsafe { (*slot).take() });
                    self.state.swap(WAITING, AcqRel);
                    waker.expect("registered just above").wake();
                }
            }
            WAKING => waker.wake_by_ref(),
            state => assert!(state == REGISTERING || state == (REGISTERING | WAKING)),
        }
    }

    pub(crate) fn wake(&self) {
        if let Some(waker) = self.take() {
            waker.wake();
        }
    }

    pub(crate) fn take(&self) -> Option<Waker> {
        if self.state.fetch_or(WAKING, AcqRel) == WAITING {
            // SAFETY: `WAKING` is held.
            let waker = self.waker.with_mut(|slot| unsafe { (*slot).take() });
            let old = self.state.swap(WAITING, Release);
            assert_eq!(old, WAKING);
            waker
        } else {
            None
        }
    }
}
