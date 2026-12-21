//! Walking the pack by position, for the tests: each entry names the
//! kind (and call or component) it works on by the types alone.

use core::{
    pin::Pin,
    task::{self, Poll},
};

use nitori_hetero::{
    list::{FullList, List, Lookup, for_list_shapes},
    position::{In, Next},
};

use super::{
    Composition, ContextOf, KindsOf, PartsOf, PriorityOf, RootNode,
    host::CallHost,
    index::{IxDesc, IxOps, PackIndex},
    kinds::ListRest,
    pack::{CallList, CompList, EndReasonOf, KindDesc, KindOps, StartOf},
};
use crate::component::{ArgsOf, EndCause};

/// The calls `Self` from the position `J` of the calls `Cs` on.
pub(crate) trait NthCall<Q: Composition, D: KindDesc<Q>, Cs: ListRest, J> {
    /// The kinds of the calls from that position on.
    type Cs: ListRest;
    /// What was proved of them.
    type Pos: CallList<Q, D, Self::Cs>;
}
impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CallList<Q, D, Cs>> NthCall<Q, D, Cs, In<0>>
    for P
{
    type Cs = Cs;
    type Pos = P;
}

macro_rules! call_offset {
    ($index:literal, $previous:literal) => {
        impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CallList<Q, D, Cs>>
            NthCall<Q, D, Cs, In<$index>> for P
        where
            P::Tail: NthCall<Q, D, Cs::Rest, In<$previous>>,
        {
            type Cs = <P::Tail as NthCall<Q, D, Cs::Rest, In<$previous>>>::Cs;
            type Pos = <P::Tail as NthCall<Q, D, Cs::Rest, In<$previous>>>::Pos;
        }
    };
}
call_offset!(1, 0);
call_offset!(2, 1);
call_offset!(3, 2);
call_offset!(4, 3);
call_offset!(5, 4);
call_offset!(6, 5);

impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CallList<Q, D, Cs>, I>
    NthCall<Q, D, Cs, Next<I>> for P
where
    P: NthCall<Q, D, Cs::SegmentRest, I>,
{
    type Cs = <P as NthCall<Q, D, Cs::SegmentRest, I>>::Cs;
    type Pos = <P as NthCall<Q, D, Cs::SegmentRest, I>>::Pos;
}

/// The components `Self` from the position `J` of the components `Cs`
/// on.
pub(crate) trait NthComp<Q: Composition, D: KindDesc<Q>, Cs: ListRest, J> {
    /// The components from that position on.
    type Cs: ListRest;
    /// What was proved of them.
    type Pos: CompList<Q, D, Self::Cs>;
}
impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CompList<Q, D, Cs>> NthComp<Q, D, Cs, In<0>>
    for P
{
    type Cs = Cs;
    type Pos = P;
}

macro_rules! component_offset {
    ($index:literal, $previous:literal) => {
        impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CompList<Q, D, Cs>>
            NthComp<Q, D, Cs, In<$index>> for P
        where
            P::Tail: NthComp<Q, D, Cs::Rest, In<$previous>>,
        {
            type Cs = <P::Tail as NthComp<Q, D, Cs::Rest, In<$previous>>>::Cs;
            type Pos = <P::Tail as NthComp<Q, D, Cs::Rest, In<$previous>>>::Pos;
        }
    };
}
component_offset!(1, 0);
component_offset!(2, 1);
component_offset!(3, 2);
component_offset!(4, 3);
component_offset!(5, 4);
component_offset!(6, 5);

impl<Q: Composition, D: KindDesc<Q>, Cs: ListRest, P: CompList<Q, D, Cs>, I>
    NthComp<Q, D, Cs, Next<I>> for P
where
    P::SegmentTail: NthComp<Q, D, Cs::SegmentRest, I>,
{
    type Cs = <P::SegmentTail as NthComp<Q, D, Cs::SegmentRest, I>>::Cs;
    type Pos = <P::SegmentTail as NthComp<Q, D, Cs::SegmentRest, I>>::Pos;
}

/// Every call `Cs` of a new node of the kind `D` started, in order.
pub(crate) trait StartCalls<Q: Composition, D: KindDesc<Q>, Cs: ListRest>:
    CallList<Q, D, Cs>
{
    /// A list of the calls as they run.
    type Running: List;
    /// Start them all from what is left of the start, in order.
    fn start_all(start: &mut StartOf<Q, D>) -> Self::Running;
}

