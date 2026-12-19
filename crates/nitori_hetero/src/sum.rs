//! Ordered sums with one active alternative.
//!
//! A sum has up to seven alternatives per segment. Its first segment may be
//! short, and each following segment is full. Use [`Sum!`] to declare the sum
//! from the alternatives in order. Positions are local to their segment:
//! `In<P>` selects slot `P` of the first segment, and `Next<I>` addresses the
//! following segment. Recompute positions when the sum's layout changes.
//!
//! A unique alternative can be selected by its type. For a repeated type,
//! supply a position explicitly.
//!
//! ```
//! use nitori_hetero::{position::{In, Next}, sum::{Sum, get, inject, take}};
//!
//! type Choice = Sum![u8, bool, char, u16, u32, u64, i32, u8];
//! let value: Choice = inject::<_, Next<In<6>>, _>(7_u8);
//! assert_eq!(get::<u8, In<0>, _>(&value), None);
//! assert_eq!(take::<u8, Next<In<6>>, _>(value), Some(7));
//! ```
//!
//! Requesting a type absent from the sum is a compile-time error.
//!
//! ```compile_fail,E0277
//! use nitori_hetero::sum::{get, Sum};
//! let value: Sum![bool] = nitori_hetero::sum::inject(true);
//! let _ = get::<u8, _, _>(&value);
//! ```
//!
//! Type selection is ambiguous when the type occurs more than once.
//!
//! ```compile_fail,E0283
//! use nitori_hetero::sum::{inject, Sum};
//! let _: Sum![bool, bool] = inject(true);
//! ```

mod macros;
mod segments;

use core::any::Any;

pub use crate::{Sum, for_sum_shapes};
pub use segments::{Sum1, Sum2, Sum3, Sum4, Sum5, Sum6, Sum7};

mod sealed {
    pub trait Sum {}
    pub trait FullSum {}
}

/// The empty sum, which has no active alternative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sum0 {}

/// A canonical segmented sum.
///
/// This trait is sealed. Its front insertion and splitting operations are
/// available even when the concrete layout of the sum is unknown.
///
/// ```
/// use nitori_hetero::sum::Sum;
///
/// fn extend<S: Sum, T>(tail: S) -> S::Prepended<T> {
///     tail.inject_tail()
/// }
///
/// let tail: Sum![&str, bool] = nitori_hetero::sum::inject("borrowed");
/// let extended = extend::<_, u8>(tail);
/// let rest = <Sum![&str, bool] as Sum>::split_head::<u8>(extended).unwrap_err();
/// assert_eq!(nitori_hetero::sum::get::<&str, _, _>(&rest), Some(&"borrowed"));
/// ```
pub trait Sum: sealed::Sum + Sized {
    /// The sum with one new first alternative.
    type Prepended<T>: Sum;

    /// Injects a value into the new first alternative.
    fn inject_head<T>(value: T) -> Self::Prepended<T>;

    /// Injects a value of the original sum into the extended sum.
    fn inject_tail<T>(self) -> Self::Prepended<T>;

    /// Splits an extended sum into its first alternative or the original sum.
    fn split_head<T>(sum: Self::Prepended<T>) -> Result<T, Self>;

    /// Injects a value into the first alternative whose type is `T`.
    ///
    /// The alternative is found at run time, so `T` need not be known to
    /// occur in the sum. Returns the value when no alternative has type `T`.
    /// Types are compared by their [`TypeId`](core::any::TypeId), which is
    /// why the value and the sum are `'static`.
    ///
    /// ```
    /// use nitori_hetero::sum::{Sum, Sum3};
    ///
    /// type Choice = Sum![u8, bool, u8];
    /// assert_eq!(Choice::try_inject(7_u8), Ok(Sum3::V0(7)));
    /// assert_eq!(Choice::try_inject('a'), Err('a'));
    /// ```
    fn try_inject<T: 'static>(value: T) -> Result<Self, T>
    where
        Self: 'static;

    /// Injects a value into the alternative that is active in `self`.
    ///
    /// Returns the value when the type of that alternative is not `T`. Unlike
    /// [`try_inject`](Self::try_inject), this selects among alternatives of a
    /// repeated type: the new sum has the same active alternative as `self`.
    ///
    /// ```
    /// use nitori_hetero::sum::{Sum, Sum3};
    ///
    /// type Choice = Sum![u8, bool, u8];
    /// let last: Choice = Sum3::V2(1);
    /// assert_eq!(last.try_inject_same_alternative(7_u8), Ok(Sum3::V2(7)));
    /// assert_eq!(last.try_inject_same_alternative(true), Err(true));
    /// ```
    fn try_inject_same_alternative<T: 'static>(&self, value: T) -> Result<Self, T>
    where
        Self: 'static;
}

