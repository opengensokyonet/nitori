use core::ops::Add;

use super::select::{Pluck, Removed};
use super::{Append, At, Concat, FullList, HeadTail, List, Lookup, NonEmpty, ToMut, ToRef, sealed};
#[cfg(test)]
use super::{Handle, Visit, select::Retype};
use crate::position::{In, Next};

/// The empty list.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct List0;

impl sealed::List for List0 {}
impl sealed::FullList for List0 {}

impl List for List0 {
    const LEN: usize = 0;
    type Prepended<T> = List1<T>;

    fn prepend<T>(self, value: T) -> List1<T> {
        List1(value, self)
    }
}

impl FullList for List0 {
    type FirstOr<T> = T;
    type Shifted<T> = Self;

    fn shift_append<T>(self, value: T) -> HeadTail<T, Self> {
        HeadTail {
            head: value,
            tail: self,
        }
    }
}

impl<T> Append<T> for List0 {
    type Output = List1<T>;

    fn append(self, value: T) -> List1<T> {
        self.prepend(value)
    }
}

impl<Rhs: List> Add<Rhs> for List0 {
    type Output = Rhs;

    fn add(self, rhs: Rhs) -> Rhs {
        rhs
    }
}

impl<'a> ToRef<'a> for List0 {
    type Output = Self;

    fn to_ref(&'a self) -> Self {
        *self
    }
}

impl<'a> ToMut<'a> for List0 {
    type Output = Self;

    fn to_mut(&'a mut self) -> Self {
        *self
    }
}

#[cfg(test)]
impl<V> Visit<V> for List0 {
    fn visit(&self, _: &mut V) {}
}

// Removing a tail element leaves a six-element first segment. Moving the
// parent's last element into its first slot restores a full tail.
#[doc(hidden)]
pub trait Fill<T>: List {
    type Full: FullList;

    fn fill(self, value: T) -> Self::Full;
}

impl<T, A, B, C, D, E, F, R: FullList> Fill<T> for List6<A, B, C, D, E, F, R> {
    type Full = List7<T, A, B, C, D, E, F, R>;

    fn fill(self, value: T) -> Self::Full {
        self.prepend(value)
    }
}

macro_rules! segment_access {
    ($shape:ident $shorter:ident [$(($before:ident $left:ident $prev:tt))*] []) => {};

    (
        $shape:ident $shorter:ident [$(($before:ident $left:ident $prev:tt))*]
        [($item:ident $at:ident $position:tt) $(($after:ident $right:ident $next:tt))*]
    ) => {
        impl<$($before,)* $item, $($after,)* R: FullList> At<In<$position>>
            for $shape<$($before,)* $item, $($after,)* R>
        {
            type Item = $item;

            fn at(&self) -> &$item {
                &self.$position
            }

            fn at_mut(&mut self) -> &mut $item {
                &mut self.$position
            }

            #[cfg(test)]
            fn into_at(self) -> $item {
                self.$position
            }
        }

        impl<$($before,)* $item, $($after,)* R: FullList> Lookup<$item, In<$position>>
            for $shape<$($before,)* $item, $($after,)* R>
        {
            fn get(&self) -> &$item {
                At::<In<$position>>::at(self)
            }

            fn get_mut(&mut self) -> &mut $item {
                At::<In<$position>>::at_mut(self)
            }
        }

        #[cfg(test)]
        impl<$($before,)* $item, $($after,)* R: FullList, T> Retype<$item, In<$position>, T>
            for $shape<$($before,)* $item, $($after,)* R>
        {
            type Output = $shape<$($before,)* T, $($after,)* R>;

            fn retype(self, value: T) -> Self::Output {
                let $shape($($left,)* _, $($right,)* tail) = self;
                $shape($($left,)* value, $($right,)* tail)
            }
        }

        impl<$($before,)* $item, $($after,)* R: FullList> Pluck<$item, In<$position>>
            for $shape<$($before,)* $item, $($after,)* R>
        {
            type Rest = segment_access!(@short_type $shorter [$($before,)* $($after,)*] R);

            fn pluck(self) -> Removed<$item, Self::Rest> {
                let $shape($($left,)* $at, $($right,)* tail) = self;
                Removed {
                    value: $at,
                    rest: segment_access!(@short_value $shorter [$($left,)* $($right,)*] tail),
                }
            }
        }

        segment_access! {
            $shape $shorter [$(($before $left $prev))* ($item $at $position)]
            [$(($after $right $next))*]
        }
    };

    (@short_type List0 [] $tail:ty) => { $tail };
    (@short_type $shape:ident [$($item:ty,)+] $tail:ty) => { $shape<$($item,)+ $tail> };
    (@short_value List0 [] $tail:expr) => { $tail };
    (@short_value $shape:ident [$($item:expr,)+] $tail:expr) => { $shape($($item,)+ $tail) };
}

