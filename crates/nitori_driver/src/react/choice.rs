//! Static selection of individual reaction registrations.

use core::marker::PhantomData;

use nitori_hetero::list::List;

use crate::id::{False, True};

/// Whether a part registers a reaction, selected by the composition's choices.
///
/// Use [`True`] to register a reaction guarded by `if C::Watch` in
/// [`part!`](crate::part), or [`False`] to omit it. The guard
/// `if !C::Watch` makes the opposite selection. Only these two types
/// implement this trait.
///
/// A disabled reaction receives no loan and cannot trigger another point.
/// The generic composition still checks the loans of every alternative.
pub trait ReactionChoice: sealed::Sealed + 'static {
    #[doc(hidden)]
    const ENABLED: bool;
    #[doc(hidden)]
    type Inverse: ReactionChoice;
    #[doc(hidden)]
    type Select<Yes, No>;
    #[doc(hidden)]
    type Prepend<R, Rest: List>: List;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::True {}
    impl Sealed for super::False {}
}

impl ReactionChoice for True {
    const ENABLED: bool = true;
    type Inverse = False;
    type Select<Yes, No> = Yes;
    type Prepend<R, Rest: List> = Rest::Prepended<R>;
}

impl ReactionChoice for False {
    const ENABLED: bool = false;
    type Inverse = True;
    type Select<Yes, No> = No;
    type Prepend<R, Rest: List> = Rest;
}

/// A declaration, before filtering by point and selection.
pub struct Conditional<P, R, C>(PhantomData<fn(P, R) -> C>);

/// Resolve a guard in the declaring part's namespace.
pub trait ChoiceAt<L, const I: usize> {
    /// The choice before applying negation.
    type Choice: ReactionChoice;
}
