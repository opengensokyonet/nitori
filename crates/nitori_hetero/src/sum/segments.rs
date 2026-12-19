use super::{Alternative, FullSum, Sum, Sum0, Uninject, same_type, sealed};
#[cfg(test)]
use super::{Dispatch, Handle};
use crate::position::{In, Next};

macro_rules! shortened_type {
    (Sum0, $tail:ty;) => { $tail };
    ($sum:ident, $tail:ty; $($ty:ident,)+) => { $sum<$($ty,)+ $tail> };
}

macro_rules! shortened_tail {
    (Sum0, $tail:expr) => {
        $tail
    };
    ($sum:ident, $tail:expr) => {
        $sum::Next($tail)
    };
}

macro_rules! local_alternatives {
    ($sum:ident [$($all:ident),+], $shorter:ident; [$($prefix:tt)*]; []) => {};
    (
        $sum:ident [$($all:ident),+], $shorter:ident;
        [$(($before_type:ident, $before:ident))*];
        [($ty:ident, $variant:ident, $shifted:ident, $pos:literal)
            $(($after_type:ident, $after:ident, $after_shifted:ident, $after_pos:literal))*]
    ) => {
        impl<$($all,)+ R: FullSum> Alternative<$ty, In<$pos>> for $sum<$($all,)+ R> {
            fn inject(value: $ty) -> Self {
                Self::$variant(value)
            }

            fn get(&self) -> Option<&$ty> {
                match self {
                    Self::$variant(value) => Some(value),
                    _ => None,
                }
            }

            fn take(self) -> Option<$ty> {
                match self {
                    Self::$variant(value) => Some(value),
                    _ => None,
                }
            }
        }

        impl<$($all,)+ R: FullSum> Uninject<$ty, In<$pos>> for $sum<$($all,)+ R> {
            type Rest = shortened_type!(
                $shorter, R; $($before_type,)* $($after_type,)*
            );

            fn uninject(self) -> Result<$ty, Self::Rest> {
                match self {
                    $(Self::$before(value) => Err($shorter::$before(value)),)*
                    Self::$variant(value) => Ok(value),
                    $(Self::$after(value) => Err($shorter::$after_shifted(value)),)*
                    Self::Next(tail) => Err(shortened_tail!($shorter, tail)),
                }
            }
        }

        local_alternatives!(
            $sum [$($all),+], $shorter;
            [$(($before_type, $before))* ($ty, $variant)];
            [$(($after_type, $after, $after_shifted, $after_pos))*]
        );
    }
}

// Removing from a full tail makes its first segment one slot shorter. A
// segment above it will transfer its last slot to the front of that tail.
#[doc(hidden)]
pub trait FillSum<T>: Sum {
    type Output: FullSum;
    fn fill_first(value: T) -> Self::Output;
    fn fill_rest(self) -> Self::Output;
}