macro_rules! segment_end {
    (short $larger:ident $shape:ident [$($item:ident $slot:ident),+]) => {
        type Prepended<T> = $larger<T, $($item,)+ R>;

        fn prepend<T>(self, value: T) -> Self::Prepended<T> {
            let $shape($($slot,)+ tail) = self;
            $larger(value, $($slot,)+ tail)
        }
    };
    (full $shape:ident [$($item:ident $slot:ident),+]) => {
        type Prepended<T> = List1<T, Self>;

        fn prepend<T>(self, value: T) -> Self::Prepended<T> {
            List1(value, self)
        }
    };
}

macro_rules! append_segment {
    (short $larger:ident $shape:ident $first:ident $head:ident [$($item:ident $slot:ident),*]) => {
        impl<$first, $($item,)* R: FullList, T> Append<T> for $shape<$first, $($item,)* R> {
            type Output = $larger<$first, $($item,)* R::FirstOr<T>, R::Shifted<T>>;

            fn append(self, value: T) -> Self::Output {
                let $shape($head, $($slot,)* tail) = self;
                let HeadTail { head, tail } = tail.shift_append(value);
                $larger($head, $($slot,)* head, tail)
            }
        }
    };
    (full $shape:ident $first:ident $head:ident [$($item:ident $slot:ident),*]) => {
        impl<$first, $($item,)* R: FullList, T> Append<T> for $shape<$first, $($item,)* R> {
            type Output = List1<$first, <Self as FullList>::Shifted<T>>;

            fn append(self, value: T) -> Self::Output {
                let HeadTail { head, tail } = self.shift_append(value);
                List1(head, tail)
            }
        }

        impl<$first, $($item,)* R: FullList> sealed::FullList for $shape<$first, $($item,)* R> {}

        impl<$first, $($item,)* R: FullList> FullList for $shape<$first, $($item,)* R> {
            type FirstOr<T> = $first;
            type Shifted<T> = $shape<$($item,)* R::FirstOr<T>, R::Shifted<T>>;

            fn shift_append<T>(self, value: T) -> HeadTail<$first, Self::Shifted<T>> {
                let $shape($head, $($slot,)* tail) = self;
                let HeadTail { head, tail } = tail.shift_append(value);
                HeadTail { head: $head, tail: $shape($($slot,)* head, tail) }
            }
        }
    };
}

