//! Transparent errors for compositions of fallible parts.
use crate::sum::{FullSum, for_sum_shapes};
use core::{
    error::Error,
    fmt::{self, Debug, Display},
};

/// A transparent wrapper around a sum of part errors.
///
/// Display delegates to the active error. [`Error::source`] returns that
/// error's own source, so a leaf error still has no source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PartsError<C>(pub C);

/// A sum of errors.
///
/// It lets [`PartsError`] reach the error the sum holds.
pub trait ErrorSum {
    /// The error this sum holds.
    fn as_error(&self) -> &(dyn Error + 'static);
}

macro_rules! impl_error_sum {
    (empty $sum:path) => {
        impl ErrorSum for $sum {
            fn as_error(&self) -> &(dyn Error + 'static) {
                match *self {}
            }
        }
    };
    (segment $root:tt::sum::$segment:ident; $rest:ident $tail:ident; $(($item:ident $value:ident $variant:ident))+) => {
        impl<$($item: Error + 'static,)+ $rest: FullSum + ErrorSum>
            ErrorSum for $root::sum::$segment<$($item,)+ $rest>
        {
            fn as_error(&self) -> &(dyn Error + 'static) {
                match self {
                    $(Self::$variant($value) => $value,)+
                    Self::$tail(rest) => rest.as_error(),
                }
            }
        }
    };
}

for_sum_shapes!(impl_error_sum);

impl<C: ErrorSum> Display for PartsError<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(self.0.as_error(), f)
    }
}

impl<C: ErrorSum + Debug> Error for PartsError<C> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.0.as_error().source()
    }
}

impl<C> PartsError<C> {
    /// Wrap the active part's error.
    pub const fn new(part: C) -> Self {
        Self(part)
    }
    /// Borrow the typed sum.
    pub const fn get(&self) -> &C {
        &self.0
    }
    /// Recover the typed sum.
    pub fn into_inner(self) -> C {
        self.0
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{Sum, sum::inject};
    use std::string::ToString;

    #[derive(Debug)]
    struct Nested(core::num::ParseIntError);
    impl Display for Nested {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("invalid number")
        }
    }
    impl Error for Nested {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn transparent_leaf_and_nested_tail() {
        type Errors = Sum![fmt::Error, !, !, !, !, !, !, Nested];
        let leaf = PartsError::<Errors>::new(inject(fmt::Error));
        assert_eq!(leaf.to_string(), fmt::Error.to_string());
        assert!(leaf.source().is_none());
        let nested = PartsError::<Errors>::new(inject(Nested("x".parse::<u8>().unwrap_err())));
        assert_eq!(nested.to_string(), "invalid number");
        assert!(nested.get().as_error().is::<Nested>());
        assert!(nested.source().unwrap().is::<core::num::ParseIntError>());
        assert!(nested.into_inner().as_error().is::<Nested>());
    }
}
