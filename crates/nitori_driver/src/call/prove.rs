//! Verifies the declared programs and connects them to a kind's runtime slots.

use alloc::boxed::Box;
use core::{
    marker::PhantomData,
    pin::Pin,
    task::{self, Poll},
};

use nitori_call::LentCall;
use nitori_hetero::list::{
    FullList, List1, List2, List3, List4, List5, List6, List7, NonEmpty, for_list_shapes,
};

use super::{
    CallKind, Comp, Composition, ContextOf, Declared, KindOpsInternal, KindsOf, Lent, Loan,
    NoNeeds, PartsOf, PriorityOf, RootMut, RootNode, RootOf, RunsOn,
    host::CallHost,
    kinds::{KindsOnce, ListRest},
    lending::LendCall,
    pack::{CallList, CompList, DeclaredSlots, Desc, FkOf, IlOf, KindDesc, KindOps, SlotPoll},
};
use nitori_hetero::list::List0;

use crate::{
    capability::contribution::{ListedKnown, OwnListedOnce},
    component::{
        ArgsOf, Component, ComponentView, EndCause, Part, PartsNumbered,
        construction::{BuildRootShares, build_root},
    },
    driver::{
        BuildChild, BuildRoot, ChildOpsList, Core, Edit, FkPlace, HandlerAt, LifecyclePoint,
        RunLifecycle, checked_plan_result, missing_live_plan,
    },
    id::{NumberValue, Numbered, number_of},
    need::{EmptyPos, Need, Pos},
    react::{NodeEnding, NodeStarted},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{
        ChildrenOf, KeyAddress, KindFor, MoveError, Node, NodeIdent, NodeKind, OccupiedError,
        RouteInfo,
        route::{AddressOf, InKid, IsSelf, Locate},
    },
};

/// The count zero.
pub struct Z;
/// One more than `N`.
pub struct S<N>(PhantomData<fn() -> N>);

/// The most calls a kind of node has: the driver keeps a bit for each in
/// one word.
type MaxCalls = S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<S<Z>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>>;

/// A list with at most the budget `B` of items.
pub trait Fits<B> {}
macro_rules! fits_segment {
    (empty $empty:path) => {
        impl<Budget> Fits<Budget> for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($call:ident $field:ident))+
    ) => {
        impl<Budget, $($call,)+ $tail: FullList> Fits<S<Budget>> for $krate::list::$shape<$($call,)+ $tail>
        where
            <Self as NonEmpty>::Tail: Fits<Budget>,
        {}
    };
}
for_list_shapes!(fits_segment);

/// The calls `Self` of one kind of node are few enough for the driver.
#[diagnostic::on_unimplemented(
    message = "a kind of node has more than 64 calls",
    label = "the calls of the shares at one kind",
    note = "the driver keeps a bit for each call of a node in one word; split the calls between kinds, or join some of them into one call"
)]
pub trait FewCalls {}
impl<L: Fits<MaxCalls>> FewCalls for L {}

/// The route from the root of `Q` to the kind `K`.
type RouteOf<Q, K> = <RootOf<Q> as Locate<K, IlOf<Q, K>>>::Route;

/// The declared programs of one kind: its components `PO` and its
/// reaction points started
/// `IS` and ending `IE`, and of its children's kinds `PK`. The handler
/// and constructor programs select how their loans are provided.
#[allow(clippy::type_complexity)]
pub struct KindPositions<PO, IS, IE, PK, Handler, Build>(
    PhantomData<fn() -> (PO, IS, IE, PK, Handler, Build)>,
);

impl<Q, K, PO, IS, IE, PK, Handler, Build> KindOpsInternal<Q, Desc<K>>
    for KindPositions<PO, IS, IE, PK, Handler, Build>
