//! A composition: its root kind, its parts, its clock and priority, the
//! context its lendings take, the pack of what it proved, and the macro
//! that writes one.
use alloc::vec::Vec;
use core::marker::PhantomData;

use nitori_clock::MonotonicClock;

use super::{
    kinds::{AllKinds, RequestStorage, RootRequestStorage},
    pack::{HandleRequests, KindDesc, KindList},
};
#[cfg(test)]
use crate::request::NodeRequest;
use nitori_hetero::list::List0;

use crate::{
    component::{ArgsOf, PartList},
    driver::{
        ItemLimit, PollBudget,
        context::{DeferredRunnerNumber, DriverContext, WakeList},
    },
    need::LentClock,
    structure::{ChildAddresses, KeyRoute, KindFor, Node, NodeKind, RootBorrow},
};

/// A composition: a root kind, a list of parts, the driver's clock and
/// the priority a waking has, and what was proved once of every kind of
/// the structure.
///
/// Written with [`composition!`](crate::composition!); the pack is opaque,
/// defined by [`pack`](Composition::pack).
pub trait Composition: 'static + Sized {
    /// The root kind: the first of its kinds, whose nodes have no key.
    type Root: KindFor<Self::Parts, Children: ChildAddresses<Self::Parts>>
        + AllKinds<Kinds: KindList<Self, Head: KindDesc<Self, Kind = Self::Root, Fk = List0>>>;
    /// The list of parts.
    type Parts: PartList<Self::Parts> + 'static;
    /// The clock the driver reads for every lending; a
    /// [`Clock`](crate::need::Clock)`<C>` of another clock does not
    /// compile.
    type Clock: MonotonicClock + 'static;
    /// What a waking is ranked by, the highest handled first; its levels
    /// are the user's.
    type Priority: Ord + Copy + 'static;
    /// How much work a poll does before giving way to the executor.
    type Budget: PollBudget<Self> = ItemLimit<128>;
    /// The synchronous operations available to calls in this composition.
    /// Declare with `service [Type]` after the optional `budget [Type]`.
    type Service: super::CallService<Self> = super::NoService;
    /// The composition's own list of contributions to the families of
    /// contributed capabilities: a
    /// [`PartContribution`](crate::capability::PartContribution) for a part
    /// that does not know the family, or a whole list of them spliced in;
    /// none by default. A part whose contribution to a family is here and
    /// in its own [`Contributions`](crate::component::Part::Contributions)
    /// as well, or twice in one of the two lists (the lists spliced in
    /// counted), does not compile where the composition is written,
    /// whether or not a need takes the family, nor does an item naming a
    /// part the composition does not have. The parts are found by their
    /// numbers, which every part has. See [`capability`](crate::capability).
    type Contributions: 'static = List0;
    /// What the driver keeps of the nodes of every kind: the tables of
    /// [`Pack`](Composition::Pack), opaque too. Named apart from the pack
    /// so that whether the driver is `Send` can follow from them: a
    /// projection out of the opaque pack is never `Send`.
    type Tables: 'static;
    /// The request boxes for this composition's node kinds.
    #[doc(hidden)]
    type RequestBoxes: RootRequestStorage<Self::Root>;
    /// What was proved of every kind of the structure, in the order of
    /// [`KindsOf`].
    type Pack: HandleRequests<Self, KindsOf<Self>, Tables = Self::Tables>;
    /// Only to define `Pack` and `Tables`.
    fn pack() -> PhantomData<(Self::Pack, Self::Tables)>;
    /// The root of a new tree: every component of the root built in the
    /// order of the parts, from `start` and the arguments.
    ///
    /// # Panics
    ///
    /// Panics if the process-wide node serials are exhausted.
    fn root(
        start: &mut <Self::Root as NodeKind>::Start,
        args: &ArgsOf<Self::Parts>,
    ) -> RootNode<Self>;
    /// Run the reactions of the deferred runner `runner` at the node at
    /// `at`, a node of the kind the runner is for. Written by
    /// [`composition!`](crate::composition!) when a need defers a point.
    #[doc(hidden)]
    fn run_deferred(
        runner: DeferredRunnerNumber,
        root: RootMut<'_, Self>,
        at: KeyRoute<RootOf<Self>>,
        context: &mut ContextOf<Self>,
    ) {
        // Invariant: a composition that does not write this function
        // numbers no runner, so no point is recorded for it.
        let _ = (runner, root, at, context);
    }
}
/// The root kind of `Q`.
pub type RootOf<Q> = <Q as Composition>::Root;
/// The list of parts of `Q`.
pub type PartsOf<Q> = <Q as Composition>::Parts;
/// The clock of `Q`.
pub type ClockOf<Q> = <Q as Composition>::Clock;
/// The priority of `Q`.
pub type PriorityOf<Q> = <Q as Composition>::Priority;
/// Every kind of `Q`'s structure, the root first, each before the kinds
/// below it.
pub type KindsOf<Q> = <RootOf<Q> as AllKinds>::Kinds;
/// The root node of `Q`'s tree.
pub type RootNode<Q> = Node<RootOf<Q>, PartsOf<Q>>;
/// A root loan that can change components and inspect children.
#[doc(hidden)]
pub type RootMut<'a, Q> = RootBorrow<'a, RootNode<Q>>;
/// The context every lending under `Q` takes: the instant the driver read
/// from its clock, the wakes at `Q`'s priority, then a request box for
/// every kind of the structure, in the order of [`KindsOf`].
pub type ContextOf<Q> = DriverContext<ClockOf<Q>, PriorityOf<Q>, <Q as Composition>::RequestBoxes>;

