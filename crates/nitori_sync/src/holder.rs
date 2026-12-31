//! Count independent owners of one operation separately from references to
//! its state. Keep the holder private in the handle and consume it on release.
//! If the handle wraps a lower capability, also check that capability's
//! exclusivity. A holder counts only its own family.

use crate::{IntoShared, IsExclusive, LocalShare, SendShare, SyncShare};
use alloc::{rc::Rc, sync::Arc};

mod sealed {
    pub trait Sealed {}
}

/// A sealed ownership token. Every holder must participate in [`into_last`](Self::into_last)
/// (or [`let_go`](Self::let_go)) for exactly one caller to observe the last release.
/// Dropping a token silently gives up its chance to observe that event.
pub trait Holder: sealed::Sealed + IsExclusive + Sized {
    /// Metadata shared by all copies of this token.
    type Data;
    /// Borrows the shared metadata without exposing the reference count.
    fn data(&self) -> &Self::Data;
    /// Consumes this token and returns the metadata only on the last release.
    fn into_last(self) -> Option<Self::Data>;
    /// Consumes this token and reports whether it was the last.
    fn let_go(self) -> bool {
        self.into_last().is_some()
    }
}

/// The initial, allocation-free token. Only [`IntoShared`] grants cloning.
///
/// ```compile_fail,E0599
/// use nitori_sync::holder::Sole;
/// let token = Sole::new(());
/// let copy = token.clone();
/// ```
#[derive(Debug, Default)]
pub struct Sole<T = ()>(T);

impl<T> Sole<T> {
    /// Starts a new ownership family with private metadata.
    pub const fn new(data: T) -> Self {
        Self(data)
    }
}
impl<T> sealed::Sealed for Sole<T> {}
impl<T> IsExclusive for Sole<T> {
    fn is_exclusive(&self) -> bool {
        true
    }
}
impl<T> Holder for Sole<T> {
    type Data = T;
    fn data(&self) -> &T {
        &self.0
    }
    fn into_last(self) -> Option<T> {
        Some(self.0)
    }
}

macro_rules! counted {
    ($name:ident, $ptr:ident) => {
        #[doc = concat!("A cloneable ownership token counted by a private `", stringify!($ptr), "`.")]
        #[derive(Debug)]
        pub struct $name<T = ()>($ptr<T>);

        impl<T> sealed::Sealed for $name<T> {}
        impl<T> Clone for $name<T> {
            fn clone(&self) -> Self {
                Self(self.0.clone())
            }
        }
        impl<T> IsExclusive for $name<T> {
            fn is_exclusive(&self) -> bool {
                // No weak reference escapes, so only another holder can clone.
                $ptr::strong_count(&self.0) == 1
            }
        }
        impl<T> Holder for $name<T> {
            type Data = T;
            fn data(&self) -> &T {
                &self.0
            }
            fn into_last(self) -> Option<T> {
                $ptr::into_inner(self.0)
            }
        }
    };
}
counted!(RcCounted, Rc);
counted!(ArcCounted, Arc);

impl<T> IntoShared<LocalShare> for Sole<T> {
    type Shared = RcCounted<T>;
    fn into_shared(self) -> Self::Shared {
        RcCounted(Rc::new(self.0))
    }
}
impl<T: Send + Sync> IntoShared<SendShare> for Sole<T> {
    type Shared = ArcCounted<T>;
    fn into_shared(self) -> Self::Shared {
        ArcCounted(Arc::new(self.0))
    }
}
impl<T: Send + Sync> IntoShared<SyncShare> for Sole<T> {
    type Shared = ArcCounted<T>;
    fn into_shared(self) -> Self::Shared {
        ArcCounted(Arc::new(self.0))
    }
}