macro_rules! segment {
    (
        $shape:ident $shorter:ident $length:tt $ending:ident $($larger:ident)?
        [($first:ident $head:ident $zero:tt) $(($item:ident $slot:ident $position:tt))*]
        [$($before_last:ident $left:ident),*] ($last:ident $end:ident)
        $doc:literal
    ) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $shape<$first, $($item,)* R: FullList = List0>(pub $first, $(pub $item,)* pub R);

        impl<$first, $($item,)* R: FullList> sealed::List for $shape<$first, $($item,)* R> {}

        impl<$first, $($item,)* R: FullList> List for $shape<$first, $($item,)* R> {
            const LEN: usize = $length + R::LEN;

            segment_end!($ending $($larger)? $shape [$first $head $(, $item $slot)*]);
        }

        impl<$first, $($item,)* R: FullList> NonEmpty for $shape<$first, $($item,)* R> {
            type Head = $first;
            type Tail = segment_access!(@short_type $shorter [$($item,)*] R);

            fn pop_head(self) -> HeadTail<$first, Self::Tail> {
                let $shape($head, $($slot,)* tail) = self;
                let remaining = segment_access!(@short_value $shorter [$($slot,)*] tail);
                HeadTail { head: $head, tail: remaining }
            }

            fn join_head($head: $first, tail: Self::Tail) -> Self {
                segment!(@unpack $shorter [$($slot,)*] tail);
                $shape($head, $($slot,)* tail)
            }
        }

        append_segment!($ending $($larger)? $shape $first $head [$($item $slot),*]);

        impl<$first, $($item,)* R: FullList, Rhs: List> Add<Rhs> for $shape<$first, $($item,)* R>
        where
            Self: Concat<Rhs>,
        {
            type Output = <Self as Concat<Rhs>>::Output;

            fn add(self, rhs: Rhs) -> Self::Output {
                self.concat(rhs)
            }
        }

        impl<$first, $($item,)* R: FullList, I> At<Next<I>> for $shape<$first, $($item,)* R>
        where
            R: At<I>,
        {
            type Item = R::Item;

            fn at(&self) -> &Self::Item {
                self.$length.at()
            }

            fn at_mut(&mut self) -> &mut Self::Item {
                self.$length.at_mut()
            }

            #[cfg(test)]
            fn into_at(self) -> Self::Item {
                self.$length.into_at()
            }
        }

        impl<$first, $($item,)* R: FullList, T, I> Lookup<T, Next<I>> for $shape<$first, $($item,)* R>
        where
            R: Lookup<T, I>,
        {
            fn get(&self) -> &T {
                self.$length.get()
            }

            fn get_mut(&mut self) -> &mut T {
                self.$length.get_mut()
            }
        }

        #[cfg(test)]
        impl<$first, $($item,)* R: FullList, T, I, U> Retype<T, Next<I>, U>
            for $shape<$first, $($item,)* R>
        where
            R: Retype<T, I, U, Output: FullList>,
        {
            type Output = $shape<$first, $($item,)* R::Output>;

            fn retype(self, value: U) -> Self::Output {
                let $shape($head, $($slot,)* tail) = self;
                $shape($head, $($slot,)* tail.retype(value))
            }
        }

        impl<$first, $($item,)* R: FullList, T, I> Pluck<T, Next<I>> for $shape<$first, $($item,)* R>
        where
            R: Pluck<T, I, Rest: Fill<$last>>,
        {
            type Rest = segment_access! {
                @short_type $shorter [$($before_last,)*] <R::Rest as Fill<$last>>::Full
            };

            fn pluck(self) -> Removed<T, Self::Rest> {
                let $shape($($left,)* $end, tail) = self;
                let Removed { value, rest } = tail.pluck();
                Removed {
                    value,
                    rest: segment_access!(@short_value $shorter [$($left,)*] rest.fill($end)),
                }
            }
        }

        impl<'a, $first: 'a, $($item: 'a,)* R: FullList> ToRef<'a> for $shape<$first, $($item,)* R>
        where
            R: ToRef<'a, Output: FullList>,
        {
            type Output = $shape<&'a $first, $(&'a $item,)* R::Output>;

            fn to_ref(&'a self) -> Self::Output {
                let $shape($head, $($slot,)* tail) = self;
                $shape($head, $($slot,)* tail.to_ref())
            }
        }

        impl<'a, $first: 'a, $($item: 'a,)* R: FullList> ToMut<'a> for $shape<$first, $($item,)* R>
        where
            R: ToMut<'a, Output: FullList>,
        {
            type Output = $shape<&'a mut $first, $(&'a mut $item,)* R::Output>;

            fn to_mut(&'a mut self) -> Self::Output {
                let $shape($head, $($slot,)* tail) = self;
                $shape($head, $($slot,)* tail.to_mut())
            }
        }

        #[cfg(test)]
        impl<$first, $($item,)* R: FullList, V> Visit<V> for $shape<$first, $($item,)* R>
        where
            R: Visit<V>,
            V: Handle<$first> $(+ Handle<$item>)*,
        {
            fn visit(&self, visitor: &mut V) {
                let $shape($head, $($slot,)* tail) = self;
                visitor.handle($head);
                $(visitor.handle($slot);)*
                tail.visit(visitor);
            }
        }

        segment_access!($shape $shorter [] [($first $head $zero) $(($item $slot $position))*]);
    };
    (@unpack List0 [] $tail:ident) => {};
    (@unpack $shape:ident [$($slot:ident,)+] $tail:ident) => {
        let $shape($($slot,)+ $tail) = $tail;
    };
}

segment!(List1 List0 1 short List2 [(A a 0)] [] (A a) "A leading segment with one element.");
segment!(List2 List1 2 short List3 [(A a 0) (B b 1)] [A a] (B b) "A leading segment with two elements.");
segment!(List3 List2 3 short List4 [(A a 0) (B b 1) (C c 2)] [A a, B b] (C c) "A leading segment with three elements.");
segment!(List4 List3 4 short List5 [(A a 0) (B b 1) (C c 2) (D d 3)] [A a, B b, C c] (D d) "A leading segment with four elements.");
segment!(List5 List4 5 short List6 [(A a 0) (B b 1) (C c 2) (D d 3) (E e 4)] [A a, B b, C c, D d] (E e) "A leading segment with five elements.");
segment!(List6 List5 6 short List7 [(A a 0) (B b 1) (C c 2) (D d 3) (E e 4) (F f 5)] [A a, B b, C c, D d, E e] (F f) "A leading segment with six elements.");
segment!(List7 List6 7 full [(A a 0) (B b 1) (C c 2) (D d 3) (E e 4) (F f 5) (G g 6)] [A a, B b, C c, D d, E e, F f] (G g) "A full segment with seven elements.");
