//! Positional dispatch of a canonical sum through short contribution loans.

use core::marker::PhantomData;

use nitori_hetero::{
    list::{
        FullList, List, List0, List1, List2, List3, List4, List5, List6, List7, for_list_shapes,
    },
    sum::{FullSum, Sum, Sum0, Sum1, Sum2, Sum3, Sum4, Sum5, Sum6, Sum7},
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

impl<Loan, Arg, Out> DispatchByPart<Loan, Sum0, Arg, Out> for List0 {
    fn dispatch(_: &mut Loan, item: Sum0, _: Arg) -> Out {
        match item {}
    }
}

impl<Loan, Arg, Out> DispatchBranch<Loan, Sum0, Arg, Out> for () {
    fn run(_: &mut Loan, item: Sum0, _: Arg) -> Out {
        match item {}
    }
}

macro_rules! dispatch_segment {
    ($list:ident, $sum:ident; $(($branch:ident, $item:ident, $variant:ident)),+ $(,)?) => {
        impl<Loan, Arg, Out, $($branch, $item,)+ BranchTail, SumTail>
            DispatchByPart<Loan, $sum<$($item,)+ SumTail>, Arg, Out>
            for $list<$($branch,)+ BranchTail>
        where
            $($branch: DispatchBranch<Loan, $item, Arg, Out>,)+
            BranchTail: FullList + DispatchByPart<Loan, SumTail, Arg, Out>,
            SumTail: FullSum,
        {
            fn dispatch(loan: &mut Loan, item: $sum<$($item,)+ SumTail>, arg: Arg) -> Out {
                match item {
                    $($sum::$variant(value) => $branch::run(loan, value, arg),)+
                    $sum::Next(tail) => BranchTail::dispatch(loan, tail, arg),
                }
            }
        }
    };
}

dispatch_segment!(List1, Sum1; (A, X, V0));
dispatch_segment!(List2, Sum2; (A, X, V0), (B, Y, V1));
dispatch_segment!(List3, Sum3; (A, X, V0), (B, Y, V1), (C, Z, V2));
dispatch_segment!(List4, Sum4; (A, X, V0), (B, Y, V1), (C, Z, V2), (D, U, V3));
dispatch_segment!(List5, Sum5; (A, X, V0), (B, Y, V1), (C, Z, V2), (D, U, V3), (E, V, V4));
dispatch_segment!(List6, Sum6; (A, X, V0), (B, Y, V1), (C, Z, V2), (D, U, V3), (E, V, V4), (F, W, V5));
dispatch_segment!(List7, Sum7; (A, X, V0), (B, Y, V1), (C, Z, V2), (D, U, V3), (E, V, V4), (F, W, V5), (G, T, V6));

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
