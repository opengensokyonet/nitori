//! Capability handles whose data is borrowed only when they are used.

use core::marker::PhantomData;

use nitori_hetero::list::List0;

use crate::{
    call::{
        __pack::{Desc, KindDesc},
        Composition, ContextOf, PartsOf, RootMut, RootOf,
    },
    capability::{Capability, Contribute, DispatchRun, EachRun},
    need::{EmptyPos, Need, Pos, View},
    react::{
        AboveLendPoint, NodeEnding, NodeStarted, Point, WithLendPoint,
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
impl<R: RouteInfo<List0>> RouteScope<R> for AboveLendPoint {
    type Kinds = R::Ancestors;
}

/// The reaction declarations at one firing point, in order.
#[doc(hidden)]
pub trait ReactionOrder<K: NodeKind, P: Point, Scope, Rs> {}
impl<Q, K, P, Scope, Rs> ReactionOrder<K, P, Scope, Rs> for Q
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    P: Point,
    RootOf<Q>: Locate<K, super::operate::IlOf<Q, K>>,
    Scope: RouteScope<Route<Q, K>>,
    PartsOf<Q>: ReactionDeclarations<Scope::Kinds, PartsOf<Q>, Declarations: Filter<P, Out = Rs>>,
{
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
    type Scope = AboveLendPoint;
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

/// The reaction point selected by a scoped runner.
#[doc(hidden)]
pub trait FiresReaction {
    /// The point this runner fires.
    type Point: Point;
}

/// Checks the point of a runner supplied at a composition.
#[doc(hidden)]
pub const fn check_reaction_point<P: Point, R: FiresReaction<Point = P>>() {}

/// The reactions selected by the composition for one firing point.
#[doc(hidden)]
pub trait ReactionPlan {
    /// The point fired by these reactions.
    type Point: Point;
    /// The union of the reactions' short loans.
    type Loan<'a>;
    /// Runs the reactions in declaration order.
    fn run(loan: &mut Self::Loan<'_>, payload: <Self::Point as Point>::Payload<'_>);
}

/// Fires the reactions using only the inputs required by their plan.
pub struct ShortReaction<R>(PhantomData<fn() -> R>);

impl<R: ReactionPlan> ShortReaction<R> {
    /// The handle, with no pre-borrowed inputs.
    pub const HANDLE: Self = Self(PhantomData);

    /// Runs each reaction with a short borrow of the supplied fields.
    pub fn fire(&self, mut loan: R::Loan<'_>, payload: <R::Point as Point>::Payload<'_>) {
        R::run(&mut loan, payload);
    }
}

/// The need for a generated reaction program at a declared borrow point.
pub struct PreparedReaction<R>(PhantomData<fn() -> R>);

impl<R: ReactionPlan + 'static> Need for PreparedReaction<R> {
    type View<'a, P: Pos> = ReactionLoan<'a, R>;
}

/// The declared fields held across one or more firings of a reaction point.
pub struct ReactionLoan<'a, R: ReactionPlan> {
    loan: R::Loan<'a>,
}

impl<'a, R: ReactionPlan> ReactionLoan<'a, R> {
    /// Holds the named fields until the operation completes.
    pub fn from_fields(loan: R::Loan<'a>) -> Self {
        Self { loan }
    }

    /// Runs the reactions in order, reborrowing each one's fields.
    pub fn fire(&mut self, payload: <R::Point as Point>::Payload<'_>) {
        R::run(&mut self.loan, payload);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::need::{Mut, Ref};

    struct Bump;
    impl Capability for Bump {
        type Needs = nitori_hetero::List![Mut<u32>, Ref<u32>];
        type Object<'a, P: Pos> = (&'a mut u32, &'a u32);

        fn assemble<'a, P: Pos>(inputs: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
            let nitori_hetero::list_pat![total, amount] = inputs;
            (total, amount)
        }
    }

    struct CounterView<'a> {
        total: &'a mut u32,
        amount: &'a u32,
    }

    crate::driver::compile_loans! {
        CounterLoan [CounterView<'a>] {
            bump BumpFields { mut total: u32, ref amount: u32 }
            read ReadFields { ref total: u32 }
        }
    }

    #[test]
    fn short_capability_releases_its_fields_before_the_next_phase() {
        let mut total = 10;
        let mut loan = CounterLoan::from_view(CounterView {
            total: &mut total,
            amount: &3,
        });
        {
            let BumpFields { total, amount, .. } = loan.bump();
            let (total, amount) =
                ShortCapability::<Bump>::HANDLE.borrow(nitori_hetero::list![total, amount]);
            *total += *amount;
        }
        assert_eq!(*loan.read().total, 13);
    }
}