where
    Q: Composition,
    K: KindFor<PartsOf<Q>>,
    Desc<K>: KindDesc<Q, Kind = K, Data = <K as KindFor<PartsOf<Q>>>::Data>,
    RootOf<Q>: Locate<K, IlOf<Q, K>>,
    (RootOf<Q>, RouteOf<Q, K>): AddressOf<FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>
        + FkPlace<PartsOf<Q>, FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>,
    K::Handler: HandleRequest<K, PriorityOf<Q>>,
{
    fn key_route(at: &FkOf<Q, K>) -> crate::structure::KeyRoute<RootOf<Q>> {
        <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at).into_route()
    }

    fn undelivered(request: NodeRequest<RootOf<Q>, K>, reason: UndeliveredReason) {
        <K::Handler as HandleRequest<K, PriorityOf<Q>>>::undelivered(request, reason);
    }

    fn insert_reserved(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        data: <K as KindFor<PartsOf<Q>>>::Data,
        ident: NodeIdent,
    ) -> Result<NodeIdent, <K as KindFor<PartsOf<Q>>>::Data> {
        let node = Node::<K, PartsOf<Q>>::with_ident(data, ident);
        <(RootOf<Q>, RouteOf<Q, K>) as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::insert(root, at, node)
            .map_err(|node| node.data)
    }
}

/// Lifecycle loans named at the declaration.
pub struct DeclaredLifecycle;

trait KindLifecycle<Q: Composition, K: NodeKind, Start, End>
where
    Desc<K>: KindDesc<Q>,
{
    fn started(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()>;
    fn ending(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()>;
}

impl<Q, K, IS, IE> KindLifecycle<Q, K, IS, IE> for DeclaredLifecycle
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    NodeStarted<K>: LifecyclePoint<K>,
    NodeEnding<K>: LifecyclePoint<K>,
    RootOf<Q>: Locate<K, IlOf<Q, K>>,
    (RootOf<Q>, RouteOf<Q, K>): AddressOf<FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>,
    IS: RunLifecycle<Q, K, NodeStarted<K>>,
    IE: RunLifecycle<Q, K, NodeEnding<K>>,
{
    fn started(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
        let address = <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at);
        let result = IS::run(root.view_root_mut(), &address, cx);
        checked_plan_result::<Q, K, IS, _>(root, &address, result, "node-start reaction")
    }

    fn ending(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
        let address = <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at);
        let result = IE::run(root.view_root_mut(), &address, cx);
        checked_plan_result::<Q, K, IE, _>(root, &address, result, "node-end reaction")
    }
}
/// The needs of the handler of `K` under `Q`.
type HandlerNeeds<Q, K> = <<K as NodeKind>::Handler as HandleRequest<K, PriorityOf<Q>>>::Needs;
type HandlerPosition<Q, K, Plan> = <Plan as LendCall<Q, K, HandlerNeeds<Q, K>>>::Position;

// ------------------------------------------------------------------ proving

/// Checks the composition-wide declarations shared by all kinds.
pub fn check_composition<Q: Composition>()
where
    KindsOf<Q>: KindsOnce,
    Q::Contributions: ListedKnown<PartsOf<Q>, Q::Contributions>,
    PartsOf<Q>: OwnListedOnce<PartsOf<Q>> + PartsNumbered,
{
}

/// Checks one kind whose call and lifecycle loans are declared by name.
#[allow(clippy::type_complexity)]
pub fn prove_declared_kind<Q, K, Start, End, IK, Handler, Components, Build>() -> PhantomData<
    KindPositions<
        Components,
        Start,
        End,
        <ChildrenOf<K> as ProveChildren<Q, IK>>::Out,
        Handler,
        Build,
    >,
>
where
    Q: Composition,
    K: KindFor<PartsOf<Q>>,
    Desc<K>: KindDesc<Q, Kind = K>,
    CallsOfDesc<Q, K>: FewCalls,
    DeclaredSlots: CallList<Q, Desc<K>, CallsOfDesc<Q, K>>,
    Components: CompList<Q, Desc<K>, CompsOfDesc<Q, K>>,
    IlOf<Q, K>: BuildAt<Q, K, Build>,
    K::Handler: HandleRequest<K, PriorityOf<Q>>
        + ProveHandler<Q, K, HandlerPosition<Q, K, Handler>, Handler>,
    Handler: LendCall<Q, K, HandlerNeeds<Q, K>>,
    ChildrenOf<K>: ProveChildren<Q, IK>,
{
    PhantomData
}

