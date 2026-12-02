//! Construction order and the canonical list of components it produces.

use nitori_hetero::list::{Concat, FullList, List, List0, List1, NonEmpty, for_list_shapes};

use super::{ArgsOf, Build, Constructors, Group, One, Part, PartList};
use crate::{
    need::{Need, Pos, View},
    structure::NodeKind,
};

mod root;

pub(crate) use root::{BuildRootShares, build_root};

/// The components and their constructors in one part's share.
pub trait ShareData<O, L, K> {
    type Data: List + 'static;
    type Constructors: List + 'static;
}

pub trait FullComponents<O, L, K>: FullList + ShareData<O, L, K, Constructors: FullList> {}

macro_rules! share_components {
    (empty $empty:path) => {
        impl<O, L, K> ShareData<O, L, K> for $empty {
            type Data = Self;
            type Constructors = Self;
        }
        impl<O, L, K> FullComponents<O, L, K> for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($component:ident $field:ident))+
    ) => {
        impl<O, L, K, $($component: 'static,)+ $tail: FullComponents<O, L, K> + 'static>
            ShareData<O, L, K> for $krate::list::$shape<$($component,)+ $tail>
        {
            type Data = Self;
            type Constructors = $krate::list::$shape<$(One<$component>,)+ $tail::Constructors>;
        }
        share_components!(@full [$krate $shape] [$($component,)+] [$tail]);
    };
    (@full [$krate:ident List7] [$($component:ident,)+] [$tail:ident]) => {
        impl<O, L, K, $($component: 'static,)+ $tail: FullComponents<O, L, K> + 'static>
            FullComponents<O, L, K> for $krate::list::List7<$($component,)+ $tail>
        {}
    };
    (@full [$krate:ident $shape:ident] [$($component:ident,)+] [$tail:ident]) => {};
}
for_list_shapes!(share_components);

impl<O, L, K, ConstructorsList> ShareData<O, L, K> for Constructors<ConstructorsList>
where
    ConstructorsList: Constructed<O, L, K> + 'static,
{
    type Data = ConstructorsList::Data;
    type Constructors = ConstructorsList;
}

/// The component list produced by a list of constructors.
pub trait Constructed<O, L, K>: List {
    type Data: List + 'static;
}

macro_rules! construction_outputs {
    (empty $empty:path) => {
        impl<O, L, K> Constructed<O, L, K> for $empty {
            type Data = Self;
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $first_field:ident) $(($other:ident $field:ident))*
    ) => {
        impl<O, L, K, $first, $($other,)* $tail: FullList, Remaining> Constructed<O, L, K>
            for $krate::list::$shape<$first, $($other,)* $tail>
        where
            O: Part<L>,
            L: PartList<L>,
            K: NodeKind,
            $first: ConstructorItems<O, L, K>,
            Self: NonEmpty<Tail = Remaining>,
            Remaining: Constructed<O, L, K>,
            $first::Items: Concat<Remaining::Data, Output: 'static>,
        {
            type Data = <$first::Items as Concat<Remaining::Data>>::Output;
        }
    };
}
for_list_shapes!(construction_outputs);

/// The field types of a constructor, known before running it.
pub trait ConstructorItems<O: Part<L>, L: PartList<L>, K: NodeKind> {
    type Items: List + 'static;
}

impl<O: Part<L>, L: PartList<L>, K: NodeKind, C: Build<O, L, K, Output = C>>
    ConstructorItems<O, L, K> for One<C>
{
    type Items = List1<C>;
}

impl<O: Part<L>, L: PartList<L>, K: NodeKind, G: Build<O, L, K, Output: List>>
    ConstructorItems<O, L, K> for Group<G>
{
    type Items = G::Output;
}

/// Runs a constructor and hands its components back in field order.
pub trait Construct<O: Part<L>, L: PartList<L>, K: NodeKind> {
    type BuildNeeds: Need;
    type Output: List + 'static;

    fn construct<P: Pos>(
        start: &mut K::Start,
        own: &O::Args,
        args: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output;
}

impl<O: Part<L>, L: PartList<L>, K: NodeKind, C: Build<O, L, K, Output = C>> Construct<O, L, K>
    for One<C>
{
    type BuildNeeds = C::BuildNeeds;
    type Output = List1<C>;

    fn construct<P: Pos>(
        start: &mut K::Start,
        own: &O::Args,
        args: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output {
        List1(C::build::<P>(start, own, args, view), List0)
    }
}

impl<O: Part<L>, L: PartList<L>, K: NodeKind, G: Build<O, L, K, Output: List>> Construct<O, L, K>
    for Group<G>
{
    type BuildNeeds = G::BuildNeeds;
    type Output = G::Output;

    fn construct<P: Pos>(
        start: &mut K::Start,
        own: &O::Args,
        args: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output {
        G::build::<P>(start, own, args, view)
    }
}
