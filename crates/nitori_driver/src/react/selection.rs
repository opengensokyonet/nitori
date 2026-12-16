//! Kind enumeration and selection of the reactions declared in a composition.

use nitori_hetero::list::{Concat, FullList, List, NonEmpty, for_list_shapes};

use super::{ReactionChoice, ReactsTo, choice::Conditional};
use crate::{
    id::{False, NumberEq, Numbered, True},
    structure::{NodeKind, ShareAt},
};

/// Every kind at or below the kind `Self`, `Self` first.
pub trait AllKinds {
    /// The kinds.
    type Kinds: List;
}
impl<K: NodeKind> AllKinds for K
where
    K::Children: KidKinds,
{
    type Kinds = <<K::Children as KidKinds>::Kinds as List>::Prepended<K>;
}
/// Every kind at or below a list of children.
pub trait KidKinds {
    /// The kinds.
    type Kinds: List;
}
// ------------------------------------------------------------------ the reactions

/// Apply the choice only to matching points. Other points keep a concrete tail
/// even when the composition is generic over the choice.
pub trait Keep<R, Rest: List, C = True> {
    /// The selected reactions.
    type Out: List;
}
impl<C: ReactionChoice, R, Rest: List> Keep<R, Rest, C> for True {
    type Out = C::Prepend<R, Rest>;
}
impl<C, R, Rest: List> Keep<R, Rest, C> for False {
    type Out = Rest;
}

/// The reactions to the point `P` in declaration order.
pub trait Filter<P> {
    /// The reactions.
    type Out: List;
}
macro_rules! filter_segment {
    (empty $empty:path) => {
        impl<P> Filter<P> for $empty {
            type Out = $empty;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        ($first:ident $first_field:ident) $(($item:ident $field:ident))*
    ) => {
        impl<P: Numbered, Q: Numbered, Handler, $($item,)* $r: FullList> Filter<P>
            for $krate::list::$shape<ReactsTo<Q, Handler>, $($item,)* $r>
        where
            Self: NonEmpty<Tail: Filter<P>>,
            Q::Number: NumberEq<P::Number, Out: Keep<Handler, FilteredTail<Self, P>>>,
        {
            type Out = <<Q::Number as NumberEq<P::Number>>::Out
                as Keep<Handler, FilteredTail<Self, P>>>::Out;
        }

        impl<P: Numbered, Q: Numbered, Handler, Choice, $($item,)* $r: FullList> Filter<P>
            for $krate::list::$shape<Conditional<Q, Handler, Choice>, $($item,)* $r>
        where
            Self: NonEmpty<Tail: Filter<P>>,
            Q::Number: NumberEq<P::Number, Out: Keep<Handler, FilteredTail<Self, P>, Choice>>,
        {
            type Out = <<Q::Number as NumberEq<P::Number>>::Out
                as Keep<Handler, FilteredTail<Self, P>, Choice>>::Out;
        }
    };
}

type FilteredTail<L, P> = <<L as NonEmpty>::Tail as Filter<P>>::Out;

for_list_shapes!(filter_segment);

/// The reaction declarations of one part in the eligible kinds, in kind order.
pub trait PartReactionDeclarations<Ks, L> {
    /// The declarations for all points on this route.
    type Declarations: List;
}
macro_rules! reactions_along_segment {
    (empty $empty:path) => {
        impl<O, L> PartReactionDeclarations<$empty, L> for O {
            type Declarations = $empty;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        ($first:ident $head:ident) $(($item:ident $field:ident))*
    ) => {
        impl<Owner, Parts, Kind, $($item,)* $r: FullList, Rest, RestDeclarations: List>
            PartReactionDeclarations<$krate::list::$shape<Kind, $($item,)* $r>, Parts> for Owner
        where
            $krate::list::$shape<Kind, $($item,)* $r>: NonEmpty<Tail = Rest>,
            Owner: ShareAt<Kind, Parts, Reacts: Concat<RestDeclarations>>
                + PartReactionDeclarations<Rest, Parts, Declarations = RestDeclarations>,
        {
            type Declarations = <Owner::Reacts as Concat<RestDeclarations>>::Output;
        }
    };
}

for_list_shapes!(reactions_along_segment);

/// The reaction declarations in the eligible kinds, in part order then kind order.
pub trait ReactionDeclarations<Ks, L> {
    /// The declarations shared by every firing point on this route.
    type Declarations: List;
}
impl<Ks, L, Parts: ReactionDeclarations<Ks, L>, Layout> ReactionDeclarations<Ks, L>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    type Declarations = Parts::Declarations;
}

#[cfg(test)]
mod tests {
    use nitori_hetero::List;

    use super::*;

    #[derive(Numbered)]
    struct Selected;
    #[derive(Numbered)]
    struct Other;

    #[test]
    fn filters_reactions_across_segments_in_declaration_order() {
        type Pick<R> = ReactsTo<Selected, R>;
        type Declarations = List![
            Pick<u8>,
            ReactsTo<Other, ()>,
            Pick<u16>,
            Pick<u32>,
            Pick<u64>,
            Pick<i8>,
            Pick<i16>,
            ReactsTo<Other, ()>,
            Pick<i32>,
            Pick<i64>,
        ];
        fn check<R: Filter<Selected, Out = List![u8, u16, u32, u64, i8, i16, i32, i64]>>() {}
        check::<Declarations>();
    }

    #[test]
    fn conditional_entries_preserve_the_order_of_unconditional_neighbors() {
        type Declarations<C> = List![
            ReactsTo<Selected, u8>,
            Conditional<Other, i8, C>,
            Conditional<Selected, u16, C>,
            ReactsTo<Selected, u32>,
        ];
        fn check<Entries: Filter<Selected, Out = Expected>, Expected: List>() {}
        check::<Declarations<True>, List![u8, u16, u32]>();
        check::<Declarations<False>, List![u8, u32]>();
    }
}
