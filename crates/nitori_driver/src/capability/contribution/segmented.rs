//! Contribution selection from a canonical list.

use nitori_hetero::list::{FullList, List, for_list_shapes};

use super::{
    Both, Contribution, ContributionTo, FindListed, FindOwn, Hit, Join, ListedKnown, ListedOnce,
    OwnOnce, PartContribution, PartContributions, PartOfComposition, Unlisted, WrittenOnce,
};
use crate::{
    call::__pack::AnyIs,
    id::{NumberEq, Numbered},
};

/// The result of testing a part's contribution against a family.
#[doc(hidden)]
pub trait OwnEntry<F, Rest> {
    type Found;
}

impl<F: Numbered, G: Numbered, C, Rest> OwnEntry<F, Rest> for Contribution<G, C>
where
    G::Number: NumberEq<F::Number, Out: Hit<C, Rest>>,
{
    type Found = <<G::Number as NumberEq<F::Number>>::Out as Hit<C, Rest>>::Out;
}

/// The result of testing an entry of the composition's contribution declarations.
#[doc(hidden)]
pub trait ListedEntry<O, F, Rest> {
    type Found;
}

impl<O: Numbered, F: Numbered, P: Numbered, G: Numbered, C, Rest> ListedEntry<O, F, Rest>
    for PartContribution<P, G, C>
where
    G::Number: NumberEq<F::Number>,
    P::Number:
        NumberEq<O::Number, Out: Both<<G::Number as NumberEq<F::Number>>::Out, Out: Hit<C, Rest>>>,
{
    type Found = <<<P::Number as NumberEq<O::Number>>::Out as Both<
        <G::Number as NumberEq<F::Number>>::Out,
    >>::Out as Hit<C, Rest>>::Out;
}

impl<O, F, Rest, L: List + FindListed<O, F, Out: Join<Rest>>> ListedEntry<O, F, Rest> for L {
    type Found = <L::Out as Join<Rest>>::Out;
}

/// Checks own contributions within one segment.
#[doc(hidden)]
pub trait OwnSegment<Family, Rest> {
    type Found;
}

impl<Family, Rest> OwnSegment<Family, Rest> for () {
    type Found = Rest;
}

impl<Family, Rest, Head, Tail: OwnSegment<Family, Rest>> OwnSegment<Family, Rest> for (Head, Tail)
where
    Head: OwnEntry<Family, Tail::Found>,
{
    type Found = Head::Found;
}

/// Checks listed contributions within one segment.
#[doc(hidden)]
pub trait ListedSegment<Owner, Family, Rest> {
    type Found;
}

impl<Owner, Family, Rest> ListedSegment<Owner, Family, Rest> for () {
    type Found = Rest;
}

impl<Owner, Family, Rest, Head, Tail: ListedSegment<Owner, Family, Rest>>
    ListedSegment<Owner, Family, Rest> for (Head, Tail)
where
    Head: ListedEntry<Owner, Family, Tail::Found>,
{
    type Found = Head::Found;
}

trait ValidOwn<O, All> {}
impl<O, All, F, C> ValidOwn<O, All> for Contribution<F, C> where
    All: FindOwn<F, Out: WrittenOnce<O, F, Unlisted>>
{
}

trait ValidListed<Parts, All> {}
impl<Parts, All, O, F, C> ValidListed<Parts, All> for PartContribution<O, F, C> where
    Parts: AnyIs<O, Out: PartOfComposition<O> + ListedOnce<O, F, Parts, All>>
{
}

impl<Parts, All, L: List + ListedKnown<Parts, All>> ValidListed<Parts, All> for L {}

macro_rules! entries {
    () => { () };
    ($head:ident $($tail:ident)*) => { ($head, entries!($($tail)*)) };
}

