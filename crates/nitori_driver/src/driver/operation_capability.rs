//! Capability handles whose data is borrowed only when they are used.

use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{
        __pack::{AnyIs, Desc, KindDesc},
        Composition, ContextOf, PartsOf, RootMut, RootOf,
    },
    capability::{Capability, Contribute, DispatchRun, EachRun},
    id::{False, Numbered},
    need::{EmptyPos, View},
    react::{
        NodeEnding, NodeStarted, Point, WithLendPoint,
        selection::{Filter, ReactionDeclarations},
    },
    structure::{KeyAddress, NodeKind, RouteInfo, route::Locate},
};

/// Assembles a capability from its named inputs when called.
pub struct ShortCapability<C>(PhantomData<fn() -> C>);

impl<C: Capability> ShortCapability<C> {
    /// The handle, with no pre-borrowed inputs.
    pub const HANDLE: Self = Self(PhantomData);

    /// Borrows the supplied inputs for the duration of the assembled capability.
    pub fn borrow<'a>(&self, inputs: View<'a, C::Needs, EmptyPos>) -> C::Object<'a, EmptyPos> {
        C::assemble(inputs)
    }
}

/// The declared branch of a contributed capability.
pub struct ShortContribution<F, C>(PhantomData<fn() -> (F, C)>);

impl<F, C: Contribute<F>> ShortContribution<F, C> {
    /// The handle, with no pre-borrowed inputs.
    pub const HANDLE: Self = Self(PhantomData);

    /// Runs the contribution from its short loan.
    pub fn dispatch<Alt, A, O>(&self, inputs: View<'_, C::Needs, EmptyPos>, item: Alt, arg: A) -> O
    where
        C: DispatchRun<F, Alt, A, O>,
    {
        C::dispatch_run(inputs, item, arg)
    }

    /// Runs this contribution once with the shared argument.
    pub fn each<A>(&self, inputs: View<'_, C::Needs, EmptyPos>, arg: &mut A)
    where
        C: EachRun<F, A>,
    {
        C::each_run(inputs, arg);
    }
}

type Route<Q, K> = (
    RootOf<Q>,
    <RootOf<Q> as Locate<K, super::operate::IlOf<Q, K>>>::Route,
);

/// Selects the kinds on a route whose reaction declarations are eligible.
#[doc(hidden)]
pub trait RouteScope<R> {
    /// The eligible kinds, in root-to-node order.
    type Kinds;
}
impl<R: RouteInfo<List0>> RouteScope<R> for WithLendPoint {
    type Kinds = R::Kinds;
}

/// The declarations visible on one route, before filtering by point.
#[doc(hidden)]
pub trait VisibleReactions<K: NodeKind, Scope>: Composition {
    /// In part order, and from the root down within each part.
    type Declarations;
}

impl<Q, K, Scope> VisibleReactions<K, Scope> for Q
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    RootOf<Q>: Locate<K, super::operate::IlOf<Q, K>>,
    Scope: RouteScope<Route<Q, K>>,
    PartsOf<Q>: ReactionDeclarations<Scope::Kinds, PartsOf<Q>>,
{
    type Declarations =
        <PartsOf<Q> as ReactionDeclarations<Scope::Kinds, PartsOf<Q>>>::Declarations;
}

/// The reaction declarations at one firing point, in order.
#[doc(hidden)]
pub trait ReactionOrder<K: NodeKind, P: Point, Scope, Rs> {}
impl<Q, K, P, Scope, Rs> ReactionOrder<K, P, Scope, Rs> for Q
where
    Q: VisibleReactions<K, Scope, Declarations: Filter<P, Out = Rs>>,
    K: NodeKind,
    P: Point,
{
}

/// Compile-time checks against one resolved list of visible declarations.
#[doc(hidden)]
pub struct ReactionChecks<K, Declarations>(PhantomData<fn() -> (K, Declarations)>);

/// Resolve a route once for all the points fired there by a composition.
#[doc(hidden)]
pub fn reaction_checks<Q, K, Declarations>() -> ReactionChecks<K, Declarations>
where
    K: NodeKind,
    Q: VisibleReactions<K, WithLendPoint, Declarations = Declarations>,
{
    ReactionChecks(PhantomData)
}

/// Every point of the list `Self` is in it once. A composition matches a
/// firing to its reactions by how their points are written, so two ways to
/// write a point must be two points.
#[doc(hidden)]
pub trait PointsOnce {}
/// The point `P` is none of the points `Self`.
#[doc(hidden)]
pub trait PointNotIn<P> {}
impl<P, L: AnyIs<P, Out: OtherPoint<P>>> PointNotIn<P> for L {}
/// Another point than `P`: [`False`] only.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the point `{P}` and a point spelled differently have the same number in one composition",
    label = "another spelling has the number of `{P}`",
    note = "a composition matches a firing to its reactions by the spelling of the point: spell one point the same way in every part and need, and derive `Numbered` for each point type"
)]
pub trait OtherPoint<P> {}
impl<P> OtherPoint<P> for False {}