macro_rules! segment {
    (
        $doc:literal, $sum:ident => $shorter:ident;
        $(($ty:ident, $variant:ident, $left:ident, $pos:literal))*
        [($last_type:ident, $last:ident, $last_left:ident, $last_pos:literal)]
    ) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $sum<$($ty,)* $last_type, R: FullSum = Sum0> {
            $(
                #[doc = concat!("Alternative at slot ", stringify!($pos), " of the first segment.")]
                $variant($ty),
            )*
            #[doc = concat!("Alternative at slot ", stringify!($last_pos), " of the first segment.")]
            $last($last_type),
            /// An active alternative in a following segment.
            Next(R),
        }

        impl<$($ty,)* $last_type, R: FullSum> sealed::Sum for $sum<$($ty,)* $last_type, R> {}

        local_alternatives!(
            $sum [$($ty,)* $last_type], $shorter; [];
            [$(($ty, $variant, $left, $pos))* ($last_type, $last, $last_left, $last_pos)]
        );

        impl<$($ty,)* $last_type, R: FullSum + Alternative<T, I>, T, I>
            Alternative<T, Next<I>> for $sum<$($ty,)* $last_type, R>
        {
            fn inject(value: T) -> Self {
                Self::Next(R::inject(value))
            }

            fn get(&self) -> Option<&T> {
                match self {
                    Self::Next(tail) => tail.get(),
                    _ => None,
                }
            }

            fn take(self) -> Option<T> {
                match self {
                    Self::Next(tail) => tail.take(),
                    _ => None,
                }
            }
        }

        impl<$($ty,)* $last_type, R: FullSum + Uninject<T, I>, T, I>
            Uninject<T, Next<I>> for $sum<$($ty,)* $last_type, R>
        where
            R::Rest: FillSum<$last_type>,
        {
            type Rest = shortened_type!(
                $shorter, <R::Rest as FillSum<$last_type>>::Output; $($ty,)*
            );

            fn uninject(self) -> Result<T, Self::Rest> {
                match self {
                    $(Self::$variant(value) => Err($shorter::$variant(value)),)*
                    Self::$last(value) => Err(shortened_tail!(
                        $shorter,
                        <R::Rest as FillSum<$last_type>>::fill_first(value)
                    )),
                    Self::Next(tail) => tail.uninject().map_err(|rest| {
                        shortened_tail!($shorter, rest.fill_rest())
                    }),
                }
            }
        }

        #[cfg(test)]
        impl<'a, $($ty: 'a,)* $last_type: 'a, R: FullSum + Dispatch<'a, V, O>, V, O>
            Dispatch<'a, V, O> for $sum<$($ty,)* $last_type, R>
        where
            V: $(Handle<'a, $ty, O> +)* Handle<'a, $last_type, O>,
        {
            fn dispatch(&'a self, visitor: &mut V) -> O {
                match self {
                    $(Self::$variant(value) => visitor.handle(value),)*
                    Self::$last(value) => visitor.handle(value),
                    Self::Next(tail) => tail.dispatch(visitor),
                }
            }
        }
    };
}

segment!("A sum with one alternative in the first segment.", Sum1 => Sum0;
    [(T0, V0, V0, 0)]
);
segment!("A sum with two alternatives in the first segment.", Sum2 => Sum1;
    (T0, V0, V0, 0) [(T1, V1, V0, 1)]
);
segment!("A sum with three alternatives in the first segment.", Sum3 => Sum2;
    (T0, V0, V0, 0) (T1, V1, V0, 1) [(T2, V2, V1, 2)]
);
segment!("A sum with four alternatives in the first segment.", Sum4 => Sum3;
    (T0, V0, V0, 0) (T1, V1, V0, 1) (T2, V2, V1, 2) [(T3, V3, V2, 3)]
);
segment!("A sum with five alternatives in the first segment.", Sum5 => Sum4;
    (T0, V0, V0, 0) (T1, V1, V0, 1) (T2, V2, V1, 2) (T3, V3, V2, 3) [(T4, V4, V3, 4)]
);
segment!("A sum with six alternatives in the first segment.", Sum6 => Sum5;
    (T0, V0, V0, 0) (T1, V1, V0, 1) (T2, V2, V1, 2) (T3, V3, V2, 3) (T4, V4, V3, 4)
    [(T5, V5, V4, 5)]
);
segment!("A sum with seven alternatives in the first segment.", Sum7 => Sum6;
    (T0, V0, V0, 0) (T1, V1, V0, 1) (T2, V2, V1, 2) (T3, V3, V2, 3) (T4, V4, V3, 4) (T5, V5, V4, 5)
    [(T6, V6, V5, 6)]
);

