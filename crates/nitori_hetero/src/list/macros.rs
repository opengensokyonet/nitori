/// The canonical list type for the specified sequence of element types.
#[macro_export]
macro_rules! List {
    () => { $crate::list::List0 };
    ($($item:ty),+ $(,)?) => {
        $crate::__list_layout!(@count type [$(($item))+] $(($item))+)
    };
}

/// Constructs a list from its elements.
///
/// ```
/// use nitori_hetero::list::{List, list, list_pat};
///
/// let values: List![u8, bool, u8, u8, u8, u8, u8, u8] =
///     list![1, true, 3, 4, 5, 6, 7, 8];
/// let list_pat![a, b, _, _, _, _, _, last] = values;
/// assert_eq!((a, b, last), (1, true, 8));
/// ```
#[macro_export]
macro_rules! list {
    () => { $crate::list::List0 };
    ($($item:expr),+ $(,)?) => {
        $crate::__list_layout!(@count value [$(($item))+] $(($item))+)
    };
}

/// Matches a list with a known number of elements.
///
/// Each input pattern matches the element at the corresponding position.
#[macro_export]
macro_rules! list_pat {
    () => { $crate::list::List0 };
    ($($item:pat),+ $(,)?) => {
        $crate::__list_layout!(@count pattern [$(($item))+] $(($item))+)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __list_layout {
    // First find the width of the leading segment by counting modulo seven.
    (@count $kind:ident $all:tt $a:tt $b:tt $c:tt $d:tt $e:tt $f:tt $g:tt $($tail:tt)*) => {
        $crate::__list_layout!(@count $kind $all $($tail)*)
    };
    (@count $kind:ident [$($all:tt)*]) => {
        $crate::__list_layout!(@full $kind $($all)*)
    };
    (@count $kind:ident [$a:tt $($tail:tt)*] $_a:tt) => {
        $crate::__list_layout!(@segment $kind List1 [$a] [$($tail)*])
    };
    (@count $kind:ident [$a:tt $b:tt $($tail:tt)*] $_a:tt $_b:tt) => {
        $crate::__list_layout!(@segment $kind List2 [$a $b] [$($tail)*])
    };
    (@count $kind:ident [$a:tt $b:tt $c:tt $($tail:tt)*] $_a:tt $_b:tt $_c:tt) => {
        $crate::__list_layout!(@segment $kind List3 [$a $b $c] [$($tail)*])
    };
    (@count $kind:ident [$a:tt $b:tt $c:tt $d:tt $($tail:tt)*] $_a:tt $_b:tt $_c:tt $_d:tt) => {
        $crate::__list_layout!(@segment $kind List4 [$a $b $c $d] [$($tail)*])
    };
    (@count $kind:ident [$a:tt $b:tt $c:tt $d:tt $e:tt $($tail:tt)*] $_a:tt $_b:tt $_c:tt $_d:tt $_e:tt) => {
        $crate::__list_layout!(@segment $kind List5 [$a $b $c $d $e] [$($tail)*])
    };
    (@count $kind:ident [$a:tt $b:tt $c:tt $d:tt $e:tt $f:tt $($tail:tt)*] $_a:tt $_b:tt $_c:tt $_d:tt $_e:tt $_f:tt) => {
        $crate::__list_layout!(@segment $kind List6 [$a $b $c $d $e $f] [$($tail)*])
    };

    (@full $kind:ident) => { $crate::list::List0 };
    (@full $kind:ident $a:tt $b:tt $c:tt $d:tt $e:tt $f:tt $g:tt $($tail:tt)*) => {
        $crate::__list_layout!(@segment $kind List7 [$a $b $c $d $e $f $g] [$($tail)*])
    };

    (@segment type $shape:ident [$(($item:ty))+] [$($tail:tt)*]) => {
        $crate::list::$shape<$($item,)+ $crate::__list_layout!(@full type $($tail)*)>
    };
    (@segment value $shape:ident [$(($item:expr))+] [$($tail:tt)*]) => {
        $crate::list::$shape($($item,)+ $crate::__list_layout!(@full value $($tail)*))
    };
    (@segment pattern $shape:ident [$(($item:pat))+] [$($tail:tt)*]) => {
        $crate::list::$shape($($item,)+ $crate::__list_layout!(@full pattern $($tail)*))
    };
}

/// Invokes a local macro once for each list segment shape.
///
/// The callback receives the empty constructor as `(empty PATH)`, or a
/// constructor, a tail type parameter and binder, and one type parameter and
/// binder per element as `(segment PATH; R tail; (A a) ...)`. Use this to
/// implement a local trait that processes an entire segment before recursing.
///
/// ```
/// use nitori_hetero::list::{FullList, for_list_shapes, list};
///
/// trait Count {
///     fn count(&self) -> usize;
/// }
///
/// macro_rules! count {
///     (empty $empty:path) => {
///         impl Count for $empty {
///             fn count(&self) -> usize { 0 }
///         }
///     };
///     (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident; $(($ty:ident $value:ident))+) => {
///         impl<$($ty,)+ $r: FullList + Count> Count for $krate::list::$shape<$($ty,)+ $r> {
///             fn count(&self) -> usize {
///                 let $krate::list::$shape($($value,)+ $tail) = self;
///                 $tail.count() $(+ { let _ = $value; 1 })+
///             }
///         }
///     };
/// }
///
/// for_list_shapes!(count);
/// assert_eq!(list![0u8, false, 2u32, 'x', "five", (), 7u8, 8i16].count(), 8);
/// ```
#[macro_export]
macro_rules! for_list_shapes {
    ($callback:ident $(,)?) => {
        $callback!(empty $crate::list::List0);
        $callback!(segment $crate::list::List1; R tail; (A a));
        $callback!(segment $crate::list::List2; R tail; (A a) (B b));
        $callback!(segment $crate::list::List3; R tail; (A a) (B b) (C c));
        $callback!(segment $crate::list::List4; R tail; (A a) (B b) (C c) (D d));
        $callback!(segment $crate::list::List5; R tail; (A a) (B b) (C c) (D d) (E e));
        $callback!(segment $crate::list::List6; R tail; (A a) (B b) (C c) (D d) (E e) (F f));
        $callback!(segment $crate::list::List7; R tail; (A a) (B b) (C c) (D d) (E e) (F f) (G g));
    };
}