macro_rules! start_calls_segment {
    (empty $empty:path) => {
        impl<Q: Composition, Descriptor: KindDesc<Q>, P: CallList<Q, Descriptor, $empty>>
            StartCalls<Q, Descriptor, $empty> for P
        {
            type Running = $empty;
            fn start_all(_: &mut StartOf<Q, Descriptor>) -> $empty {
                $empty
            }
        }
    };
    (segment $krate:ident::list::$shape:ident; $rest:ident $tail:ident;
        $(($call:ident $field:ident))+
    ) => {
        impl<Q: Composition, Descriptor: KindDesc<Q>, P, $($call,)+ $rest: FullList>
            StartCalls<Q, Descriptor, $krate::list::$shape<$($call,)+ $rest>> for P
        where
            $krate::list::$shape<$($call,)+ $rest>: ListRest,
            P: CallList<Q, Descriptor, $krate::list::$shape<$($call,)+ $rest>>,
            P::Tail: StartCalls<Q, Descriptor, <$krate::list::$shape<$($call,)+ $rest> as ListRest>::Rest>,
        {
            type Running = <<P::Tail as StartCalls<
                Q, Descriptor, <$krate::list::$shape<$($call,)+ $rest> as ListRest>::Rest,
            >>::Running as List>::Prepended<P::HeadRunning>;

            fn start_all(start: &mut StartOf<Q, Descriptor>) -> Self::Running {
                let head = P::start_head(start);
                <P::Tail as StartCalls<Q, Descriptor, _>>::start_all(start).prepend(head)
            }
        }
    };
}
for_list_shapes!(start_calls_segment);

// ------------------------------------------------------------------ the entries

/// What `Q` proved of the kind at the position `I` of its structure.
pub(crate) type KindPosAt<Q, I> = IxOps<Q, I>;
/// The kind at the position `I` of `Q`'s structure.
pub(crate) type DescAt<Q, I> = IxDesc<Q, I>;
/// The full key of the nodes of the kind at `I`.
pub(crate) type FkAt<Q, I> = <DescAt<Q, I> as KindDesc<Q>>::Fk;
/// What the kind at `I` starts from.
pub(crate) type StartAt<Q, I> = StartOf<Q, DescAt<Q, I>>;
/// The kinds of the calls of the kind at `I`.
pub(crate) type CallKindsAt<Q, I> = <DescAt<Q, I> as KindDesc<Q>>::Calls;
/// The components of the kind at `I`.
pub(crate) type CompKindsAt<Q, I> = <DescAt<Q, I> as KindDesc<Q>>::Comps;
/// What `Q` proved of the calls of the kind at `I`.
pub(crate) type CallsAt<Q, I> = <KindPosAt<Q, I> as KindOps<Q, DescAt<Q, I>>>::Calls;
/// What `Q` proved of the components of the kind at `I`.
pub(crate) type CompsAt<Q, I> = <KindPosAt<Q, I> as KindOps<Q, DescAt<Q, I>>>::Comps;
/// The calls of a new node of the kind at `I` as they run, a canonical list.
pub(crate) type RunningCalls<Q, I> =
    <CallsAt<Q, I> as StartCalls<Q, DescAt<Q, I>, CallKindsAt<Q, I>>>::Running;
/// What `Q` proved of the calls of the kind at `I` from the position `J`
/// on.
pub(crate) type CallPosAt<Q, I, J> =
    <CallsAt<Q, I> as NthCall<Q, DescAt<Q, I>, CallKindsAt<Q, I>, J>>::Pos;
/// The kinds of the calls of the kind at `I` from the position `J` on.
pub(crate) type CallKindsFrom<Q, I, J> =
    <CallsAt<Q, I> as NthCall<Q, DescAt<Q, I>, CallKindsAt<Q, I>, J>>::Cs;
/// The call at the position `J` of the kind at `I` as it runs.
pub(crate) type RunningAt<Q, I, J> =
    <CallPosAt<Q, I, J> as CallList<Q, DescAt<Q, I>, CallKindsFrom<Q, I, J>>>::HeadRunning;
type CompPosAt<Q, I, J> = <CompsAt<Q, I> as NthComp<Q, DescAt<Q, I>, CompKindsAt<Q, I>, J>>::Pos;
type CompKindsFrom<Q, I, J> = <CompsAt<Q, I> as NthComp<Q, DescAt<Q, I>, CompKindsAt<Q, I>, J>>::Cs;

/// Start every call of a new node of the kind `K` (at `I`, inferred),
/// in the order of the parts, then of each part's calls, from what its
/// components left of its start.
pub(crate) fn start_calls<Q, K, I>(start: &mut StartAt<Q, I>) -> RunningCalls<Q, I>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
    CallsAt<Q, I>: StartCalls<Q, DescAt<Q, I>, CallKindsAt<Q, I>>,
{
    <CallsAt<Q, I> as StartCalls<Q, DescAt<Q, I>, CallKindsAt<Q, I>>>::start_all(start)
}

