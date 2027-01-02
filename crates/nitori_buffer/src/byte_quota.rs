//! A count of bytes several holders share, bounded by a capacity.
//!
//! A [`ByteQuota`] bounds the memory a kind of queued data may hold in all
//! the places it is held at once, such as every datagram waiting for the
//! application across all the incoming connections of an endpoint, where no
//! single queue sees the whole. Whoever is about to hold bytes reserves them
//! first and releases them when it lets go; a [`ByteCharge`] does the
//! releasing when it is dropped, so a holder cannot forget.
//!
//! The quota only counts. It does not keep the bytes, wake anyone or decide
//! what to do with an input it refuses: the holder drops it and counts the
//! drop ([`count_refused`](ByteQuota::count_refused)), since only the holder
//! knows whether a refusal is the end of the input.

use alloc::sync::Arc;
#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicUsize, Ordering};
#[cfg(not(target_has_atomic = "64"))]
use portable_atomic::AtomicU64;

/// The bytes held, in all the places a kind of data is held, bounded by a
/// capacity.
///
/// It is shared through an [`Arc`], and is `Send` and `Sync`.
#[derive(Debug)]
pub struct ByteQuota {
    capacity: usize,
    used: AtomicUsize,
    refused: AtomicU64,
}

impl ByteQuota {
    /// A quota of `capacity` bytes with none used.
    #[must_use]
    pub fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            capacity,
            used: AtomicUsize::new(0),
            refused: AtomicU64::new(0),
        })
    }

    /// The most bytes that can be reserved at once.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The bytes reserved now.
    #[must_use]
    pub fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }

    /// Reserves `bytes`, or reserves nothing and returns `false` when that
    /// would pass the capacity. The caller gives them back with
    /// [`release`](Self::release), once.
    #[must_use = "bytes reserved must be released"]
    pub fn try_reserve(&self, bytes: usize) -> bool {
        self.used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= self.capacity)
            })
            .is_ok()
    }

    /// Gives back `bytes` that [`try_reserve`](Self::try_reserve) reserved.
    ///
    /// Releasing more than was reserved is a bug of the caller; the count
    /// stops at zero instead of wrapping around.
    pub fn release(&self, bytes: usize) {
        let result = self
            .used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                Some(used.saturating_sub(bytes))
            });
        debug_assert!(
            result.is_ok_and(|used| used >= bytes),
            "released more bytes than were reserved"
        );
    }

    /// Reserves `bytes` for as long as the returned [`ByteCharge`] lives, or
    /// returns `None`, reserving nothing, when that would pass the capacity.
    #[must_use]
    pub fn charge(self: &Arc<Self>, bytes: usize) -> Option<ByteCharge> {
        self.try_reserve(bytes).then(|| ByteCharge {
            quota: Arc::clone(self),
            bytes,
        })
    }

    /// Counts one input the holder dropped because of this quota.
    pub fn count_refused(&self) {
        let increment = |n: u64| n.checked_add(1);
        #[cfg(target_has_atomic = "64")]
        let _ = self
            .refused
            .try_update(Ordering::Relaxed, Ordering::Relaxed, increment);
        #[cfg(not(target_has_atomic = "64"))]
        let _ = self
            .refused
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, increment);
    }

    /// How many inputs were counted with [`count_refused`](Self::count_refused), capped at `u64::MAX`.
    #[must_use]
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }
}

/// Bytes reserved in a [`ByteQuota`], released when it is dropped.
#[derive(Debug)]
#[must_use = "the bytes are released as soon as the charge is dropped"]
pub struct ByteCharge {
    quota: Arc<ByteQuota>,
    bytes: usize,
}

impl ByteCharge {
    /// The bytes it holds.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl Drop for ByteCharge {
    fn drop(&mut self) {
        self.quota.release(self.bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::ByteQuota;

    #[test]
    fn reserves_up_to_the_capacity_exactly() {
        let quota = ByteQuota::new(10);
        assert!(quota.try_reserve(4));
        assert!(quota.try_reserve(6));
        assert!(!quota.try_reserve(1));
        assert_eq!(quota.used(), 10);
        quota.release(10);
        assert_eq!(quota.used(), 0);
    }

    #[test]
    fn a_refused_reservation_reserves_nothing() {
        let quota = ByteQuota::new(10);
        assert!(!quota.try_reserve(11));
        assert!(!quota.try_reserve(usize::MAX));
        assert_eq!(quota.used(), 0);
    }

    #[test]
    fn a_charge_releases_when_dropped() {
        let quota = ByteQuota::new(8);
        let charge = quota.charge(8).unwrap();
        assert_eq!(charge.bytes(), 8);
        assert!(quota.charge(1).is_none());
        drop(charge);
        assert_eq!(quota.used(), 0);
        assert!(quota.charge(8).is_some());
    }

    #[test]
    fn refusal_count_saturates_independently_of_reservations() {
        let quota = ByteQuota::new(1);
        quota
            .refused
            .store(u64::MAX - 1, core::sync::atomic::Ordering::Relaxed);
        quota.count_refused();
        assert_eq!(quota.refused(), u64::MAX);
        quota.count_refused();
        assert_eq!(quota.refused(), u64::MAX);
        assert!(quota.try_reserve(1));
        assert_eq!(quota.used(), 1);
    }

    #[test]
    fn refusals_are_counted_by_the_holder() {
        let quota = ByteQuota::new(0);
        assert!(quota.charge(1).is_none());
        assert_eq!(quota.refused(), 0);
        quota.count_refused();
        assert_eq!(quota.refused(), 1);
    }
}
