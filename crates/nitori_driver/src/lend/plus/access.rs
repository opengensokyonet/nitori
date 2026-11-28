//! Shortcuts through the flat union's right-nested handle pairs.

macro_rules! prefixed_list {
    ($tail:ty;) => { $tail };
    ($tail:ty; $head:ident $($rest:ident)*) => {
        ($head, prefixed_list!($tail; $($rest)*))
    };
}

macro_rules! prefixed_index {
    ($index:ty;) => { $index };
    ($index:ty; $head:ident $($rest:ident)*) => {
        $crate::ix::T<prefixed_index!($index; $($rest)*)>
    };
}

/// Access the first seven successors directly and recurse in steps of eight.
/// Each impl has a distinct index: a fixed short index, or eight `T`s
/// followed by any index. The handle list and positions themselves stay flat.
macro_rules! access_skips {
    (
        $at:ident [ $($extra:ident),* ], $tail:ident;
        $(type $assoc:ident;)?
        fn $method:ident<$b:lifetime, $c:lifetime>($input:ident: $argument:ty) -> $result:ty;
        $($borrow:tt)*
    ) => {
        access_skips! {
            @steps
            [$at [$($extra),*], $tail; $(type $assoc;)?
             fn $method<$b, $c>($input: $argument) -> $result; $($borrow)*]
            [] [(A0 1) (A1 1) (A2 1) (A3 1)
                (A4 1) (A5 1) (A6 1) (A7 1)]
        }
    };
    (@steps [$($method:tt)*] [$($prefix:tt)*] [$last:tt]) => {
        access_skips!(@impl [Next] Next [$($method)*] [$($prefix)* $last]);
    };
    (@steps [$($method:tt)*] [$($prefix:tt)*] [$step:tt $($rest:tt)+]) => {
        access_skips!(@impl [] $crate::ix::H [$($method)*] [$($prefix)* $step]);
        access_skips!(@steps [$($method)*] [$($prefix)* $step] [$($rest)+]);
    };
    (
        @impl [$($generic:ident)?] $index:ty
        [$at:ident [$($extra:ident),*], $tail:ident; $(type $assoc:ident;)?
         fn $method:ident<$b:lifetime, $c:lifetime>($input:ident: $argument:ty) -> $result:ty;
         $($borrow:tt)*]
        [$(($head:ident $step:tt))+]
    ) => {
        impl<$($generic,)? $($head: Item,)+ $tail: $at<$index $(, $extra)*> $(, $extra)*>
            $at<prefixed_index!($index; $($head)+) $(, $extra)*>
            for prefixed_list!($tail; $($head)+)
        {
            $(type $assoc = $tail::$assoc;)?

            fn $method<$b, $c: $b>($input: $argument) -> $result {
                $tail::$method($($borrow)* $input$(.$step)+)
            }
        }
    };
}
pub(in crate::lend) use access_skips;
pub(in crate::lend) use {prefixed_index, prefixed_list};
