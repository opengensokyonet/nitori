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
    component::construction::{BuildRootShares, build_root},
    component::{ArgsOf, PartList},
    driver::{
        ItemLimit, PollBudget,
        context::{DriverContext, WakeList},
    },
    need::LentClock,
    structure::{ChildAddresses, KindFor, Node, NodeKind, RootBorrow},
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

/// The root of a new tree of the root kind `R` for the parts `Pt`, which
/// [`composition!`](crate::composition!) defines [`Composition::root`]
/// with.
#[doc(hidden)]
#[allow(private_bounds)]
pub fn new_root<R, Pt>(start: &mut R::Start, args: &ArgsOf<Pt>) -> Node<R, Pt>
where
    R: KindFor<Pt>,
    Pt: PartList<Pt> + BuildRootShares<R, Pt, Data = <R as KindFor<Pt>>::Data>,
{
    new_root_data::<R, Pt>(build_root::<R, Pt>(start, args))
}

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

/// Declares a composition's parts, clock, priority, views, operations
/// and kind tables. Each share callback supplies the names and types
/// used in the layout. The row, view and borrowing programs are
/// generated together at the composition.
///
/// A `root_view` block reads the component fields from share macros.
/// With `node_views`, each `via` step names the parent kind, child kind
/// and parent's view. A view `from` generated component storage
/// borrows those fields directly. Each `kind_tables` entry chooses the
/// constructors, reactions and other operations for its kind.
/// Use `budget [Type]` after the tables and optional root build to set
/// the poll budget.
///
/// See the [call example](crate::call) for a complete composition.
///
/// A branch cannot borrow the same field exclusively and shared:
///
/// ```compile_fail
/// use nitori_driver::driver::compile_loans;
/// struct RootView<'a> { total: &'a mut u32 }
/// compile_loans! {
///     TotalLoan [RootView<'a>] {
///         update Update { mut total: u32, ref total as old: u32 }
///     }
/// }
/// ```
///
/// A key that only implements `Clone` cannot be borrowed by value with `copy`:
///
/// ```compile_fail,E0507
/// use nitori_driver::driver::compile_loans;
/// struct LinkView { key: String }
/// compile_loans! {
///     EndLinkLoan [ancestors LinkView] {
///         release ReleaseLinkFields { copy key: String }
///     }
/// }
/// ```
/// Migration compatibility. Remove at the end of phase 3.
#[doc(hidden)]
#[macro_export]
macro_rules! __migration_composition {
    ($($body:tt)*) => {
       $crate::__compose_registered! { operation_mode migration; component_visibility [pub fields numbered]; $($body)* }
    };
}