macro_rules! points_once {
    (empty $empty:path) => {
        impl PointsOnce for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $head:ident) $(($point:ident $field:ident))*
    ) => {
        impl<$first: Numbered, $($point,)* $tail: FullList> PointsOnce
            for $krate::list::$shape<$first, $($point,)* $tail>
        where
            <Self as NonEmpty>::Tail: PointsOnce + PointNotIn<$first>,
        {}
    };
}
for_list_shapes!(points_once);

/// Checks that the points `Points` are all different.
#[doc(hidden)]
pub fn distinct_points<Points: PointsOnce>() {}

/// Checks that the point `P` is none of the points `Others`. Crates' macros
/// can write their own points alike with `$crate`; each of those is compared
/// with the points written otherwise, and not with the ones written alike,
/// which may be one point or several.
#[doc(hidden)]
pub fn distinct_from<P, Others: PointNotIn<P>>() {}

impl<K: NodeKind, Declarations> ReactionChecks<K, Declarations> {
    /// Check an immediate or deferred firing, in registration order.
    pub fn point<P: Point, Rs>(&self)
    where
        Declarations: Filter<P, Out = Rs>,
    {
    }

    /// A lifecycle point can share the list only with the same route scope.
    pub fn lifecycle<P: LifecyclePoint<K, Scope = WithLendPoint>, Rs>(&self)
    where
        Declarations: Filter<P, Out = Rs>,
    {
    }
}

/// Verifies the ordered reaction list selected by a firing.
#[doc(hidden)]
pub fn check_reaction_order<Q, K: NodeKind, P: Point, Scope, Rs>()
where
    Q: ReactionOrder<K, P, Scope, Rs>,
{
}

/// Verifies that a compiled firing covers every declared reaction, in order.
#[doc(hidden)]
pub fn check_reactions<Q, K: NodeKind, P: Point, Rs>()
where
    Q: ReactionOrder<K, P, WithLendPoint, Rs>,
{
}

/// Verifies a firing of the driver's lifecycle point against its eligible shares.
#[doc(hidden)]
pub fn check_lifecycle<Q, K: NodeKind, P: LifecyclePoint<K>, Rs>()
where
    Q: ReactionOrder<K, P, P::Scope, Rs>,
{
}

/// The scope of a driver-fired point.
#[doc(hidden)]
pub trait LifecyclePoint<K: NodeKind>: for<'a> Point<Payload<'a> = ()> {
    /// Which shares can react to this point.
    type Scope;
}
impl<K: NodeKind> LifecyclePoint<K> for NodeStarted<K>
where
    Self: for<'a> Point<Payload<'a> = ()>,
{
    type Scope = WithLendPoint;
}
impl<K: NodeKind> LifecyclePoint<K> for NodeEnding<K>
where
    Self: for<'a> Point<Payload<'a> = ()>,
{
    type Scope = WithLendPoint;
}

/// A lifecycle firing compiled from named fields.
#[doc(hidden)]
pub trait RunLifecycle<Q: Composition, K: NodeKind, P: LifecyclePoint<K>> {
    /// Runs the program at the selected address. Only a missing node gives `None`.
    fn run(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
    ) -> Option<()>;
}

impl<Q, K, P> RunLifecycle<Q, K, P> for ()
where
    Q: Composition + ReactionOrder<K, P, P::Scope, List0>,
    K: NodeKind,
    P: LifecyclePoint<K>,
{
    fn run(_: RootMut<'_, Q>, _: &KeyAddress<RootOf<Q>, K>, _: &mut ContextOf<Q>) -> Option<()> {
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::need::{Mut, Pos, Ref};

    struct Bump;
    impl Capability for Bump {
        type Needs = nitori_hetero::List![Mut<u32>, Ref<u32>];
        type Object<'a, P: Pos> = (&'a mut u32, &'a u32);

        fn assemble<'a, P: Pos>(inputs: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
            let nitori_hetero::list_pat![total, amount] = inputs;
            (total, amount)
        }
    }

    #[test]
    fn short_capability_releases_its_fields_before_the_next_phase() {
        let mut total = 10;
        {
            let (total, amount) =
                ShortCapability::<Bump>::HANDLE.borrow(nitori_hetero::list![&mut total, &3]);
            *total += *amount;
        }
        assert_eq!(total, 13);
    }
}
