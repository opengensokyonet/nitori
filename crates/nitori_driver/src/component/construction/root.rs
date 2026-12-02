//! Construction of a root from its start and the parts' arguments.

use nitori_hetero::list::{Concat, FullList, List, List0, NonEmpty, for_list_shapes};

use super::{ArgsOf, Construct, Part, PartList};
use crate::{
    need::{EmptyPos, Need, Pos, View},
    structure::{KindFor, NodeKind, ShareAt},
};

/// The needs of a root constructor: none, since nothing is
/// above the root.
#[diagnostic::on_unimplemented(
    message = "a constructor of the root has the build needs `{Self}`, and nothing is above the root to take them from",
    label = "not empty",
    note = "the constructors of the root can take the start and the arguments; use an empty needs list"
)]
pub(crate) trait RootBuildNeeds: Need {
    /// The view of no needs.
    fn none<'t, P: Pos>() -> View<'t, Self, P>;
}
impl RootBuildNeeds for List0 {
    fn none<'t, P: Pos>() -> View<'t, Self, P> {
        List0
    }
}

/// Run the constructors of the part `O` for the root of kind `R`.
pub(crate) trait BuildRootComps<R: NodeKind, Pt: PartList<Pt>, O: Part<Pt>>: List {
    /// The flat list of components produced by the constructors.
    type Data: List;
    /// The components, in construction order.
    fn build(start: &mut R::Start, own: &O::Args, args: &ArgsOf<Pt>) -> Self::Data;
}

macro_rules! build_root_components {
    (empty $empty:path) => {
        impl<R: NodeKind, Pt: PartList<Pt>, O: Part<Pt>> BuildRootComps<R, Pt, O> for $empty {
            type Data = Self;
            fn build(_: &mut R::Start, _: &O::Args, _: &ArgsOf<Pt>) -> Self::Data {
                List0
            }
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $first_field:ident) $(($other:ident $field:ident))*
    ) => {
        impl<Root: NodeKind, Pt: PartList<Pt>, O: Part<Pt>, $first, $($other,)* $tail: FullList, Remaining>
            BuildRootComps<Root, Pt, O> for $krate::list::$shape<$first, $($other,)* $tail>
        where
            $first: Construct<O, Pt, Root, BuildNeeds: RootBuildNeeds>,
            Self: NonEmpty<Tail = Remaining>,
            Remaining: BuildRootComps<Root, Pt, O>,
            $first::Output: Concat<Remaining::Data>,
        {
            type Data = <$first::Output as Concat<Remaining::Data>>::Output;

            fn build(start: &mut Root::Start, own: &O::Args, args: &ArgsOf<Pt>) -> Self::Data {
                let first = $first::construct::<EmptyPos>(
                    start, own, args, <$first::BuildNeeds as RootBuildNeeds>::none::<EmptyPos>(),
                );
                first.concat(Remaining::build(start, own, args))
            }
        }
    };
}
for_list_shapes!(build_root_components);

/// Building the shares of the parts `Self` for the root of the kind `R`.
pub(crate) trait BuildRootShares<R: NodeKind, Pt: PartList<Pt>>: PartList<Pt> {
    /// The shares, one list per part.
    type Data;
    /// Every part's share; `own` are the arguments of the parts `Self`,
    /// `args` those of every part.
    fn build(start: &mut R::Start, own: &Self::Args, args: &ArgsOf<Pt>) -> Self::Data;
}
impl<R, Pt, Parts, Layout> BuildRootShares<R, Pt> for crate::structure::PartsWithRows<Parts, Layout>
where
    R: NodeKind,
    Pt: PartList<Pt>,
    Parts: BuildRootShares<R, Pt>,
    Layout: crate::structure::RowLayout<R, Parts::Data>,
{
    type Data = Layout::Stored;

    fn build(start: &mut R::Start, own: &Self::Args, args: &ArgsOf<Pt>) -> Self::Data {
        Layout::store(Parts::build(start, own, args))
    }
}
macro_rules! build_root_shares {
    (empty $empty:path) => {
        impl<R: NodeKind, Pt: PartList<Pt>> BuildRootShares<R, Pt> for $empty {
            type Data = Self;
            fn build(_: &mut R::Start, _: &Self::Args, _: &ArgsOf<Pt>) -> Self::Data {
                List0
            }
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($part:ident $arg:ident))+
    ) => {
        impl<Root, Pt, $($part,)+ $tail> BuildRootShares<Root, Pt>
            for $krate::list::$shape<$($part,)+ $tail>
        where
            Root: NodeKind,
            Pt: PartList<Pt>,
            Self: PartList<Pt, Args = $krate::list::$shape<$($part::Args,)+ $tail::Args>>,
            $(
                $part: Part<Pt> + ShareAt<Root, Pt>,
                $part::Constructors: BuildRootComps<Root, Pt, $part, Data = $part::Data>,
            )+
            $tail: FullList + BuildRootShares<Root, Pt, Args: FullList, Data: FullList>,
        {
            type Data = $krate::list::$shape<$($part::Data,)+ $tail::Data>;
            fn build(start: &mut Root::Start, own: &Self::Args, all: &ArgsOf<Pt>) -> Self::Data {
                let $krate::list::$shape($($arg,)+ $value) = own;
                $krate::list::$shape(
                    $($part::Constructors::build(start, $arg, all),)+
                    $tail::build(start, $value, all),
                )
            }
        }
    };
}
for_list_shapes!(build_root_shares);

/// The shares of the root of the kind `R`: every component built in the
/// order of the parts, from `start` and the arguments.
pub(crate) fn build_root<R, Pt>(start: &mut R::Start, args: &ArgsOf<Pt>) -> <R as KindFor<Pt>>::Data
where
    R: KindFor<Pt>,
    Pt: PartList<Pt> + BuildRootShares<R, Pt, Data = <R as KindFor<Pt>>::Data>,
{
    <Pt as BuildRootShares<R, Pt>>::build(start, args, args)
}