/// Converts a value to `U` when `T` and `U` are the same type.
fn same_type<T: 'static, U: 'static>(value: T) -> Result<U, T> {
    let mut source = Some(value);
    let mut target = None::<U>;
    if let Some(same) = (&mut source as &mut dyn Any).downcast_mut::<Option<U>>() {
        core::mem::swap(same, &mut target);
    }
    match (target, source) {
        (Some(value), _) => Ok(value),
        (None, Some(value)) => Err(value),
        // Invariant: only the swap takes the value out of `source`, and the
        // swap puts it into `target`.
        (None, None) => unreachable!("the value is in the source or in the target"),
    }
}

/// A full segment or the empty end of a sum.
///
/// This sealed trait bounds a segment's tail. A short segment can only be
/// used at the front of a sum.
///
/// ```compile_fail,E0277
/// use nitori_hetero::sum::{Sum1, Sum2};
/// fn invalid_tail(_: Sum2<bool, u8, Sum1<u16>>) {}
/// ```
pub trait FullSum: Sum + sealed::FullSum {}

impl sealed::Sum for Sum0 {}
impl sealed::FullSum for Sum0 {}
impl FullSum for Sum0 {}

impl Sum for Sum0 {
    type Prepended<T> = Sum1<T>;

    fn inject_head<T>(value: T) -> Sum1<T> {
        Sum1::V0(value)
    }

    fn inject_tail<T>(self) -> Sum1<T> {
        match self {}
    }

    fn split_head<T>(sum: Sum1<T>) -> Result<T, Self> {
        Ok(sum.extract())
    }

    fn try_inject<T: 'static>(value: T) -> Result<Self, T> {
        Err(value)
    }

    fn try_inject_same_alternative<T: 'static>(&self, _: T) -> Result<Self, T> {
        match *self {}
    }
}

/// An alternative of type `T` at position `I`.
#[diagnostic::on_unimplemented(
    message = "cannot select an alternative of type `{T}` in this sum",
    label = "no alternative matches the requested type and position"
)]
pub trait Alternative<T, I>: Sum {
    /// Injects a value into this alternative.
    fn inject(value: T) -> Self;

    /// Borrows the active value if it is this alternative.
    fn get(&self) -> Option<&T>;

    /// Takes the active value if it is this alternative, dropping the sum
    /// otherwise.
    fn take(self) -> Option<T>;
}

/// Injects the selected alternative. The position can be inferred when the
/// alternative's type is unique in the sum.
pub fn inject<T, I, S: Alternative<T, I>>(value: T) -> S {
    S::inject(value)
}

/// Borrows the active value if it is the selected alternative.
pub fn get<T, I, S: Alternative<T, I>>(sum: &S) -> Option<&T> {
    sum.get()
}

/// Takes the active value if it is the selected alternative.
pub fn take<T, I, S: Alternative<T, I>>(sum: S) -> Option<T> {
    sum.take()
}

/// Removes one alternative and preserves the order of the others.
#[diagnostic::on_unimplemented(
    message = "cannot remove an alternative of type `{T}` from this sum",
    label = "no alternative matches the requested type and position"
)]
pub trait Uninject<T, I>: Sum {
    /// The canonical sum of the remaining alternatives.
    type Rest: Sum;

    /// Returns the selected value, or the active value in the remainder.
    fn uninject(self) -> Result<T, Self::Rest>;
}

/// Returns the selected value, or the active value in the remainder.
pub fn uninject<T, I, S: Uninject<T, I>>(sum: S) -> Result<T, S::Rest> {
    sum.uninject()
}

impl<T> Sum1<T> {
    /// Extracts the only alternative of a one-alternative sum.
    pub fn extract(self) -> T {
        match self {
            Self::V0(value) => value,
            Self::Next(empty) => match empty {},
        }
    }
}

/// Dispatches the active alternative by reference.
#[cfg(test)]
pub(crate) trait Dispatch<'a, V, O = ()>: Sum {
    /// Calls the handler for the active alternative.
    fn dispatch(&'a self, visitor: &mut V) -> O;
}

/// Handles a borrowed alternative during [`Dispatch`].
#[cfg(test)]
pub(crate) trait Handle<'a, T: 'a, O = ()> {
    /// Processes the active alternative.
    fn handle(&mut self, value: &'a T) -> O;
}

#[cfg(test)]
impl<'a, V, O> Dispatch<'a, V, O> for Sum0 {
    fn dispatch(&'a self, _: &mut V) -> O {
        match *self {}
    }
}

#[cfg(test)]
mod tests;
