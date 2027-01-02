#![no_std]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![doc = include_str!("../README.md")]

#[cfg(test)]
extern crate alloc;
#[cfg(test)]
extern crate std;

#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;
use core::{
    any::TypeId,
    fmt,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(not(target_has_atomic = "64"))]
use portable_atomic::AtomicU64;

/// A value that no other allocation in this process returns.
///
/// Each [`UniqueId::allocate`] call returns a value different from every
/// other `UniqueId` in the process. Equality, hashing and ordering compare
/// that value; the order is total but its meaning is unspecified. The value
/// itself is not exposed and cannot be rebuilt from a number, so a `UniqueId`
/// is meaningful only within the process that allocated it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UniqueId(u64);

impl UniqueId {
    /// Allocate a value distinct from every earlier allocation.
    ///
    /// Values are never reused.
    ///
    /// # Panics
    ///
    /// Panics rather than repeat a value once the process has made 2^64
    /// allocations, which at one per nanosecond would take more than 580
    /// years.
    #[must_use]
    pub fn allocate() -> Self {
        static IDS: Counter = Counter {
            next: AtomicU64::new(0),
            last_taken: AtomicBool::new(false),
        };
        IDS.allocate()
    }
}

struct Counter {
    next: AtomicU64,
    // Once next reaches MAX it stays there. Distinguish MAX being
    // available from all 2^64 values having been issued.
    last_taken: AtomicBool,
}

impl Counter {
    fn allocate(&self) -> UniqueId {
        // Uniqueness is the only requirement: no other memory is published
        // through the counter, so relaxed ordering suffices. Unlike
        // `fetch_add`, the exchange leaves the counter at its last value once
        // it is exhausted instead of wrapping it to an earlier one.
        let mut current = self.next.load(Ordering::Relaxed);
        loop {
            let Some(next) = current.checked_add(1) else {
                assert!(
                    !self.last_taken.swap(true, Ordering::Relaxed),
                    "process-unique values are exhausted"
                );
                return UniqueId(current);
            };
            match self.next.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return UniqueId(current),
                Err(actual) => current = actual,
            }
        }
    }
}

impl fmt::Debug for UniqueId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("UniqueId").field(&self.0).finish()
    }
}

/// An identity unique within the process, labelled with the type that owns
/// it.
///
/// An `Identity` pairs the [`TypeId`] of a type parameter with a newly
/// allocated [`UniqueId`]. Equality, hashing and ordering compare that pair
/// and nothing else, so they agree with one another; the order is total but
/// its meaning is unspecified.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Identity {
    type_id: TypeId,
    unique: UniqueId,
}

impl Identity {
    /// Allocate a new identity owned by type `T`.
    ///
    /// `T` labels the identity and is otherwise unused; no value of it is
    /// needed or kept.
    ///
    /// # Panics
    ///
    /// Panics if [`UniqueId::allocate`] does.
    #[must_use]
    pub fn new<T: ?Sized + 'static>() -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            unique: UniqueId::allocate(),
        }
    }

    /// The [`TypeId`] of the type that owns this identity.
    ///
    /// This is the `TypeId` of the type parameter given to [`Identity::new`],
    /// not that of `Identity` itself.
    #[must_use]
    pub fn owner_type_id(&self) -> TypeId {
        self.type_id
    }
}

/// Programs that must not compile.
///
/// Neither type is `Copy`, so that their representation can grow:
///
/// ```compile_fail,E0277
/// fn copy<T: Copy>() {}
/// copy::<nitori_id::UniqueId>();
/// ```
///
/// ```compile_fail,E0277
/// fn copy<T: Copy>() {}
/// copy::<nitori_id::Identity>();
/// ```
///
/// Neither can be built from a number or by default:
///
/// ```compile_fail,E0277
/// let _: nitori_id::UniqueId = 0u64.into();
/// ```
///
/// ```compile_fail,E0277
/// let _: nitori_id::UniqueId = Default::default();
/// ```
///
/// ```compile_fail,E0277
/// let _: nitori_id::Identity = Default::default();
/// ```
#[cfg(doctest)]
pub struct CompileFail;

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn the_last_value_is_allocated_once() {
        let ids = Counter {
            next: AtomicU64::new(u64::MAX - 1),
            last_taken: AtomicBool::new(false),
        };
        assert_eq!(ids.allocate().0, u64::MAX - 1);
        assert_eq!(ids.allocate().0, u64::MAX);
        for _ in 0..2 {
            assert!(std::panic::catch_unwind(|| ids.allocate()).is_err());
        }
    }

    #[test]
    fn concurrent_allocations_issue_each_remaining_value_once() {
        const THREADS: usize = 8;
        let ids = Counter {
            next: AtomicU64::new(u64::MAX - 1),
            last_taken: AtomicBool::new(false),
        };
        let start = std::sync::Barrier::new(THREADS);
        let mut issued = Vec::new();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        ids.allocate()
                    })
                })
                .collect();
            for worker in workers {
                match worker.join() {
                    Ok(id) => issued.push(id.0),
                    Err(panic) => assert_eq!(
                        panic.downcast_ref::<&str>(),
                        Some(&"process-unique values are exhausted")
                    ),
                }
            }
        });
        issued.sort_unstable();
        assert_eq!(issued, [u64::MAX - 1, u64::MAX]);
    }

    #[test]
    fn type_separates_equal_unique_values() {
        let identity = Identity::new::<u8>();
        let other_type = Identity {
            type_id: TypeId::of::<u16>(),
            unique: identity.unique.clone(),
        };
        assert_ne!(identity, other_type);
        assert_ne!(identity.cmp(&other_type), core::cmp::Ordering::Equal);
    }
}
