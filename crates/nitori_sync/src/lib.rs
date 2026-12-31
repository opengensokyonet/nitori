#![no_std]
#![deny(
    unsafe_code,
    unsafe_op_in_unsafe_fn,
    clippy::undocumented_unsafe_blocks
)]
#![deny(missing_docs, rustdoc::broken_intra_doc_links)]
#![doc = include_str!("../README.md")]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]

extern crate alloc;
#[cfg(any(feature = "std", test))]
extern crate std;

use alloc::{boxed::Box, rc::Rc, sync::Arc};
use core::{cell::RefCell, fmt};

pub mod holder;
#[allow(unsafe_code)]
mod intrusive;
mod share;
pub mod transact;
pub mod unwinding;
pub mod wakes;

pub use holder::Holder;
pub use intrusive::{Acquire, Granted, Turn, TurnQueue, Wait, WaitQueue};
pub use share::{IntoShared, IsExclusive, LocalShare, SatisfiesShare, SendShare, SyncShare};
pub use transact::transact;

/// Synchronous access through a mutable handle. No sharing or cloning is required.
pub trait MutState {
    /// The state borrowed by each operation.
    type State: ?Sized;
    /// Runs one operation, bypassing runtime checks when the handle owns the state.
    fn with_mut<R>(&mut self, op: impl FnOnce(&mut Self::State) -> R) -> R;
}

/// Serializes synchronous changes through a shared reference.
///
/// Invoke the operation exactly once and release the borrow before returning.
/// Do not borrow the same state recursively or retain a borrow across an await.
pub trait SharedState: MutState {
    /// Runs one operation with exclusive access to the state.
    fn with<R>(&self, op: impl FnOnce(&mut Self::State) -> R) -> R;
}

/// Direct, unsynchronized access to an owned state through [`MutState`].
///
/// ```compile_fail,E0277
/// use nitori_sync::{Exclusive, SharedState};
/// fn shared(_: impl SharedState) {}
/// shared(Exclusive::new(()));
/// ```
#[repr(transparent)]
#[derive(Debug, Default)]
pub struct Exclusive<T: ?Sized>(pub T);

impl<T> Exclusive<T> {
    /// Wraps the state without allocating.
    pub const fn new(state: T) -> Self {
        Self(state)
    }

    /// Returns the owned state.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: ?Sized> MutState for Exclusive<T> {
    type State = T;
    fn with_mut<R>(&mut self, op: impl FnOnce(&mut T) -> R) -> R {
        op(&mut self.0)
    }
}

impl<T: ?Sized> MutState for RefCell<T> {
    type State = T;
    fn with_mut<R>(&mut self, op: impl FnOnce(&mut T) -> R) -> R {
        op(self.get_mut())
    }
}

impl<T: ?Sized> SharedState for RefCell<T> {
    fn with<R>(&self, op: impl FnOnce(&mut T) -> R) -> R {
        op(&mut self.borrow_mut())
    }
}

#[cfg(feature = "std")]
impl<T: ?Sized> MutState for std::sync::Mutex<T> {
    type State = T;
    fn with_mut<R>(&mut self, op: impl FnOnce(&mut T) -> R) -> R {
        op(self
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

/// Recovers the state even if an earlier operation poisoned the lock.
#[cfg(feature = "std")]
impl<T: ?Sized> SharedState for std::sync::Mutex<T> {
    fn with<R>(&self, op: impl FnOnce(&mut T) -> R) -> R {
        op(&mut self
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

macro_rules! forward_state {
    ($wrapper:ty, $access:ident, $method:ident) => {
        impl<S: $access + ?Sized> MutState for $wrapper {
            type State = S::State;
            fn with_mut<R>(&mut self, op: impl FnOnce(&mut S::State) -> R) -> R {
                (**self).$method(op)
            }
        }

        impl<S: SharedState + ?Sized> SharedState for $wrapper {
            fn with<R>(&self, op: impl FnOnce(&mut S::State) -> R) -> R {
                (**self).with(op)
            }
        }
    };
}

forward_state!(&S, SharedState, with);
forward_state!(Rc<S>, SharedState, with);
forward_state!(Arc<S>, SharedState, with);
forward_state!(&mut S, MutState, with_mut);
forward_state!(Box<S>, MutState, with_mut);

/// How state shared between the users of a library is synchronized: one
/// family of wrappers (`Synchronization`), which the host chooses once.
///
/// The library builds each wrapper with [`share`](Self::share) and clones it
/// for every user; a clone is the same state. Whether the library's values
/// are `Send` and `Sync` follows from the family.
pub trait Synchronization: 'static {
    /// The wrapper of state of type `T`.
    type SharedState<T>: SharedState<State = T> + Clone;
    /// The share requirement that suits the family when the host does not
    /// choose another: [`LocalShare`], [`SendShare`] or [`SyncShare`].
    type DefaultShare;
    /// `state`, in a new wrapper.
    fn share<T>(state: T) -> Self::SharedState<T>;
}

/// The family of state on one thread (`RefCellSynchronization`): each state
/// in a cell behind an `Rc`.
///
/// Nothing of it is `Send` or `Sync`.
pub enum RefCellSynchronization {}

impl fmt::Debug for RefCellSynchronization {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {}
    }
}

impl Synchronization for RefCellSynchronization {
    type SharedState<T> = Rc<RefCell<T>>;
    type DefaultShare = LocalShare;
    fn share<T>(state: T) -> Rc<RefCell<T>> {
        Rc::new(RefCell::new(state))
    }
}

/// The family of state shared between threads (`MutexSynchronization`):
/// each state behind a mutex in an `Arc`.
///
/// Its wrappers are `Send` and `Sync` when the state is `Send`.
#[cfg(feature = "std")]
pub enum MutexSynchronization {}

#[cfg(feature = "std")]
impl fmt::Debug for MutexSynchronization {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {}
    }
}

#[cfg(feature = "std")]
impl Synchronization for MutexSynchronization {
    type SharedState<T> = Arc<std::sync::Mutex<T>>;
    type DefaultShare = SyncShare;
    fn share<T>(state: T) -> Arc<std::sync::Mutex<T>> {
        Arc::new(std::sync::Mutex::new(state))
    }
}

#[cfg(test)]
mod tests;
