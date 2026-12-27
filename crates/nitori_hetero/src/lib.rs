//! Heterogeneous lists and sums with seven elements per full segment.
//!
//! A sequence has one shape. The first segment may be short, and all
//! subsequent segments are full. This keeps prepend local to the front
//! and limits traversal to one trait step per segment for indexed access.

#![no_std]
#![forbid(unsafe_code)]

mod error;
pub use error::{ErrorSum, PartsError};
pub mod list;
pub mod position;
pub mod sum;

/// Invokes a local macro once for the empty pair `(List0, Sum0)` and each
/// paired segment shape `(ListN, SumN)`.
///
/// The callback receives `(empty LIST_PATH, SUM_PATH)` for the empty shape, or
/// `(segment LIST_PATH, SUM_PATH; R tail, S Next; (A X a V0 0) ...)` for each
/// non-empty segment, where each slot tuple gives the list type parameter,
/// sum type parameter, element binder, sum variant, and slot index.
///
/// ```
/// use nitori_hetero::{
///     List, Sum, for_list_sum_shapes,
///     list::FullList,
///     sum::{FullSum, Sum as SumTrait, inject},
/// };
///
/// trait SelectFromList<S: SumTrait> {
///     fn select(&self, choice: &S) -> usize;
/// }
///
/// macro_rules! select_pair {
///     (empty $empty_list:path, $empty_sum:path) => {
///         impl SelectFromList<$empty_sum> for $empty_list {
///             fn select(&self, choice: &$empty_sum) -> usize {
///                 match *choice {}
///             }
///         }
///     };
///     (segment $klist:ident::list::$list:ident, $ksum:ident::sum::$sum:ident;
///         $r:ident $tail:ident, $s:ident $next:ident;
///         $(($lt:ident $st:ident $val:ident $variant:ident $idx:literal))+
///     ) => {
///         impl<$($lt, $st,)+ $r: FullList + SelectFromList<$s>, $s: FullSum>
///             SelectFromList<$ksum::sum::$sum<$($st,)+ $s>>
///             for $klist::list::$list<$($lt,)+ $r>
///         {
///             fn select(&self, choice: &$ksum::sum::$sum<$($st,)+ $s>) -> usize {
///                 let $klist::list::$list($($val,)+ $tail) = self;
///                 match choice {
///                     $($ksum::sum::$sum::$variant(_) => {
///                         let _ = $val;
///                         $idx
///                     })+
///                     $ksum::sum::$sum::$next(rest) => {
///                         let offset = 0usize $(+ { let _ = $idx; 1 })+;
///                         $tail.select(rest) + offset
///                     }
///                 }
///             }
///         }
///     };
/// }
///
/// for_list_sum_shapes!(select_pair);
/// let labels: List![&str, &str] = nitori_hetero::list!["first", "second"];
/// let picked: Sum![u8, bool] = inject(true);
/// assert_eq!(labels.select(&picked), 1);
/// ```
#[macro_export]
macro_rules! for_list_sum_shapes {
    ($callback:ident $(,)?) => {
        $callback!(empty $crate::list::List0, $crate::sum::Sum0);
        $callback!(segment $crate::list::List1, $crate::sum::Sum1; R tail, S Next; (A X a V0 0));
        $callback!(segment $crate::list::List2, $crate::sum::Sum2; R tail, S Next; (A X a V0 0) (B Y b V1 1));
        $callback!(segment $crate::list::List3, $crate::sum::Sum3; R tail, S Next; (A X a V0 0) (B Y b V1 1) (C Z c V2 2));
        $callback!(segment $crate::list::List4, $crate::sum::Sum4; R tail, S Next; (A X a V0 0) (B Y b V1 1) (C Z c V2 2) (D U d V3 3));
        $callback!(segment $crate::list::List5, $crate::sum::Sum5; R tail, S Next; (A X a V0 0) (B Y b V1 1) (C Z c V2 2) (D U d V3 3) (E V e V4 4));
        $callback!(segment $crate::list::List6, $crate::sum::Sum6; R tail, S Next; (A X a V0 0) (B Y b V1 1) (C Z c V2 2) (D U d V3 3) (E V e V4 4) (F W f V5 5));
        $callback!(segment $crate::list::List7, $crate::sum::Sum7; R tail, S Next; (A X a V0 0) (B Y b V1 1) (C Z c V2 2) (D U d V3 3) (E V e V4 4) (F W f V5 5) (G T g V6 6));
    };
}