type CallsOfDesc<Q, K> = <Desc<K> as KindDesc<Q>>::Calls;
type CompsOfDesc<Q, K> = <Desc<K> as KindDesc<Q>>::Comps;
/// The handler `Self` of the kind `K` can be lent its needs at the
/// position `P` (inferred) at the nodes of `K` under `Q`.
#[diagnostic::on_unimplemented(
    message = "the handler `{Self}` cannot be lent its needs at the nodes of the kind `{K}` under `{Q}`",
    label = "the handler of a kind of the structure",
    note = "an edit handle lends the handler's `Needs` at the node the request is for: one of them is not on this structure, or two take the same component"
)]
pub trait ProveHandler<Q, K, P, Plan = Declared<NoNeeds>> {}
impl<Q, K, H, P, Plan> ProveHandler<Q, K, P, Plan> for H
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    H: HandleRequest<K, PriorityOf<Q>>,
    P: Pos,
    Plan: LendCall<Q, K, H::Needs, Position = P>,
{
}

/// The kinds of the children `Self` found among `Q`'s kinds, at the
/// positions `I` (inferred).
pub trait ProveChildren<Q, I> {
    /// Their positions.
    type Out;
}
type ComponentNeeds<Q, K, O, C> = <C as Component<O, PartsOf<Q>, K>>::Needs;

/// The named loan of a component's wake and end operations at a node kind.
#[doc(hidden)]
pub trait BindComponent<Q, K, O, C>
where
    Q: Composition,
    K: NodeKind,
    O: Part<PartsOf<Q>>,
    C: Component<O, PartsOf<Q>, K>,
{
    /// The position at which this declaration lends the component's inputs.
    type Position: Pos = EmptyPos;

    /// Borrows the component and its needs at the given address. Only a
    /// missing node gives `None`. A component that can run without one of
    /// its inputs represents its absence in the view.
    fn bind<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(ComponentView<'a, C, ComponentNeeds<Q, K, O, C>, Self::Position>) -> R,
    ) -> Option<R>;
}

/// A component projection generated from the composition's named fields.
#[doc(hidden)]
pub trait ComponentProjection<K: NodeKind, Marker, Owner, State: 'static>: Composition {
    /// The inputs declared alongside the component.
    type Needs: Need;
    /// The position at which this projection lends the component's inputs.
    type Position: Pos = EmptyPos;

    /// Selects the component and its inputs. Only a missing node gives `None`.
    fn project<'a>(
        source: crate::driver::Projection<'a, '_, Self, K>,
    ) -> Option<ComponentView<'a, State, Self::Needs, Self::Position>>;
}

impl<Q, K, O, C, Marker> BindComponent<Q, K, O, C> for Marker
where
    Q: ComponentProjection<K, Marker, O, C, Needs = ComponentNeeds<Q, K, O, C>>,
    K: NodeKind,
    O: Part<PartsOf<Q>>,
    C: Component<O, PartsOf<Q>, K>,
    Marker: crate::driver::GeneratedProjection,
{
    type Position = Q::Position;

    fn bind<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(ComponentView<'a, C, ComponentNeeds<Q, K, O, C>, Self::Position>) -> R,
    ) -> Option<R> {
        Q::project(crate::driver::Projection { root, at, context }).map(f)
    }
}

// ------------------------------------------------------------------ building

