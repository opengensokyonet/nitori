/// The requirement of a share whose clones stay on one thread
/// (`LocalShare`): `Clone`.
#[derive(Debug)]
pub enum LocalShare {}

/// The requirement of a share whose clones can each move to another thread
/// (`SendShare`): `Clone + Send`.
#[derive(Debug)]
pub enum SendShare {}

/// The requirement of a share whose clones can move to other threads and be
/// referenced from several at once (`SyncShare`): `Clone + Send + Sync`.
///
/// Both halves count. A cell can move between threads but not be referenced
/// from several:
///
/// ```compile_fail,E0277
/// use std::cell::Cell;
///
/// use nitori_sync::{SatisfiesShare, SyncShare};
///
/// fn assert_sync_share<T: SatisfiesShare<SyncShare>>() {}
/// assert_sync_share::<Cell<u32>>();
/// ```
///
/// and a value tied to the thread that locked a mutex can be referenced from
/// several but not move:
///
/// ```compile_fail,E0277
/// use std::{marker::PhantomData, sync::MutexGuard};
///
/// use nitori_sync::{SatisfiesShare, SyncShare};
///
/// #[derive(Clone)]
/// struct Locked(PhantomData<MutexGuard<'static, ()>>);
///
/// fn assert_sync_share<T: SatisfiesShare<SyncShare>>() {}
/// assert_sync_share::<Locked>();
/// ```
#[derive(Debug)]
pub enum SyncShare {}

mod sealed {
    pub trait Sealed<R> {}
    impl<T: Clone> Sealed<super::LocalShare> for T {}
    impl<T: Clone + Send> Sealed<super::SendShare> for T {}
    impl<T: Clone + Send + Sync> Sealed<super::SyncShare> for T {}
}

/// A type that meets the share requirement `R` (`SatisfiesShare`): one of
/// [`LocalShare`], [`SendShare`] and [`SyncShare`].
///
/// Every type within the bounds of a requirement meets it. The trait is
/// sealed: no other type can claim to, and no other requirement can be added.
///
/// ```compile_fail,E0277
/// use nitori_sync::SatisfiesShare;
///
/// enum PinnedShare {}
///
/// #[derive(Clone)]
/// struct Handle;
/// impl SatisfiesShare<PinnedShare> for Handle {}
/// ```
///
/// Generic code learns only `Clone` from this bound. Code that moves a clone
/// to another thread states `Send` as well, for example
/// `H: IntoShared<SendShare, Shared: Send>`.
pub trait SatisfiesShare<R>: Clone + sealed::Sealed<R> {}

impl<T: Clone> SatisfiesShare<LocalShare> for T {}
impl<T: Clone + Send> SatisfiesShare<SendShare> for T {}
impl<T: Clone + Send + Sync> SatisfiesShare<SyncShare> for T {}

/// A handle that turns into one its holders can clone (`IntoShared`), where
/// `R` says how the clones are to be shared.
///
/// A type implements this for each requirement it supports, and can give each
/// its cheapest form: a count without atomics for [`LocalShare`], an atomic
/// one for [`SendShare`]. Supporting a stricter requirement does not supply
/// the looser ones, which would then pay for the stricter. How the clones
/// reach their common state is the implementation's own business.
///
/// ```
/// use std::{rc::Rc, sync::Arc};
///
/// use nitori_sync::{IntoShared, LocalShare, SendShare};
///
/// struct Ticket(u64);
///
/// impl IntoShared<LocalShare> for Ticket {
///     type Shared = Rc<Ticket>;
///     fn into_shared(self) -> Rc<Ticket> {
///         Rc::new(self)
///     }
/// }
///
/// impl IntoShared<SendShare> for Ticket {
///     type Shared = Arc<Ticket>;
///     fn into_shared(self) -> Arc<Ticket> {
///         Arc::new(self)
///     }
/// }
///
/// fn split<R, H: IntoShared<R>>(handle: H) -> [H::Shared; 2] {
///     let shared = handle.into_shared();
///     [shared.clone(), shared]
/// }
///
/// let [kept, given] = split::<LocalShare, _>(Ticket(7));
/// assert_eq!(kept.0, given.0);
/// ```
///
/// An implementation whose result falls short of the requirement does not
/// compile:
///
/// ```compile_fail,E0277
/// use std::rc::Rc;
///
/// use nitori_sync::{IntoShared, SendShare};
///
/// struct Ticket(u64);
///
/// impl IntoShared<SendShare> for Ticket {
///     type Shared = Rc<Ticket>;
///     fn into_shared(self) -> Rc<Ticket> {
///         Rc::new(self)
///     }
/// }
/// ```
pub trait IntoShared<R> {
    /// The handle that can be cloned. It can be a different type.
    type Shared: SatisfiesShare<R>;
    /// Gives up the exclusive handle for one that can be cloned.
    fn into_shared(self) -> Self::Shared;
}

/// Whether this holder alone can operate what it holds (`IsExclusive`).
///
/// A type can support both sharing and this check: a handle may be `Clone`
/// and exclusive until its first clone, and exclusive again once the last
/// other one is gone.
///
/// The answer holds while the holder does not share it again. An operation
/// that needs exclusive ownership takes its input by value and checks it
/// then; an earlier check does not stand in for that one, since the input may
/// have been shared in between.
pub trait IsExclusive {
    /// Whether no other holder can operate the same thing independently, and
    /// none can come to unless this one shares it again.
    ///
    /// Only the ability to operate counts. State that something else keeps
    /// alive without being able to operate on it is not another holder, so a
    /// count of references to that state does not answer this.
    fn is_exclusive(&self) -> bool;
}