/// Creates a detached root from the declared root build's data.
#[doc(hidden)]
pub fn new_root_data<K: KindFor<P>, P>(data: K::Data) -> Node<K, P> {
    Node::new(data)
}

/// The context of a lending under `Q`: `clock` read at `now`, no wakes,
/// and every request box empty.
pub(crate) fn context<Q: Composition>(
    clock: ClockOf<Q>,
    now: <ClockOf<Q> as MonotonicClock>::Instant,
) -> ContextOf<Q> {
    DriverContext {
        clock: LentClock::new(clock, now),
        wakes: WakeList::new(),
        requests: Q::RequestBoxes::empty(),
        order: 0,
        deferred: Default::default(),
    }
}

/// The requests for the nodes of the kind `K` put in the lendings of
/// `cx`, each with its place in the order of the context, leaving the box
/// empty; `I` is inferred.
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub(crate) fn take_requests<Q: Composition>(
    cx: &mut ContextOf<Q>,
) -> Vec<(u64, NodeRequest<RootOf<Q>, RootOf<Q>>)> {
    cx.requests.root_box().take()
}

/// The request lists of every kind of `Q`.
pub(crate) type RequestListsOf<Q> = <Q as Composition>::RequestBoxes;

/// The request boxes of every kind of `Q` in `cx`.
pub(crate) fn request_lists<Q: Composition>(cx: &mut ContextOf<Q>) -> &mut RequestListsOf<Q> {
    &mut cx.requests
}

/// The wakes put in the lendings of `cx`, in order, leaving the list
/// empty.
pub(crate) fn take_wakes<Q: Composition>(
    cx: &mut ContextOf<Q>,
) -> Vec<(crate::need::ComponentWaker, PriorityOf<Q>)> {
    cx.wakes.take()
}

/// The wakes put in the lendings of `cx`, in order, swapped with those
/// in `buf`: `buf`, empty, keeps its room for the lendings after.
pub(crate) fn swap_wakes<Q: Composition>(
    cx: &mut ContextOf<Q>,
    buf: &mut Vec<(crate::need::ComponentWaker, PriorityOf<Q>)>,
) {
    cx.wakes.swap(buf);
}

/// Read the clock of `cx` again, at `now`.
pub(crate) fn set_now<Q: Composition>(
    cx: &mut ContextOf<Q>,
    now: <ClockOf<Q> as MonotonicClock>::Instant,
) {
    cx.clock.set_now(now);
}

