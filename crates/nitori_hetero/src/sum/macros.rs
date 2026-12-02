/// Forms the canonical sum type for an ordered sequence of alternative types.
///
/// An empty sequence denotes the uninhabited [`Sum0`](crate::sum::Sum0).
///
/// ```
/// use nitori_hetero::{Sum, sum::{Sum0, Sum1, Sum7}};
///
/// type Empty = Sum![];
/// fn same_empty(empty: Empty) -> Sum0 { empty }
///
/// type Eight = Sum![bool, u8, u16, u32, u64, i8, i16, i32];
/// let value: Eight = Sum1::Next(Sum7::V6(-42_i32));
/// assert_eq!(nitori_hetero::sum::take::<i32, _, _>(value), Some(-42));
/// ```
#[macro_export]
macro_rules! Sum {
    // Count modulo the segment width to select the width of the first
    // segment, then construct the type from the original sequence.
    (@count $all:tt; $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty $(, $rest:ty)*) => {
        $crate::Sum!(@count $all; $($rest),*)
    };
    (@count ($($all:ty),*);) => { $crate::Sum!(@full $($all),*) };
    (@count ($($all:ty),*); $a:ty) => { $crate::Sum!(@head Sum1 [A] [] $($all),*) };
    (@count ($($all:ty),*); $a:ty, $b:ty) => { $crate::Sum!(@head Sum2 [A B] [] $($all),*) };
    (@count ($($all:ty),*); $a:ty, $b:ty, $c:ty) => {
        $crate::Sum!(@head Sum3 [A B C] [] $($all),*)
    };
    (@count ($($all:ty),*); $a:ty, $b:ty, $c:ty, $d:ty) => {
        $crate::Sum!(@head Sum4 [A B C D] [] $($all),*)
    };
    (@count ($($all:ty),*); $a:ty, $b:ty, $c:ty, $d:ty, $e:ty) => {
        $crate::Sum!(@head Sum5 [A B C D E] [] $($all),*)
    };
    (@count ($($all:ty),*); $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty) => {
        $crate::Sum!(@head Sum6 [A B C D E F] [] $($all),*)
    };

    (@head $sum:ident [$next:ident $($slots:ident)*] [$($head:ty),*] $first:ty $(, $rest:ty)*) => {
        $crate::Sum!(@head $sum [$($slots)*] [$($head,)* $first] $($rest),*)
    };
    (@head $sum:ident [] [$($head:ty),+] $($rest:ty),*) => {
        $crate::sum::$sum<$($head,)+ $crate::Sum!(@full $($rest),*)>
    };

    (@full) => { $crate::sum::Sum0 };
    (@full $a:ty, $b:ty, $c:ty, $d:ty, $e:ty, $f:ty, $g:ty $(, $rest:ty)*) => {
        $crate::sum::Sum7<$a, $b, $c, $d, $e, $f, $g, $crate::Sum!(@full $($rest),*)>
    };

    ($($ty:ty),* $(,)?) => {
        $crate::Sum!(@count ($($ty),*); $($ty),*)
    };
}

/// Invokes a macro for the empty sum and each segmented sum shape.
///
/// The segment callback receives the sum path, its tail type and variant,
/// and the type, binding and variant of each local alternative in order.
/// This lets a caller implement a local trait for sums of any length.
///
/// ```
/// use nitori_hetero::sum::{FullSum, Sum, for_sum_shapes, inject};
///
/// trait TextLength {
///     fn text_length(&self) -> usize;
/// }
///
/// impl TextLength for &str {
///     fn text_length(&self) -> usize { self.len() }
/// }
///
/// impl TextLength for usize {
///     fn text_length(&self) -> usize { *self }
/// }
///
/// macro_rules! dispatch_length {
///     (empty $empty:path) => {
///         impl TextLength for $empty {
///             fn text_length(&self) -> usize { match *self {} }
///         }
///     };
///     (segment $krate:ident::sum::$shape:ident; $r:ident $next:ident;
///         $(($ty:ident $value:ident $variant:ident))+) => {
///         impl<$($ty: TextLength,)+ $r: FullSum + TextLength>
///             TextLength for $krate::sum::$shape<$($ty,)+ $r>
///         {
///             fn text_length(&self) -> usize {
///                 match self {
///                     $(Self::$variant($value) => $value.text_length(),)+
///                     Self::$next(rest) => rest.text_length(),
///                 }
///             }
///         }
///     };
/// }
///
/// for_sum_shapes!(dispatch_length);
/// let choice: Sum![&str, usize] = inject("text");
/// assert_eq!(choice.text_length(), 4);
/// ```
#[macro_export]
macro_rules! for_sum_shapes {
    ($callback:ident $(,)?) => {
        $callback!(empty $crate::sum::Sum0);
        $callback!(segment $crate::sum::Sum1; R Next; (A a V0));
        $callback!(segment $crate::sum::Sum2; R Next; (A a V0) (B b V1));
        $callback!(segment $crate::sum::Sum3; R Next; (A a V0) (B b V1) (C c V2));
        $callback!(segment $crate::sum::Sum4; R Next; (A a V0) (B b V1) (C c V2) (D d V3));
        $callback!(segment $crate::sum::Sum5; R Next; (A a V0) (B b V1) (C c V2) (D d V3) (E e V4));
        $callback!(segment $crate::sum::Sum6; R Next; (A a V0) (B b V1) (C c V2) (D d V3) (E e V4) (F f V5));
        $callback!(segment $crate::sum::Sum7; R Next; (A a V0) (B b V1) (C c V2) (D d V3) (E e V4) (F f V5) (G g V6));
    };
}
