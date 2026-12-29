//! Argument layout and metadata for the composition's segmented list of parts.

use nitori_hetero::list::{Concat, FullList, NonEmpty, for_list_shapes};

use crate::{
    call::__pack::{AnyIs, InPart, ListRest, Or, PartsCalls, PartsComps},
    capability::contribution::{OwnListedOnce, OwnOnce},
    component::{FindArgs, Part, PartList, PartsNumbered},
    id::{False, NumberEq, Numbered, True},
    react::selection::{PartReactionDeclarations, ReactionDeclarations},
    structure::ShareAt,
};

/// A full part-list tail whose arguments form a full list tail.
pub(super) trait FullPartList<L>: FullList + PartList<L, Args: FullList> {}

trait MatchArg<Owner, Candidate, Wanted, Given> {
    fn get(arg: &Given) -> Option<&Wanted>;
}

impl<O, A> MatchArg<O, O, A, A> for True {
    fn get(arg: &A) -> Option<&A> {
        Some(arg)
    }
}

impl<O, P, Wanted, Given> MatchArg<O, P, Wanted, Given> for False {
    fn get(_: &Given) -> Option<&Wanted> {
        None
    }
}

macro_rules! part_segment {
    (empty $empty:path) => {
        impl<L> PartList<L> for $empty {
            type Sequence = Self;
            type Args = Self;
        }

        impl<L> FullPartList<L> for $empty {}

        impl<O: Part<L>, L> FindArgs<O, L> for $empty {
            fn find(_: &Self::Args) -> Option<&O::Args> {
                None
            }
        }

        impl PartsNumbered for $empty {}

        impl<K, L> PartsCalls<K, L> for $empty {
            type Calls = $empty;
        }

        impl<K, L> PartsComps<K, L> for $empty {
            type Comps = $empty;
        }

        impl<Ks, L> ReactionDeclarations<Ks, L> for $empty {
            type Declarations = $empty;
        }

        impl<L> OwnListedOnce<L> for $empty {}

        impl<K> AnyIs<K> for $empty {
            type Out = False;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        $(($part:ident $args:ident))+
    ) => {
        impl<L, $($part: Part<L>,)+ $r: FullPartList<L>> PartList<L>
            for $krate::list::$shape<$($part,)+ $r>
        {
            type Sequence = Self;
            type Args = $krate::list::$shape<$($part::Args,)+ $r::Args>;
        }

        part_segment!(@full $krate::list::$shape; [$($part)+] $r);

        impl<O, L, $($part,)+ $r> FindArgs<O, L> for $krate::list::$shape<$($part,)+ $r>
        where
            O: Part<L> + Numbered,
            $r: FullPartList<L> + FindArgs<O, L>,
            $(
                $part: Part<L> + Numbered,
                $part::Number: NumberEq<O::Number, Out: MatchArg<O, $part, O::Args, $part::Args>>,
            )+
        {
            fn find(args: &Self::Args) -> Option<&O::Args> {
                let $krate::list::$shape($($args,)+ $tail) = args;
                $(
                    if let Some(arg) =
                        <<$part::Number as NumberEq<O::Number>>::Out as MatchArg<
                            O, $part, O::Args,
                            $part::Args,
                        >>::get($args)
                    {
                        return Some(arg);
                    }
                )+
                $r::find($tail)
            }
        }

        impl<$($part: Numbered,)+ $r: FullList + PartsNumbered> PartsNumbered
            for $krate::list::$shape<$($part,)+ $r>
        {}

        impl<K, L, $($part,)+ $r: FullList, Owner, Rest> PartsCalls<K, L>
            for $krate::list::$shape<$($part,)+ $r>
        where
            Self: NonEmpty<Head = Owner, Tail = Rest>,
            Owner: ShareAt<K, L, Calls: Concat<Rest::Calls, Output: ListRest>>,
            Rest: PartsCalls<K, L>,
        {
            type Calls = <Owner::Calls as Concat<Rest::Calls>>::Output;
        }

        impl<K, L, $($part,)+ $r: FullList, Owner, Rest> PartsComps<K, L>
            for $krate::list::$shape<$($part,)+ $r>
        where
            Self: NonEmpty<Head = Owner, Tail = Rest>,
            Owner: ShareAt<K, L, Data: InPart<Owner, Out: Concat<Rest::Comps, Output: ListRest>>>,
            Rest: PartsComps<K, L>,
        {
            type Comps = <<Owner::Data as InPart<Owner>>::Out as Concat<Rest::Comps>>::Output;
        }

        impl<Ks, L, $($part,)+ $r: FullList, Owner, Rest> ReactionDeclarations<Ks, L>
            for $krate::list::$shape<$($part,)+ $r>
        where
            Self: NonEmpty<Head = Owner, Tail = Rest>,
            Owner: PartReactionDeclarations<Ks, L, Declarations: Concat<Rest::Declarations>>,
            Rest: ReactionDeclarations<Ks, L>,
        {
            type Declarations = <Owner::Declarations as Concat<Rest::Declarations>>::Output;
        }

        impl<L, $($part,)+ $r: FullList, Owner, Rest> OwnListedOnce<L>
            for $krate::list::$shape<$($part,)+ $r>
        where
            Self: NonEmpty<Head = Owner, Tail = Rest>,
            Owner: Part<L>,
            Owner::Contributions: OwnOnce<Owner, Owner::Contributions>,
            Rest: OwnListedOnce<L>,
        {}

        impl<K: Numbered, $($part,)+ $r: FullList, Owner, Rest> AnyIs<K>
            for $krate::list::$shape<$($part,)+ $r>
        where
            Self: NonEmpty<Head = Owner, Tail = Rest>,
            Owner: Numbered<Number: NumberEq<K::Number, Out: Or<Rest::Out>>>,
            Rest: AnyIs<K>,
        {
            type Out = <<Owner::Number as NumberEq<K::Number>>::Out as Or<Rest::Out>>::Out;
        }
    };
    (@full $krate:ident::list::List7; [$($part:ident)+] $r:ident) => {
        impl<L, $($part: Part<L>,)+ $r: FullPartList<L>> FullPartList<L>
            for $krate::list::List7<$($part,)+ $r>
        {}
    };
    (@full $krate:ident::list::$shape:ident; [$($part:ident)+] $r:ident) => {};
}

for_list_shapes!(part_segment);

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use nitori_hetero::list::{List, List0, list, list_pat};

    use super::*;
    use crate::{
        call::__pack::Comp,
        component::{ArgsOf, part_args},
        react::ReactsTo,
        structure::Share,
    };

    #[derive(Numbered)]
    struct Head;
    #[derive(Numbered)]
    struct Gap;
    #[derive(Numbered)]
    struct Tail;
    #[derive(Numbered)]
    struct Absent;
    #[derive(Numbered)]
    struct FirstKind;
    #[derive(Numbered)]
    struct SecondKind;
    #[derive(Numbered)]
    struct Point;

    impl<L> Part<L> for Head {
        type Args = u8;
        type Shares = List![
            Share<FirstKind, List![u8], List![u16], List![ReactsTo<Point, u16>]>,
            Share<SecondKind, List0, List0, List![ReactsTo<Point, u32>]>,
        ];
    }

    impl<L> Part<L> for Tail {
        type Args = String;
        type Shares = List![
            Share<FirstKind, List![u16], List![u32], List![ReactsTo<Point, u64>]>,
        ];
    }

    impl<L> Part<L> for Gap {
        type Args = ();
    }

    impl<L> Part<L> for Absent {
        type Args = bool;
    }

    type Parts = List![Head, Gap, Gap, Gap, Gap, Gap, Gap, Gap, Tail];

    #[test]
    fn part_arguments_keep_the_segment_shape_and_borrow_the_matched_field() {
        let args: ArgsOf<Parts> = list![7u8, (), (), (), (), (), (), (), String::from("tail")];
        let list_pat![_, _, _, _, _, _, _, _, tail] = &args;

        assert_eq!(part_args::<Head, Parts>(&args), Some(&7u8));
        assert!(core::ptr::eq(
            part_args::<Tail, Parts>(&args).unwrap(),
            tail
        ));
        assert_eq!(part_args::<Absent, Parts>(&args), None);
    }

    #[test]
    fn part_metadata_keeps_order_across_segments() {
        type Reactions = List![ReactsTo<Point, u16>, ReactsTo<Point, u32>, ReactsTo<Point, u64>];

        fn check<P>()
        where
            P: PartsNumbered
                + PartsCalls<FirstKind, P, Calls = List![u16, u32]>
                + PartsComps<FirstKind, P, Comps = List![Comp<Head, u8>, Comp<Tail, u16>]>
                + ReactionDeclarations<List![FirstKind, SecondKind], P, Declarations = Reactions>
                + OwnListedOnce<P>
                + AnyIs<Tail, Out = True>
                + AnyIs<Absent, Out = False>,
        {
        }
        check::<Parts>();
    }
}