/// Lend the call of the kind `C` (at `J`, inferred) its needs at the node
/// of the kind `K` (at `I`, inferred) at `at`, and poll it with the composition service and
/// `wcx`: `Ready` when it returned, and the driver drops it. `None` when
/// the node is not in the tree.
pub(crate) fn poll_call<Q, K, C, I, J>(
    root: &mut RootNode<Q>,
    at: &FkAt<Q, I>,
    cx: &mut ContextOf<Q>,
    call: Pin<&mut RunningAt<Q, I, J>>,
    host: &mut CallHost<PriorityOf<Q>>,
    wcx: &mut task::Context<'_>,
) -> Option<Poll<()>>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
    CallKindsAt<Q, I>: Lookup<C, J>,
    CallsAt<Q, I>: NthCall<Q, DescAt<Q, I>, CallKindsAt<Q, I>, J>,
{
    <CallPosAt<Q, I, J> as CallList<Q, DescAt<Q, I>, CallKindsFrom<Q, I, J>>>::poll_head(
        root, at, cx, call, host, wcx,
    )
}

/// Wake the component `C` of the part `O` (at `J`, inferred) at the node
/// of the kind `K` (at `I`, inferred) at `at`; `None` when the node is
/// not in the tree.
pub(crate) fn wake<Q, K, O, C, I, J>(
    root: &mut RootNode<Q>,
    at: &FkAt<Q, I>,
    cx: &mut ContextOf<Q>,
) -> Option<()>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
    CompKindsAt<Q, I>: Lookup<super::Comp<O, C>, J>,
    CompsAt<Q, I>: NthComp<Q, DescAt<Q, I>, CompKindsAt<Q, I>, J>,
{
    <CompPosAt<Q, I, J> as CompList<Q, DescAt<Q, I>, CompKindsFrom<Q, I, J>>>::wake_head(
        root, at, cx,
    )
}

/// End the component `C` of the part `O` (at `J`, inferred) at the node
/// of the kind `K` (at `I`, inferred) at `at`, for `cause`; `None` when
/// the node is not in the tree.
pub(crate) fn end<Q, K, O, C, I, J>(
    root: &mut RootNode<Q>,
    at: &FkAt<Q, I>,
    cx: &mut ContextOf<Q>,
    cause: EndCause<'_, EndReasonOf<Q, DescAt<Q, I>>>,
) -> Option<()>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
    CompKindsAt<Q, I>: Lookup<super::Comp<O, C>, J>,
    CompsAt<Q, I>: NthComp<Q, DescAt<Q, I>, CompKindsAt<Q, I>, J>,
{
    <CompPosAt<Q, I, J> as CompList<Q, DescAt<Q, I>, CompKindsFrom<Q, I, J>>>::end_head(
        root, at, cx, cause,
    )
}

/// The shares of a new node of the kind `K` (at `I`, inferred) at `at`:
/// every component built in the order of the parts; `None` when its
/// parent is not in the tree.
pub(crate) fn build<Q, K, I>(
    root: &mut RootNode<Q>,
    at: &<DescAt<Q, I> as KindDesc<Q>>::NewAt,
    start: &mut StartAt<Q, I>,
    args: &ArgsOf<PartsOf<Q>>,
    cx: &mut ContextOf<Q>,
) -> Option<<DescAt<Q, I> as KindDesc<Q>>::Data>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
{
    <KindPosAt<Q, I> as KindOps<Q, DescAt<Q, I>>>::build(root, at, start, args, cx)
}

/// Fire [`NodeStarted`](crate::react::NodeStarted) at the node of the kind
/// `K` (at `I`, inferred) at `at`; `None` when it is not in the tree.
pub(crate) fn node_started<Q, K, I>(
    root: &mut RootNode<Q>,
    at: &FkAt<Q, I>,
    cx: &mut ContextOf<Q>,
) -> Option<()>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
{
    <KindPosAt<Q, I> as KindOps<Q, DescAt<Q, I>>>::started(root, at, cx)
}

/// Fire [`NodeEnding`](crate::react::NodeEnding) at the node of the kind
/// `K` (at `I`, inferred) at `at`; `None` when it is not in the tree.
pub(crate) fn node_ending<Q, K, I>(
    root: &mut RootNode<Q>,
    at: &FkAt<Q, I>,
    cx: &mut ContextOf<Q>,
) -> Option<()>
where
    Q: Composition,
    KindsOf<Q>: Lookup<K, I>,
    I: PackIndex,
{
    <KindPosAt<Q, I> as KindOps<Q, DescAt<Q, I>>>::ending(root, at, cx)
}
