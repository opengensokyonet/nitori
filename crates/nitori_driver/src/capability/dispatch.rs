//! Positional dispatch of a canonical sum through short contribution loans.

use core::marker::PhantomData;

use nitori_hetero::{
    for_list_sum_shapes,
    list::{FullList, List, for_list_shapes},
    sum::{FullSum, Sum, Sum0},
};

/// Runs the contribution of one part using a short borrow of the operation.
///
/// A branch may call [`ShortContribution`](crate::driver::ShortContribution)
/// with the inputs it borrows. Other branches can reuse those inputs after
/// this branch returns.
pub trait DispatchBranch<Loan, Item, Arg, Out> {
    /// Runs the selected branch with its owned, or already borrowed, item.
    fn run(loan: &mut Loan, item: Item, arg: Arg) -> Out;
}

/// The part served by one explicitly declared dispatch branch.
pub trait BranchOwner {
    /// The part in the order used by this branch table.
    type Part;
}

/// A branch occupying a part's slot when that part has no contribution.
pub struct EmptyBranch<P>(PhantomData<fn() -> P>);

impl<P> BranchOwner for EmptyBranch<P> {
    type Part = P;
}

impl<P, Loan, Item, Arg, Out> DispatchBranch<Loan, Item, Arg, Out> for EmptyBranch<P>
where
    (): DispatchBranch<Loan, Item, Arg, Out>,
{
    fn run(loan: &mut Loan, item: Item, arg: Arg) -> Out {
        <() as DispatchBranch<Loan, Item, Arg, Out>>::run(loan, item, arg)
    }
}

/// The part sequence recorded by an explicitly declared branch table.
///
/// A composition checks the owners in the same order as the corresponding
/// contribution family. Even two empty slots cannot be swapped.
///
/// ```compile_fail,E0271
/// use nitori_driver::{
///     capability::{BranchParts, EmptyBranch},
///     nitori_hetero::{List, list::List as CanonicalList},
/// };
///
/// struct First;
/// struct Second;
/// fn compose<P: CanonicalList, B: BranchParts<Parts = P>>() {}
/// compose::<List![First, Second], List![EmptyBranch<Second>, EmptyBranch<First>]>();
/// ```
pub trait BranchParts: List {
    /// The branch owners, in canonical list order.
    type Parts: List;
}

macro_rules! branch_parts {
    (empty $empty:path) => {
        impl BranchParts for $empty {
            type Parts = Self;
        }
    };
    (segment $krate:ident::list::$list:ident; $rest:ident $tail:ident;
        $(($branch:ident $field:ident))+
    ) => {
        impl<$($branch: BranchOwner,)+ $rest: FullList + BranchParts<Parts: FullList>>
            BranchParts for $krate::list::$list<$($branch,)+ $rest>
        {
            type Parts = $krate::list::$list<$($branch::Part,)+ $rest::Parts>;
        }
    };
}

for_list_shapes!(branch_parts);

/// A canonical list with one branch per alternative of a canonical sum.
///
/// The alternative's position selects the branch. Equal alternative types
/// can select different branches. An impossible alternative can use
/// [`Sum0`] as its type and [`EmptyBranch`] as its branch.
pub trait DispatchByPart<Loan, Item: Sum, Arg, Out>: List {
    /// Dispatches the active alternative, borrowing the selected branch alone.
    fn dispatch(loan: &mut Loan, item: Item, arg: Arg) -> Out;
}

/// A canonical contribution list whose branches all run in part order.
pub trait EachByPart<Loan, Arg>: List {
    /// Runs each branch with a fresh borrow of `loan` and the accumulated argument.
    fn each(loan: &mut Loan, arg: &mut Arg);
}

impl<Loan, Arg> DispatchBranch<Loan, (), &mut Arg, ()> for () {
    fn run(_: &mut Loan, (): (), _: &mut Arg) {}
}

macro_rules! each_segment {
    (empty $empty:path) => {
        impl<Loan, Arg> EachByPart<Loan, Arg> for $empty {
            fn each(_: &mut Loan, _: &mut Arg) {}
        }
    };
    (segment $krate:ident::list::$list:ident; $rest:ident $tail:ident;
        $(($branch:ident $field:ident))+
    ) => {
        impl<Loan, Arg, $($branch,)+ $rest> EachByPart<Loan, Arg>
            for $krate::list::$list<$($branch,)+ $rest>
        where
            $($branch: for<'a> DispatchBranch<Loan, (), &'a mut Arg, ()>,)+
            $rest: FullList + EachByPart<Loan, Arg>,
        {
            fn each(loan: &mut Loan, arg: &mut Arg) {
                $($branch::run(loan, (), arg);)+
                $rest::each(loan, arg);
            }
        }
    };
}

for_list_shapes!(each_segment);

impl<Loan, Arg, Out> DispatchBranch<Loan, Sum0, Arg, Out> for () {
    fn run(_: &mut Loan, item: Sum0, _: Arg) -> Out {
        match item {}
    }
}

macro_rules! dispatch_segment {
    (empty $empty_list:path, $empty_sum:path) => {
        impl<Loan, Arg, Out> DispatchByPart<Loan, $empty_sum, Arg, Out> for $empty_list {
            fn dispatch(_: &mut Loan, item: $empty_sum, _: Arg) -> Out {
                match item {}
            }
        }
    };
    (segment $klist:ident::list::$list:ident, $ksum:ident::sum::$sum:ident;
        $r:ident $tail:ident, $s:ident $next:ident;
        $(($branch:ident $item:ident $row:ident $variant:ident $index:literal))+
    ) => {
        impl<Loan, Arg, Out, $($branch, $item,)+ $r, $s>
            DispatchByPart<Loan, $ksum::sum::$sum<$($item,)+ $s>, Arg, Out>
            for $klist::list::$list<$($branch,)+ $r>
        where
            $($branch: DispatchBranch<Loan, $item, Arg, Out>,)+
            $r: FullList + DispatchByPart<Loan, $s, Arg, Out>,
            $s: FullSum,
        {
            fn dispatch(loan: &mut Loan, item: $ksum::sum::$sum<$($item,)+ $s>, arg: Arg) -> Out {
                match item {
                    $($ksum::sum::$sum::$variant(value) => $branch::run(loan, value, arg),)+
                    $ksum::sum::$sum::$next(tail) => $r::dispatch(loan, tail, arg),
                }
            }
        }
    };
}

for_list_sum_shapes!(dispatch_segment);

#[cfg(test)]
mod tests {
    use nitori_hetero::{
        List, Sum,
        position::{In, Next},
        sum,
    };

    use super::*;

    struct Add<const SCALE: u32>;

    impl<const SCALE: u32> DispatchBranch<u32, u32, (), u32> for Add<SCALE> {
        fn run(loan: &mut u32, item: u32, (): ()) -> u32 {
            *loan += SCALE * item;
            *loan
        }
    }

    #[test]
    fn repeats_remain_distinct_across_a_segment_and_empty_slots() {
        type Branches = List![Add<1>, (), (), (), (), (), (), Add<10>];
        type Items = Sum![u32, Sum0, Sum0, Sum0, Sum0, Sum0, Sum0, u32];
        let mut state = 1;
        let first: Items = sum::inject::<_, In<0>, _>(2u32);
        let last: Items = sum::inject::<_, Next<In<6>>, _>(3u32);
        assert_eq!(Branches::dispatch(&mut state, first, ()), 3);
        assert_eq!(Branches::dispatch(&mut state, last, ()), 33);
    }
}
