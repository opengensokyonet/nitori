//! Intersects the candidate kinds for every local field in an Under need.

use nitori_hetero::list::{FullList, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{Composition, PartsOf},
    driver::{operation_context, route_walk::RouteWalk},
    id::And,
    need::{MemberNeed, MemberRoute, Mut, Ref, Shape, TreePosition, Under, View, WakerOf},
    structure::{KindFor, NodeKind},
};

use super::{
    BranchMatch, Fact, Fact1, Fact2, Loan, MemberPath, NodeAt, Project, RowSlots, VisibleField,
    fields::{FieldPosition, InRow, Simultaneous},
};

/// All kinds at or below an anchor kind.
pub trait Descendants<F: Fact1> {
    /// The set of candidate kinds, with one bit per kind.
    type Mask;
}

/// Kinds at or below an anchor that own exactly one component of type `T`.
pub trait MemberCandidates<F: Fact2> {
    /// The set of candidate kinds, with one bit per kind.
    type Mask;
}

/// Resolves a candidate set only if it names exactly one kind.
#[diagnostic::on_unimplemented(message = "external Under needs exactly one matching member kind")]
pub trait UniqueMember<F: Fact1> {
    /// The kind selected by the singleton mask.
    type Kind: NodeKind;
}

#[diagnostic::on_unimplemented(
    message = "this need form is not yet supported for a member of an external Under"
)]
pub trait Candidates<Q, Anchor> {
    type Mask;
}

impl<Q: Descendants<Fact<A>>, A> Candidates<Q, A> for List0 {
    type Mask = Q::Mask;
}

impl<Q: MemberCandidates<Fact<(A, T)>>, A, T> Candidates<Q, A> for Mut<T> {
    type Mask = Q::Mask;
}

impl<Q: MemberCandidates<Fact<(A, T)>>, A, T> Candidates<Q, A> for Ref<T> {
    type Mask = Q::Mask;
}

impl<Q: MemberCandidates<Fact<(A, T)>>, A, T> Candidates<Q, A> for WakerOf<T> {
    type Mask = Q::Mask;
}

type Mask<Q, A, N> = <N as Candidates<Q, A>>::Mask;
type Head<L> = <L as NonEmpty>::Head;
type Tail<L> = <L as NonEmpty>::Tail;

macro_rules! candidate_lists {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($item:ident $binding:ident))+
    ) => {
        impl<Q, AnchorKind, $($item,)+ $tail: FullList> Candidates<Q, AnchorKind>
            for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: NonEmpty,
            Head<Self>: Candidates<Q, AnchorKind, Mask: And<Mask<Q, AnchorKind, Tail<Self>>>>,
            Tail<Self>: Candidates<Q, AnchorKind>,
        {
            type Mask = <Mask<Q, AnchorKind, Head<Self>> as And<Mask<Q, AnchorKind, Tail<Self>>>>::Out;
        }
    };
}

for_list_shapes!(candidate_lists);

pub(super) type Anchor<Q, K, A> = <Q as VisibleField<Fact<(K, A)>>>::Owner;
type Member<Q, A, N> = <Q as UniqueMember<Fact<Mask<Q, A, N>>>>::Kind;
type Route<Q, A, N> = <Q as MemberPath<Fact<(A, Member<Q, A, N>)>>>::Route;
type MemberPosition<Q, A, N> = FieldPosition<Q, Member<Q, A, N>, InRow, N>;
type UnderPosition<Q, A, N> =
    TreePosition<<Route<Q, A, N> as MemberRoute>::Shape, MemberPosition<Q, A, N>>;
type Members<'a, Q, A, N> = <<Route<Q, A, N> as MemberRoute>::Shape as Shape>::Out<
    'a,
    View<'a, N, MemberPosition<Q, A, N>>,
>;

impl<Q, K, A, N> Project<Q, K> for Under<A, N>
where
    Q: Composition
        + VisibleField<Fact<(K, A)>>
        + NodeAt<Fact<Anchor<Q, K, A>>>
        + UniqueMember<Fact<Mask<Q, Anchor<Q, K, A>, N>>>
        + MemberPath<Fact<(Anchor<Q, K, A>, Member<Q, Anchor<Q, K, A>, N>)>>
        + RowSlots<Fact<Member<Q, Anchor<Q, K, A>, N>>>,
    K: NodeKind,
    A: 'static,
    Anchor<Q, K, A>: KindFor<PartsOf<Q>>,
    Member<Q, Anchor<Q, K, A>, N>: KindFor<PartsOf<Q>>,
    N: Candidates<Q, Anchor<Q, K, A>>
        + Simultaneous<Q, Member<Q, Anchor<Q, K, A>, N>, InRow>
        + for<'a> MemberNeed<
            Collected<'a, UnderPosition<Q, Anchor<Q, K, A>, N>> = Members<
                'a,
                Q,
                Anchor<Q, K, A>,
                N,
            >,
        >,
{
    type Position = UnderPosition<Q, Anchor<Q, K, A>, N>;

    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
        let node = Q::node_at(loan.root, loan.address);
        let own = BranchMatch::Below(Q::route_at(&loan.route));
        let context = operation_context::<Q>(loan.context);
        Q::members(node, own, |source, data| {
            N::borrow(&mut Q::split(source, data), &context)
        })
    }
}

/// Whether the lend point `route` leads to, of the kind `K`, is live. Finding
/// it by its key address alone would match the address against every child kind
/// at each level.
#[inline]
pub fn live<Q, K>(
    root: &crate::call::RootMut<'_, Q>,
    route: &crate::structure::KeyRoute<crate::call::RootOf<Q>>,
) -> Option<()>
where
    Q: NodeAt<Fact<K>>,
    K: KindFor<PartsOf<Q>>,
{
    Q::Route::descend_ref(root.node_ref(), &(), route).map(drop)
}

/// The views of the members `M` below the anchor `A`, in the route's shape.
type MemberLoans<'a, Q, A, M, V> =
    <<<Q as MemberPath<Fact<(A, M)>>>::Route as MemberRoute>::Shape as Shape>::Out<'a, V>;

/// Borrow a member's local data through the same checked route as an external
/// loan. The anchor is on the lend point's `route`; `None` means that it is
/// not live. The caller selects the fields in the member's actual storage row.
#[inline]
pub fn lend_members<'a, Q, A, M, V>(
    root: crate::call::RootMut<'a, Q>,
    route: &crate::structure::KeyRoute<crate::call::RootOf<Q>>,
    project: impl Fn(&'a mut M::Data) -> V + Copy,
) -> Option<MemberLoans<'a, Q, A, M, V>>
where
    Q: NodeAt<Fact<A>> + MemberPath<Fact<(A, M)>>,
    A: KindFor<PartsOf<Q>>,
    M: KindFor<PartsOf<Q>>,
    V: 'a,
{
    let (anchor, own) = <Q as NodeAt<Fact<A>>>::Route::descend_mut(root.into_parts(), route)?;
    Some(Q::members(anchor, BranchMatch::Below(own), |_, data| {
        project(data)
    }))
}
