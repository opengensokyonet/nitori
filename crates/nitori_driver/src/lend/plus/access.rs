//! Shortcuts through the flat union's existing handle list.

macro_rules! prefixed_list {
    ($tail:ty;) => { $tail };
    ($tail:ty; $head:ident $($rest:ident)*) => {
        HCons<$head, prefixed_list!($tail; $($rest)*)>
    };
}

macro_rules! prefixed_index {
    ($index:ty;) => { $index };
    ($index:ty; $head:ident $($rest:ident)*) => {
        There<prefixed_index!($index; $($rest)*)>
    };
}

/// Access the first seven successors directly and recurse in steps of eight.
/// Each impl has a distinct index: a fixed short index, or eight `There`s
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
            [] [(A0 tail) (A1 tail) (A2 tail) (A3 tail)
                (A4 tail) (A5 tail) (A6 tail) (A7 tail)]
        }
    };
    (@steps [$($method:tt)*] [$($prefix:tt)*] [$last:tt]) => {
        access_skips!(@impl [Next] Next [$($method)*] [$($prefix)* $last]);
    };
    (@steps [$($method:tt)*] [$($prefix:tt)*] [$step:tt $($rest:tt)+]) => {
        access_skips!(@impl [] Here [$($method)*] [$($prefix)* $step]);
        access_skips!(@steps [$($method)*] [$($prefix)* $step] [$($rest)+]);
    };
    (
        @impl [$($generic:ident)?] $index:ident
        [$at:ident [$($extra:ident),*], $tail:ident; $(type $assoc:ident;)?
         fn $method:ident<$b:lifetime, $c:lifetime>($input:ident: $argument:ty) -> $result:ty;
         $($borrow:tt)*]
        [$(($head:ident $step:ident))+]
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
