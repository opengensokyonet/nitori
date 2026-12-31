//! Finish independent cleanup steps before propagating a panic.
//!
//! Catching requires `std` and an unwinding panic runtime. Without `std`
//! operations run directly and a panic interrupts the sequence.

use core::fmt;

type Payload = alloc::boxed::Box<dyn core::any::Any + Send>;

/// A caught panic. Dropping it discards the payload, even if its destructor panics.
#[must_use = "resume the panic unless intentionally suppressing it"]
pub struct Panic(
    #[cfg(feature = "std")] Option<Payload>,
    #[cfg(not(feature = "std"))] !,
    // Mirror all payload auto-traits even when no panic can be caught.
    #[cfg(not(feature = "std"))] core::marker::PhantomData<Payload>,
);

impl Panic {
    /// Continues the original unwind without calling the panic hook again.
    pub fn resume(self) -> ! {
        #[cfg(feature = "std")]
        {
            let mut panic = self;
            // Only resume and Drop take the payload, both consume this value.
            std::panic::resume_unwind(panic.0.take().expect("live panic"))
        }
        #[cfg(not(feature = "std"))]
        match self.0 {}
    }
}

impl Drop for Panic {
    fn drop(&mut self) {
        #[cfg(feature = "std")]
        if let Some(payload) = self.0.take()
            && let Err(nested) =
                std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| drop(payload)))
        {
            // This new payload could panic on drop too, indefinitely.
            core::mem::forget(nested);
        }
    }
}

impl fmt::Debug for Panic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Panic").finish_non_exhaustive()
    }
}

/// Runs an operation, returning its panic with `std` enabled.
///
/// The caller must maintain its own invariants across unwinding. This function
/// does not roll back changes to borrowed state.
pub fn catch<R>(op: impl FnOnce() -> R) -> Result<R, Panic> {
    #[cfg(feature = "std")]
    return std::panic::catch_unwind(core::panic::AssertUnwindSafe(op)).map_err(|p| Panic(Some(p)));
    #[cfg(not(feature = "std"))]
    Ok(op())
}

fn unwinding() -> bool {
    #[cfg(feature = "std")]
    return std::thread::panicking();
    #[cfg(not(feature = "std"))]
    false
}

/// Runs cleanup in call order. Finishing or dropping resumes the first panic
/// unless the thread is already unwinding.
#[derive(Debug, Default)]
#[must_use = "run cleanup steps and finish the sequence"]
pub struct Steps(Option<Panic>);

impl Steps {
    /// Starts an empty sequence.
    pub const fn new() -> Self {
        Self(None)
    }

    /// Runs one step immediately and remembers its panic if it was first.
    pub fn run(&mut self, step: impl FnOnce()) {
        if let Err(panic) = catch(step)
            && self.0.is_none()
            && !unwinding()
        {
            self.0 = Some(panic);
        }
    }

    /// Propagates the first failure, suppressing secondary panics during unwind.
    pub fn finish(self) {
        drop(self);
    }

    /// Returns the result of an earlier operation. Its panic takes precedence
    /// over any cleanup panic. If cleanup failed, drops a successful output as
    /// one more isolated step before resuming the failure.
    ///
    /// An operation returning `Err` must have run outside an existing unwind.
    /// For destructor cleanup use [`run`](Self::run) and [`finish`](Self::finish).
    pub fn finish_with<R>(mut self, output: Result<R, Panic>) -> R {
        let output = match output {
            Ok(value) => value,
            Err(panic) => {
                drop(self.0.take());
                panic.resume()
            }
        };
        if self.0.is_none() || unwinding() {
            return output;
        }
        self.run(|| drop(output));
        self.finish();
        unreachable!("a failed step resumes its panic")
    }
}

impl Drop for Steps {
    fn drop(&mut self) {
        if let Some(panic) = self.0.take()
            && !unwinding()
        {
            panic.resume();
        }
    }
}

// Check both library configurations, independently of test feature unification.
const _: fn() = || {
    use crate::wakes::WakeBatch;
    fn send_unpin<T: Send + Unpin>() {}
    send_unpin::<Panic>();
    send_unpin::<Steps>();
    send_unpin::<WakeBatch>();

    // Any additional applicable impl makes the inferred tag ambiguous.
    trait Check<Tag> {
        fn check() {}
    }
    impl<T> Check<()> for T {}
    impl<T: Sync> Check<u8> for T {}
    impl<T: core::panic::UnwindSafe> Check<u16> for T {}
    impl<T: core::panic::RefUnwindSafe> Check<u32> for T {}
    <Panic as Check<_>>::check();
    <Steps as Check<_>>::check();
    <WakeBatch as Check<_>>::check();
};