/// Building a new node of the kind `K` under `Q`, `Self` being the way
/// down to it and the plan coming from the kind table.
#[diagnostic::on_unimplemented(
    message = "the nodes of the kind `{K}` cannot be built under `{Q}`",
    note = "every constructor of a new node is lent its `BuildNeeds` from the nodes above it, and the root's constructors have none"
)]
pub trait BuildAt<Q: Composition, K: KindFor<PartsOf<Q>>, Plan> {
    /// What a new node is built at.
    type At;
    /// The shares of a new node at `at`. Only a missing parent gives `None`.
    fn build(
        root: &mut RootNode<Q>,
        at: &Self::At,
        start: &mut K::Start,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<<K as KindFor<PartsOf<Q>>>::Data>;
}
/// The positions of the root's build: none, since nothing is above it.
pub struct RootBuild;

impl<Q: Composition> BuildRoot<Q> for RootBuild
where
    PartsOf<Q>:
        BuildRootShares<RootOf<Q>, PartsOf<Q>, Data = <RootOf<Q> as KindFor<PartsOf<Q>>>::Data>,
{
    fn construct(
        start: &mut <RootOf<Q> as NodeKind>::Start,
        args: &ArgsOf<PartsOf<Q>>,
    ) -> <RootOf<Q> as KindFor<PartsOf<Q>>>::Data {
        build_root::<RootOf<Q>, PartsOf<Q>>(start, args)
    }
}

impl<Q, Plan> BuildAt<Q, RootOf<Q>, Declared<Plan>> for IsSelf
where
    Q: Composition,
    Plan: BuildRoot<Q>,
{
    type At = ();

    fn build(
        _: &mut RootNode<Q>,
        _: &(),
        start: &mut <RootOf<Q> as NodeKind>::Start,
        args: &ArgsOf<PartsOf<Q>>,
        _: &mut ContextOf<Q>,
    ) -> Option<<RootOf<Q> as KindFor<PartsOf<Q>>>::Data> {
        Some(Plan::construct(start, args))
    }
}
type ChildBuildRoute<Q, K, I> = (RootOf<Q>, <RootOf<Q> as Locate<K, InKid<I>>>::Route);
type ChildBuildKey<Q, K, I> = <ChildBuildRoute<Q, K, I> as RouteInfo<List0>>::Key;

impl<Q, K, I, Plan> BuildAt<Q, K, Declared<Plan>> for InKid<I>
where
    Q: Composition,
    K: KindFor<PartsOf<Q>>,
    RootOf<Q>: Locate<K, InKid<I>>,
    ChildBuildRoute<Q, K, I>: RouteInfo<List0>
        + AddressOf<ChildBuildKey<Q, K, I>, Kind0 = RootOf<Q>, Target = K>
        + FkPlace<PartsOf<Q>, ChildBuildKey<Q, K, I>, Kind0 = RootOf<Q>, Target = K>,
    Plan: BuildChild<Q, K>,
{
    type At = ChildBuildKey<Q, K, I>;

    fn build(
        root: &mut RootNode<Q>,
        at: &Self::At,
        start: &mut K::Start,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<K::Data> {
        let address = <ChildBuildRoute<Q, K, I> as AddressOf<_>>::address(at);
        let data = Plan::construct(root.view_root_mut(), &address, start, args, cx);
        if data.is_none()
            && <ChildBuildRoute<Q, K, I> as FkPlace<PartsOf<Q>, _>>::vacant(root, at).is_some()
        {
            missing_live_plan::<K, Plan>("child build");
        }
        data
    }
}

// ------------------------------------------------------------------ what was proved, used

impl<Q, K, PO, IS, IE, PK, Handler, Build> KindOps<Q, Desc<K>>
    for KindPositions<PO, IS, IE, PK, Handler, Build>
where
    Q: Composition,
    K: KindFor<PartsOf<Q>>,
    Desc<K>: KindDesc<Q, Kind = K, Data = <K as KindFor<PartsOf<Q>>>::Data>,
    DeclaredSlots: CallList<Q, Desc<K>, CallsOfDesc<Q, K>>,
    PO: CompList<Q, Desc<K>, CompsOfDesc<Q, K>>,
    IlOf<Q, K>: BuildAt<Q, K, Build, At = <Desc<K> as KindDesc<Q>>::NewAt>,
    DeclaredLifecycle: KindLifecycle<Q, K, IS, IE>,
    RootOf<Q>: Locate<K, IlOf<Q, K>>,
    (RootOf<Q>, RouteOf<Q, K>): FkPlace<PartsOf<Q>, FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>
        + AddressOf<FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>,
    K::Handler: HandleRequest<K, PriorityOf<Q>>,
    Handler: LendCall<Q, K, HandlerNeeds<Q, K>>,
    PK: ChildOpsList<Q, FkOf<Q, K>, ChildrenOf<K>>,
{
    type Calls = DeclaredSlots;
    type Comps = PO;
    type Children = PK;
    #[allow(private_interfaces)]
    fn handle(core: &mut Core<Q>, number: u32, fk: FkOf<Q, K>, request: K::Request) {
        let edit = Edit::<K, HandlerAt<Q, K, Self, HandlerPosition<Q, K, Handler>, Handler>>::new(
            core, number, fk,
        );
        <K::Handler as HandleRequest<K, PriorityOf<Q>>>::handle(edit, request);
    }
    fn ident(root: &RootNode<Q>, at: &FkOf<Q, K>) -> Option<NodeIdent> {
        <(RootOf<Q>, RouteOf<Q, K>) as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::ident(root, at)
    }
    fn transplant(
        root: &mut RootNode<Q>,
        from: &FkOf<Q, K>,
        to: &FkOf<Q, K>,
    ) -> Result<NodeIdent, MoveError> {
        type Place<Q, K> = (RootOf<Q>, RouteOf<Q, K>);
        match <Place<Q, K> as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::vacant(root, to) {
            None => return Err(MoveError::NoDestination),
            Some(false) => {
                return Err(MoveError::Occupied {
                    source: OccupiedError,
                });
            }
            Some(true) => {}
        }
        let node = <Place<Q, K> as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::remove(root, from)
            .ok_or(MoveError::NoSource)?;
        match <Place<Q, K> as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::insert(root, to, node) {
            Ok(parent) => Ok(parent),
            Err(node) => {
                // Invariant: the new parent was there and kept nothing
                // under the key just above, and taking the node out of
                // another parent changed neither; it goes back anyway.
                let _ = <Place<Q, K> as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::insert(root, from, node);
                Err(MoveError::NoDestination)
            }
        }
    }
    fn build_at(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        start: &mut K::Start,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<<K as KindFor<PartsOf<Q>>>::Data> {
        let at = <Desc<K> as KindDesc<Q>>::new_at(at);
        <IlOf<Q, K> as BuildAt<Q, K, Build>>::build(root, &at, start, args, cx)
    }
    fn vacant(root: &RootNode<Q>, at: &FkOf<Q, K>) -> Option<bool> {
        <(RootOf<Q>, RouteOf<Q, K>) as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::vacant(root, at)
    }
    fn insert(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        data: <K as KindFor<PartsOf<Q>>>::Data,
        number: u32,
    ) -> Result<(NodeIdent, NodeIdent), <K as KindFor<PartsOf<Q>>>::Data> {
        let Ok(mut ident) = NodeIdent::fresh() else {
            return Err(data);
        };
        ident.number = number;
        Self::insert_reserved(root, at, data, ident).map(|parent| (ident, parent))
    }
    fn remove(root: &mut RootNode<Q>, at: &FkOf<Q, K>) -> bool {
        <(RootOf<Q>, RouteOf<Q, K>) as FkPlace<PartsOf<Q>, FkOf<Q, K>>>::remove(root, at).is_some()
    }
    fn build(
        root: &mut RootNode<Q>,
        at: &<Desc<K> as KindDesc<Q>>::NewAt,
        start: &mut K::Start,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<<K as KindFor<PartsOf<Q>>>::Data> {
        <IlOf<Q, K> as BuildAt<Q, K, Build>>::build(root, at, start, args, cx)
    }
    fn started(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
        DeclaredLifecycle::started(root, at, cx)
    }
    fn ending(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
        DeclaredLifecycle::ending(root, at, cx)
    }
}

type CallPosition<Q, K, C> =
    <<C as CallKind<Q, K>>::Plan as LendCall<Q, K, <C as CallKind<Q, K>>::Needs>>::Position;
type RunningCall<Q, K, C> =
    LentCall<Lent<Q, K, C, CallPosition<Q, K, C>>, <C as CallKind<Q, K>>::Op>;
type PinnedCall<Q, K, C> = Option<Pin<Box<RunningCall<Q, K, C>>>>;

fn poll_declared_call<Q, K, C>(
    root: &mut RootNode<Q>,
    at: &FkOf<Q, K>,
    context: &mut ContextOf<Q>,
    call: Pin<&mut RunningCall<Q, K, C>>,
    host: &mut CallHost<PriorityOf<Q>>,
    wake: &mut task::Context<'_>,
) -> Option<Poll<()>>
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    C: CallKind<Q, K>,
    C::Plan: LendCall<Q, K, C::Needs>,
    C::Op: RunsOn<Lent<Q, K, C, CallPosition<Q, K, C>>> + 'static,
{
    // The host is restored after the poll. It borrows nothing from the view.
    let lent = host.clone();
    let (polled, lent) =
        <C::Plan as LendCall<Q, K, C::Needs>>::lend(root, at, context, move |view| {
            let mut loan = Loan::<Q, K, C, CallPosition<Q, K, C>> { view, host: lent };
            let polled = call.poll_return_with_views(Pin::new(&mut loan), wake);
            (polled, loan.host)
        })?;
    *host = lent;
    Some(polled)
}

fn poll_declared_slot<Q, K, C>(
    root: &mut RootNode<Q>,
    at: &FkOf<Q, K>,
    context: &mut ContextOf<Q>,
    slot: &mut PinnedCall<Q, K, C>,
    host: &mut CallHost<PriorityOf<Q>>,
    wake: &mut task::Context<'_>,
) -> SlotPoll
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    C: CallKind<Q, K>,
    C::Plan: LendCall<Q, K, C::Needs>,
    C::Op: RunsOn<Lent<Q, K, C, CallPosition<Q, K, C>>> + 'static,
{
    let Some(call) = slot.as_mut() else {
        return SlotPoll::NoCall;
    };
    match poll_declared_call::<Q, K, C>(root, at, context, call.as_mut(), host, wake) {
        None => SlotPoll::NotThere,
        Some(Poll::Ready(())) => {
            *slot = None;
            SlotPoll::Returned
        }
        Some(Poll::Pending) => SlotPoll::Pending,
    }
}

macro_rules! calls_segment {
    ($list:ident, $width:literal; ($first:ident $first_slot:ident $zero:literal)
        $(, ($call:ident $slot:ident $index:literal))*
    ) => {
        impl<Q, K, $first, $($call,)* Rest> CallList<Q, Desc<K>, $list<$first, $($call,)* Rest>>
            for DeclaredSlots
        where
            Q: Composition,
            K: NodeKind,
            Desc<K>: KindDesc<Q, Kind = K>,
            $list<$first, $($call,)* Rest>: ListRest,
            $first: CallKind<Q, K>,
            $first::Plan: LendCall<Q, K, $first::Needs>,
            $first::Op: RunsOn<Lent<Q, K, $first, CallPosition<Q, K, $first>>> + 'static,
            $(
                $call: CallKind<Q, K>,
                $call::Plan: LendCall<Q, K, $call::Needs>,
                $call::Op: RunsOn<Lent<Q, K, $call, CallPosition<Q, K, $call>>> + 'static,
            )*
            Rest: FullList + ListRest,
            Self: CallList<Q, Desc<K>, Rest, Slots: FullList> +
                CallList<Q, Desc<K>, <$list<$first, $($call,)* Rest> as ListRest>::Rest>,
        {
            type HeadRunning = RunningCall<Q, K, $first>;
            type Tail = Self;
            type Slots = $list<
                PinnedCall<Q, K, $first>,
                $(PinnedCall<Q, K, $call>,)*
                <Self as CallList<Q, Desc<K>, Rest>>::Slots,
            >;
            const COUNT: u32 = <Self as CallList<Q, Desc<K>, Rest>>::COUNT + $width;

            fn start_head(start: &mut K::Start) -> Self::HeadRunning {
                LentCall::new($first::start(start))
            }

            fn poll_head(
                root: &mut RootNode<Q>,
                at: &FkOf<Q, K>,
                context: &mut ContextOf<Q>,
                call: Pin<&mut Self::HeadRunning>,
                host: &mut CallHost<PriorityOf<Q>>,
                wake: &mut task::Context<'_>,
            ) -> Option<Poll<()>> {
                poll_declared_call::<Q, K, $first>(root, at, context, call, host, wake)
            }

            fn start_slots(start: &mut K::Start) -> Self::Slots {
                $list(
                    Some(Box::pin(LentCall::new($first::start(start)))),
                    $(Some(Box::pin(LentCall::new($call::start(start)))),)*
                    <Self as CallList<Q, Desc<K>, Rest>>::start_slots(start),
                )
            }

            fn poll_slot(
                root: &mut RootNode<Q>,
                at: &FkOf<Q, K>,
                context: &mut ContextOf<Q>,
                slots: &mut Self::Slots,
                index: u32,
                host: &mut CallHost<PriorityOf<Q>>,
                wake: &mut task::Context<'_>,
            ) -> SlotPoll {
                let $list($first_slot, $($slot,)* tail) = slots;
                match index {
                    $zero => poll_declared_slot::<Q, K, $first>(root, at, context, $first_slot, host, wake),
                    $($index => poll_declared_slot::<Q, K, $call>(root, at, context, $slot, host, wake),)*
                    other => <Self as CallList<Q, Desc<K>, Rest>>::poll_slot(
                        root, at, context, tail, other - $width, host, wake,
                    ),
                }
            }
        }
    };
}

calls_segment!(List1, 1; (A a 0));
calls_segment!(List2, 2; (A a 0), (B b 1));
calls_segment!(List3, 3; (A a 0), (B b 1), (C c 2));
calls_segment!(List4, 4; (A a 0), (B b 1), (C c 2), (D d 3));
calls_segment!(List5, 5; (A a 0), (B b 1), (C c 2), (D d 3), (E e 4));
calls_segment!(List6, 6; (A a 0), (B b 1), (C c 2), (D d 3), (E e 4), (F f 5));
calls_segment!(List7, 7; (A a 0), (B b 1), (C c 2), (D d 3), (E e 4), (F f 5), (G g 6));

trait ComponentPlan<Q: Composition, K: NodeKind, O, C>
where
    Desc<K>: KindDesc<Q>,
{
    fn wake(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()>;
    fn end(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        cx: &mut ContextOf<Q>,
        cause: EndCause<'_, K::EndReason>,
    ) -> Option<()>;
}

impl<Q, K, O, C, Marker> ComponentPlan<Q, K, O, C> for Marker
where
    Q: Composition,
    K: NodeKind,
    Desc<K>: KindDesc<Q, Kind = K>,
    RootOf<Q>: Locate<K, IlOf<Q, K>>,
    (RootOf<Q>, RouteOf<Q, K>): AddressOf<FkOf<Q, K>, Kind0 = RootOf<Q>, Target = K>,
    O: Part<PartsOf<Q>>,
    C: Component<O, PartsOf<Q>, K>,
    Marker: BindComponent<Q, K, O, C>,
{
    fn wake(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
        let address = <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at);
        let result = Marker::bind(
            root.view_root_mut(),
            &address,
            cx,
            C::wake::<Marker::Position>,
        );
        checked_plan_result::<Q, K, Marker, _>(root, &address, result, "component wake")
    }

    fn end(
        root: &mut RootNode<Q>,
        at: &FkOf<Q, K>,
        cx: &mut ContextOf<Q>,
        cause: EndCause<'_, K::EndReason>,
    ) -> Option<()> {
        let address = <(RootOf<Q>, RouteOf<Q, K>) as AddressOf<_>>::address(at);
        let result = Marker::bind(root.view_root_mut(), &address, cx, |view| {
            C::end::<Marker::Position>(view, cause)
        });
        checked_plan_result::<Q, K, Marker, _>(root, &address, result, "component end")
    }
}

macro_rules! component_segment {
    ($list:ident; ($first_owner:ident $first_comp:ident $first_plan:ident)
        $(, ($owner:ident $component:ident $plan:ident))*
    ) => {
        impl<Q, K, $first_owner, $first_comp, $first_plan, $($owner, $component, $plan,)*
            Components, Plans, RemainingKinds, RemainingPlans>
            CompList<Q, Desc<K>, $list<Comp<$first_owner, $first_comp>, $(Comp<$owner, $component>,)* Components>>
            for $list<$first_plan, $($plan,)* Plans>
        where
            Q: Composition,
            K: NodeKind,
            Desc<K>: KindDesc<Q, Kind = K>,
            $first_comp: Numbered<Number: NumberValue>,
            $first_plan: ComponentPlan<Q, K, $first_owner, $first_comp>,
            $(
                $component: Numbered<Number: NumberValue>,
                $plan: ComponentPlan<Q, K, $owner, $component>,
            )*
            Components: FullList + ListRest,
            $list<Comp<$first_owner, $first_comp>, $(Comp<$owner, $component>,)* Components>:
                ListRest<Rest = RemainingKinds, SegmentRest = Components>,
            Self: NonEmpty<Tail = RemainingPlans>,
            RemainingKinds: ListRest,
            RemainingPlans: CompList<Q, Desc<K>, RemainingKinds>,
            Plans: FullList + CompList<Q, Desc<K>, Components>,
        {
            type Tail = RemainingPlans;
            type SegmentTail = Plans;

            fn wake_head(root: &mut RootNode<Q>, at: &FkOf<Q, K>, cx: &mut ContextOf<Q>) -> Option<()> {
                $first_plan::wake(root, at, cx)
            }

            fn end_head(
                root: &mut RootNode<Q>,
                at: &FkOf<Q, K>,
                cx: &mut ContextOf<Q>,
                cause: EndCause<'_, K::EndReason>,
            ) -> Option<()> {
                $first_plan::end(root, at, cx, cause)
            }

            fn wake_number(
                root: &mut RootNode<Q>,
                at: &FkOf<Q, K>,
                cx: &mut ContextOf<Q>,
                number: u64,
            ) -> Option<Option<()>> {
                if number_of::<$first_comp>() == number {
                    return Some($first_plan::wake(root, at, cx));
                }
                $(
                    if number_of::<$component>() == number {
                        return Some($plan::wake(root, at, cx));
                    }
                )*
                Plans::wake_number(root, at, cx, number)
            }

            fn end_all(
                root: &mut RootNode<Q>,
                at: &FkOf<Q, K>,
                cx: &mut ContextOf<Q>,
                cause: EndCause<'_, K::EndReason>,
            ) {
                let _ = $first_plan::end(root, at, cx, cause);
                $(let _ = $plan::end(root, at, cx, cause);)*
                Plans::end_all(root, at, cx, cause);
            }
        }
    };
}

component_segment!(List1; (Oa A Pa));
component_segment!(List2; (Oa A Pa), (Ob B Pb));
component_segment!(List3; (Oa A Pa), (Ob B Pb), (Oc C Pc));
component_segment!(List4; (Oa A Pa), (Ob B Pb), (Oc C Pc), (Od D Pd));
component_segment!(List5; (Oa A Pa), (Ob B Pb), (Oc C Pc), (Od D Pd), (Oe E Pe));
component_segment!(List6; (Oa A Pa), (Ob B Pb), (Oc C Pc), (Od D Pd), (Oe E Pe), (Of F Pf));
component_segment!(List7; (Oa A Pa), (Ob B Pb), (Oc C Pc), (Od D Pd), (Oe E Pe), (Of F Pf), (Og G Pg));