// The two run-time injections of `Sum` for a segment whose tail is `R`.
macro_rules! try_inject_methods {
    ($(($ty:ident, $variant:ident))+) => {
        fn try_inject<T: 'static>(value: T) -> Result<Self, T>
        where
            Self: 'static,
        {
            $(
                let value = match same_type::<T, $ty>(value) {
                    Ok(value) => return Ok(Self::$variant(value)),
                    Err(value) => value,
                };
            )+
            R::try_inject(value).map(Self::Next)
        }

        fn try_inject_same_alternative<T: 'static>(&self, value: T) -> Result<Self, T>
        where
            Self: 'static,
        {
            match self {
                $(Self::$variant(_) => same_type::<T, $ty>(value).map(Self::$variant),)+
                Self::Next(tail) => tail.try_inject_same_alternative(value).map(Self::Next),
            }
        }
    };
}

macro_rules! prepend_short {
    ($sum:ident => $larger:ident; $(($ty:ident, $variant:ident, $shifted:ident))+) => {
        impl<$($ty,)+ R: FullSum> Sum for $sum<$($ty,)+ R> {
            type Prepended<T> = $larger<T, $($ty,)+ R>;

            fn inject_head<T>(value: T) -> Self::Prepended<T> {
                $larger::V0(value)
            }

            fn inject_tail<T>(self) -> Self::Prepended<T> {
                match self {
                    $(Self::$variant(value) => $larger::$shifted(value),)+
                    Self::Next(tail) => $larger::Next(tail),
                }
            }

            fn split_head<T>(sum: Self::Prepended<T>) -> Result<T, Self> {
                match sum {
                    $larger::V0(value) => Ok(value),
                    $($larger::$shifted(value) => Err(Self::$variant(value)),)+
                    $larger::Next(tail) => Err(Self::Next(tail)),
                }
            }

            try_inject_methods!($(($ty, $variant))+);
        }
    };
}

prepend_short!(Sum1 => Sum2; (T0, V0, V1));
prepend_short!(Sum2 => Sum3; (T0, V0, V1) (T1, V1, V2));
prepend_short!(Sum3 => Sum4; (T0, V0, V1) (T1, V1, V2) (T2, V2, V3));
prepend_short!(Sum4 => Sum5; (T0, V0, V1) (T1, V1, V2) (T2, V2, V3) (T3, V3, V4));
prepend_short!(Sum5 => Sum6; (T0, V0, V1) (T1, V1, V2) (T2, V2, V3) (T3, V3, V4) (T4, V4, V5));
prepend_short!(Sum6 => Sum7;
    (T0, V0, V1) (T1, V1, V2) (T2, V2, V3) (T3, V3, V4) (T4, V4, V5) (T5, V5, V6)
);

impl<T0, T1, T2, T3, T4, T5, T6, R: FullSum> sealed::FullSum
    for Sum7<T0, T1, T2, T3, T4, T5, T6, R>
{
}
impl<T0, T1, T2, T3, T4, T5, T6, R: FullSum> FullSum for Sum7<T0, T1, T2, T3, T4, T5, T6, R> {}

impl<T0, T1, T2, T3, T4, T5, T6, R: FullSum> Sum for Sum7<T0, T1, T2, T3, T4, T5, T6, R> {
    type Prepended<T> = Sum1<T, Self>;

    fn inject_head<T>(value: T) -> Self::Prepended<T> {
        Sum1::V0(value)
    }

    fn inject_tail<T>(self) -> Self::Prepended<T> {
        Sum1::Next(self)
    }

    fn split_head<T>(sum: Self::Prepended<T>) -> Result<T, Self> {
        match sum {
            Sum1::V0(value) => Ok(value),
            Sum1::Next(tail) => Err(tail),
        }
    }

    try_inject_methods!((T0, V0)(T1, V1)(T2, V2)(T3, V3)(T4, V4)(T5, V5)(T6, V6));
}

impl<T, T0, T1, T2, T3, T4, T5, R: FullSum> FillSum<T> for Sum6<T0, T1, T2, T3, T4, T5, R> {
    type Output = Sum7<T, T0, T1, T2, T3, T4, T5, R>;

    fn fill_first(value: T) -> Self::Output {
        Sum7::V0(value)
    }

    fn fill_rest(self) -> Self::Output {
        self.inject_tail()
    }
}