/// Expands the registered rows and plans of a composition.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unstable(impl_trait_in_assoc_type)]
macro_rules! __compose_registered {
    (
        gen $gen:tt
        impl for $q:ty: $root:ty, $parts:ty, $clock:ty, $priority:ty $(, $contributions:ty)?;
        $vis:vis root_view $view:ident, $wakers:ident from $root_storage:ident {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
        $ops_vis:vis operations $ops:ident {
            $([$($ops_share:ident)::+]($($ops_args:tt)*)),* $(,)?
        }
        node_views { $($views:tt)* }
        component_rows $layout_vis:vis $row_layout:ident { $($storages:tt)* }
        kind_tables $table_vis:vis $pack:ident, $tables:ident { $($table_fields:tt)* }
        root_build [$root_plan:ty]
        $(view_scope [$scope:ident = $scope_ty:ty])?
        $(budget [$budget:ty])?
        $(service [$service:ty])?
        $(deferred [$deferred:ident])?
    ) => {
        $crate::__compose_kind_tables!(
            gen $gen;
            $q; root [$root_plan]; $table_vis $pack, $tables { $($table_fields)* }
        );
        $crate::__compose_registered!(@base
            $gen
            [$q; $root; $crate::structure::PartsWithRows<$parts, $row_layout<$q>>;
             $clock; $priority; $crate::__compose_registered!(@contributions [$($contributions)?])]
            [$pack] [$root_plan] [$($budget)?] [$($service)?] [$($deferred)?]
        );
        $crate::__compose_root_view!(
            @collect [$gen; $q; $root; $vis $view; $wakers; $root_storage; [$($scope = $scope_ty)?]] [];
            $([$($share)::+]($($args)*)),*
        );
        $crate::__collect_operations!(
            @collect [$gen; $q; $ops_vis $ops] [];
            $([$($ops_share)::+]($($ops_args)*)),*
        );
        $crate::__compose_registered!(@node_views $gen [$q] [$($scope = $scope_ty)?] $($views)*);
        /// Layout of this composition's component rows.
        $layout_vis struct $row_layout<Q>(::core::marker::PhantomData<fn() -> Q>);
        $crate::__compose_registered!(@component_rows $gen [$parts; $row_layout<$q>] $($storages)*);
    };
    (@contributions []) => { $crate::nitori_hetero::list::List0 };
    (@contributions [$contributions:ty]) => { $contributions };
    (@component_rows $gen:tt [$parts:ty; $layout:ty] $(
        $vis:vis $storage:ident for [$kind:ty] {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
    )*) => {$(
        $crate::__compose_root_view!(
            @collect [stored [$gen; $parts; $layout; $vis $storage; $kind]] [];
            $([$($share)::+]($($args)*)),*
        );
    )*};
    (@node_views $gen:tt [$q:ty] $scope:tt $(
        $vis:vis $view:ident, $wakers:ident for [$kind:ty] from $storage:ident $(key [$key:ty])?
        via [$([$anchor:ty => $child_kind:ty; $ancestor:ident])+] {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
    )*) => {$(
        $crate::__compose_root_view!(
            @collect [child [$gen; $q; $vis $view, $wakers; $kind; $storage; [$($key)?]; $scope; [$([$anchor => $child_kind; $ancestor])+]]] [];
            $([$($share)::+]($($args)*)),*
        );
    )*};
    (impl for $($declaration:tt)*) => {
        ::core::compile_error!("incomplete generated composition layout");
    };
    (@make_pack $q:ty; [$pack:ident]) => {
        $pack!()
    };
    (@request_boxes [$pack:ident]) => {
        type RequestBoxes = $pack!(@requests);
    };
    (@base [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]] [$q:ty; $root:ty; $parts:ty; $clock:ty; $priority:ty; $contributions:ty] $pack:tt [$root_plan:ty] [$($budget:ty)?] [$($service:ty)?] [$($deferred:ident)?]) => {
        impl<$($g_decl_trail)*> $crate::call::Composition for $q
        where $($g_where)*
        {
            type Root = $root;
            type Parts = $parts;
            type Clock = $clock;
            type Priority = $priority;
            $(type Budget = $budget;)?
            $(type Service = $service;)?
            type Contributions = $contributions;
            type Tables = impl ::core::marker::Sized + 'static;
            type Pack = impl $crate::call::__pack::HandleRequests<
                    Self,
                    $crate::call::KindsOf<Self>,
                    Tables = Self::Tables,
                >;
            $crate::__compose_registered!(@request_boxes $pack);
            fn pack() -> ::core::marker::PhantomData<(Self::Pack, Self::Tables)> {
                $crate::__compose_registered!(@make_pack Self; $pack)
            }
            fn root(
                start: &mut <$root as $crate::structure::NodeKind>::Start,
                args: &$crate::component::ArgsOf<$parts>,
            ) -> $crate::call::RootNode<Self> {
                $crate::call::__pack::new_root_data::<$root, $parts>(
                    <$root_plan as $crate::driver::BuildRoot<Self>>::construct(start, args)
                )
            }
            $(
                fn run_deferred(
                    runner: $crate::driver::DeferredRunnerNumber,
                    root: $crate::call::RootMut<'_, Self>,
                    at: $crate::structure::KeyRoute<$root>,
                    context: &mut $crate::call::ContextOf<Self>,
                ) {
                    $deferred(runner, root, at, context)
                }
            )?
        }
    };
}