/// Expands the registered rows and plans of a composition.
#[doc(hidden)]
#[macro_export]
macro_rules! __compose_registered {
    (
        operation_mode $operation_mode:ident;
        component_visibility [$field_vis:vis fields $waker_mode:ident];
        impl for $q:ty: $root:ty, $parts:ty, $clock:ty, $priority:ty $(, $contributions:ty)?;
        $vis:vis root_view $view:ident, $wakers:ident $(from $root_storage:ident)? {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
        $ops_vis:vis operations $ops:ident {
            $([$($ops_share:ident)::+]($($ops_args:tt)*)),* $(,)?
        }
        $(node_views { $($views:tt)* })?
        $(component_rows $layout_vis:vis $row_layout:ident { $($storages:tt)* })?
        kind_tables $table_vis:vis $named_pack:ident, $named_tables:ident { $($table_fields:tt)* }
        $(root_build [$root_plan:ty])?
        $(budget [$budget:ty])?
    ) => {
        $crate::__compose_registered!(@named_tables
            [$q; root [$($root_plan)?]] [$table_vis $named_pack, $named_tables { $($table_fields)* }]
        );
        $crate::__compose_registered!(@base
            [$q; $root; $crate::__compose_registered!(@parts [$parts] [$($row_layout)?]);
             $clock; $priority; $crate::__compose_registered!(@contributions [$($contributions)?])]
            [$named_pack] [$($root_plan)?] [$($budget)?]
        );
        $crate::__compose_root_view!(
            @collect [$q; $root; $vis $view; $wakers; [$($root_storage)?]; $field_vis fields $waker_mode] [];
            $([$($share)::+]($($args)*)),*
        );
        $crate::__collect_operations!(
            @collect [$q; $ops_vis $ops; $operation_mode] [];
            $([$($ops_share)::+]($($ops_args)*)),*
        );
        $( $crate::__compose_registered!(@node_views [$q; $field_vis fields $waker_mode] $($views)*);)?
        $(
            /// Layout of this composition's component rows.
            $layout_vis struct $row_layout;
            $crate::__compose_registered!(@component_rows [$parts; $row_layout] $($storages)*);
        )?
    };
    (@named_tables [$q:ty; root [$($root_plan:ty)?]] [$($tables:tt)+]) => {
        $crate::__compose_kind_tables!($q; root [$($root_plan)?]; $($tables)+);
    };
    (@parts [$parts:ty] []) => { $parts };
    (@parts [$parts:ty] [$layout:ident]) => { $crate::structure::PartsWithRows<$parts, $layout> };
    (@contributions []) => { $crate::nitori_hetero::list::List0 };
    (@contributions [$contributions:ty]) => { $contributions };
    (@component_rows [$parts:ty; $layout:ident] $(
        $vis:vis $storage:ident for [$kind:ty] {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
    )*) => {$(
        $crate::__compose_root_view!(
            @collect [stored [$parts; $layout; $vis $storage; $kind]] [];
            $([$($share)::+]($($args)*)),*
        );
    )*};
    (@node_views [$q:ty; $field_vis:vis fields $waker_mode:ident] $(
        $vis:vis $view:ident, $wakers:ident for [$kind:ty] $(from $storage:ident)? $(key [$key:ty])?
        via [$([$anchor:ty => $child_kind:ty; $ancestor:ident])+] {
            $([$($share:ident)::+]($($args:tt)*)),* $(,)?
        }
    )*) => {$(
        $crate::__compose_root_view!(
            @collect [child [$q; $vis $view, $wakers; $kind; [$($storage)?]; [$($key)?]; [$([$anchor => $child_kind; $ancestor])+]; $field_vis fields $waker_mode]] [];
            $([$($share)::+]($($args)*)),*
        );
    )*};
    (operation_mode $operation_mode:ident; component_visibility [$field_vis:vis fields $waker_mode:ident]; impl for $($declaration:tt)*) => {
        ::core::compile_error!("declare root_view, operations and kind_tables for this composition");
    };
    (@make_pack $q:ty; [$pack:ident]) => {
        $pack!()
    };
    (@make_root [$q:ty; $root:ty; $parts:ty] [] $start:ident $args:ident) => {
        $crate::call::__pack::new_root::<$root, $parts>($start, $args)
    };
    (@make_root [$q:ty; $root:ty; $parts:ty] [$plan:ty] $start:ident $args:ident) => {
        $crate::call::__pack::new_root_data::<$root, $parts>(
            <$plan as $crate::driver::BuildRoot<$q>>::construct($start, $args)
        )
    };
    (@request_boxes [$pack:ident]) => {
        type RequestBoxes = $pack!(@requests);
    };
    (@base [$q:ty; $root:ty; $parts:ty; $clock:ty; $priority:ty; $contributions:ty] $pack:tt $root_plan:tt [$($budget:ty)?]) => {
        impl $crate::call::Composition for $q {
            type Root = $root;
            type Parts = $parts;
            type Clock = $clock;
            type Priority = $priority;
            $(type Budget = $budget;)?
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
                $crate::__compose_registered!(@make_root [Self; $root; $parts] $root_plan start args)
            }
        }
    };
}