macro_rules! contribution_list {
    (empty $empty:path) => {
        impl<F> FindOwn<F> for $empty {
            type Out = Unlisted;
        }
        impl<O, F> FindListed<O, F> for $empty {
            type Out = Unlisted;
        }
        impl<Parts, All> ListedKnown<Parts, All> for $empty {}
        impl<O, All> OwnOnce<O, All> for $empty {}
        impl<F, Q> PartContributions<F, Q> for $empty {
            type Resolved = $empty;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        $(($item:ident $field:ident))+
    ) => {
        impl<Family, $($item,)+ $r: FullList + FindOwn<Family>> FindOwn<Family>
            for $krate::list::$shape<$($item,)+ $r>
        where
            entries!($($item)+): OwnSegment<Family, $r::Out>,
        {
            type Out = <entries!($($item)+) as OwnSegment<Family, $r::Out>>::Found;
        }

        impl<Owner, Family, $($item,)+ $r: FullList + FindListed<Owner, Family>>
            FindListed<Owner, Family> for $krate::list::$shape<$($item,)+ $r>
        where
            entries!($($item)+): ListedSegment<Owner, Family, $r::Out>,
        {
            type Out = <entries!($($item)+) as ListedSegment<Owner, Family, $r::Out>>::Found;
        }

        impl<Parts, All, $($item: ValidListed<Parts, All>,)+ $r: FullList + ListedKnown<Parts, All>>
            ListedKnown<Parts, All> for $krate::list::$shape<$($item,)+ $r>
        {}

        impl<O, All, $($item: ValidOwn<O, All>,)+ $r: FullList + OwnOnce<O, All>>
            OwnOnce<O, All> for $krate::list::$shape<$($item,)+ $r>
        {}

        impl<Family, Q, $($item: ContributionTo<Family, Q>,)+ $r> PartContributions<Family, Q>
            for $krate::list::$shape<$($item,)+ $r>
        where
            $r: FullList + PartContributions<Family, Q, Resolved: FullList>,
        {
            type Resolved = $krate::list::$shape<$($item::Contribution,)+ $r::Resolved>;
        }
    };
}

for_list_shapes!(contribution_list);

#[cfg(test)]
mod tests {
    use core::marker::PhantomData;

    use nitori_hetero::{List, list::List0};

    use super::*;
    use crate::{
        capability::{
            CompositionContributions, Contribute, ContributionsOf,
            contribution::{ContributionLists, Listed, ListedTwice},
        },
        component::Part,
        structure::PartsWithRows,
    };

    #[derive(crate::id::Numbered)]
    struct Owner;
    #[derive(crate::id::Numbered)]
    struct Family;

    #[test]
    fn contribution_in_a_splice_after_the_first_segment_is_found_once() {
        type Present = PartContribution<Owner, Family, u32>;
        type Listing = List![
            List0,
            List0,
            List0,
            List0,
            List0,
            List0,
            List0,
            List![Present]
        ];
        fn found<T: FindListed<Owner, Family, Out = Listed<u32>>>() {}
        found::<Listing>();

        type Duplicate = List![Present, Listing];
        fn found_twice<T: FindListed<Owner, Family, Out = ListedTwice>>() {}
        found_twice::<Duplicate>();
    }

    struct Own;
    struct FromComposition;

    impl Contribute<Family> for Own {
        type Needs = List0;
    }
    impl Contribute<Family> for FromComposition {
        type Needs = List0;
    }
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![Contribution<Family, Own>];
    }

    #[derive(crate::id::Numbered)]
    struct UnlistedOwner;
    impl<L> Part<L> for UnlistedOwner {
        type Args = ();
    }

    #[derive(crate::id::Numbered)]
    struct ListedOwner;
    impl<L> Part<L> for ListedOwner {
        type Args = ();
    }

    struct Fixture<Parts>(PhantomData<Parts>);
    impl<Parts: 'static> ContributionLists for Fixture<Parts> {
        type Parts = PartsWithRows<Parts, ()>;
        type Contributions = List![PartContribution<ListedOwner, Family, FromComposition>];
    }

    #[test]
    fn resolved_contributions_keep_the_slots_across_segments() {
        type Segmented = List![
            Owner,
            UnlistedOwner,
            UnlistedOwner,
            UnlistedOwner,
            UnlistedOwner,
            UnlistedOwner,
            UnlistedOwner,
            ListedOwner,
            UnlistedOwner,
        ];
        type Expected = List![Own, (), (), (), (), (), (), FromComposition, ()];

        fn check<Q: CompositionContributions<Family, Contributions = Expected>>() {
            let _: PhantomData<ContributionsOf<Q, Family>> = PhantomData::<Expected>;
        }
        check::<Fixture<Segmented>>();
    }
}
