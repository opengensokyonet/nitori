//! The root's independently borrowed components and wakers.

use crate::clock::ClockSlot;
use nitori_hetero::list::{FullList, List, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{
        __pack::{AnyIs, RootRequestStorage},
        ClockOf, Composition, ContextOf, PriorityOf, RootOf,
    },
    id::{False, Numbered},
    need::{ComponentWaker, RequestBox, WakeBox},
    request::NodeRequest,
    structure::{KindFor, NodeIdent, NodeRead},
};

/// Context fields of an external operation at the root.
pub struct RootContext<'a, C: ClockSlot, P, R> {
    /// The current clock loan or the empty clock slot.
    pub clock: &'a C::Loan,
    /// Wakes to deliver after this operation.
    pub wakes: WakeBox<'a, P>,
    /// Requests addressed to nodes of this kind.
    pub requests: RequestBox<'a, R>,
}

type RootContextOf<'a, Q> =
    RootContext<'a, ClockOf<Q>, PriorityOf<Q>, NodeRequest<RootOf<Q>, RootOf<Q>>>;

/// Borrows the root's context without touching other kinds' boxes or component storage.
pub fn root_context<Q: Composition>(context: &mut ContextOf<Q>) -> RootContextOf<'_, Q> {
    let order = core::cell::Cell::from_mut(&mut context.order);
    RootContext {
        clock: &context.clock,
        wakes: context.wakes.lend(),
        requests: context.requests.root_box().lend(order),
    }
}

/// A node's identity used to derive its component wakers.
#[derive(Clone, Copy)]
pub struct WakerSource(NodeIdent);

impl WakerSource {
    /// Creates the waker for a generated row's component slot.
    #[doc(hidden)]
    pub fn component_at(self, slot: usize) -> ComponentWaker {
        ComponentWaker::new(self.0, slot)
    }
    /// The node.
    pub(crate) fn ident(self) -> NodeIdent {
        self.0
    }
}
/// Reads the node identity without borrowing its data.
pub fn waker_source<K: KindFor<P>, P>(node: &impl NodeRead<K, P>) -> WakerSource {
    WakerSource(node.ident())
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_root_view {
    (
        @collect $definition:tt $rows:tt;
        [$($share:ident)::+]($($args:tt)*) $(, $($remaining:tt)*)?
    ) => {
        $($share)::+! {
            [$crate::__compose_root_view]
            (@accept $definition $rows [$($($remaining)*)?])
            ($($args)*)
        }
    };
    (
        @accept $definition:tt [$($rows:tt)*] [$($remaining:tt)*]
        => [$($name:ident: $ty:ty),* $(,)?]
    ) => {
        $crate::__compose_root_view!(
            @collect $definition [$($rows)* [$($name: $ty),*]];
            $($remaining)*
        );
    };
    (@collect [stored [$gen:tt; $parts:ty; $layout:ty; $vis:vis $storage:ident; $kind:ty]]
        [$([$($name:ident: $ty:ty),*])*];
    ) => {
        $crate::__compose_component_row!(
            $gen; $parts; $layout; $vis $storage; $kind;
            $([$($name: $ty),*]),*
        );
    };
    (@collect [child $definition:tt] $rows:tt;) => {
        $crate::__compose_child_view!(@bind $definition $rows);
    };
    (
        @collect [
            [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
            $q:ty; $root:ty; $vis:vis $view:ident; $wakers:ident; $storage:ident; [$($scope:ident = $scope_ty:ty)?]
        ]
        [$([$($name:ident: $ty:ty),*])*];
    ) => {
        /// An external operation's view of the root.
        $vis struct $view<'a $($g_decl_lead)* $(, $scope = $scope_ty)?>
        where $($g_where)*
        {
            __nitori_gen: ::core::marker::PhantomData<fn() -> $g_end>,
            $(__nitori_scope: ::core::marker::PhantomData<fn() -> $scope>,)?
            $($(#[doc = concat!("Borrows the `", stringify!($name), "` component.")]
                $name: &'a mut $ty,)*)*
            /// The current clock loan or the empty clock slot.
            pub clock: &'a <$crate::call::ClockOf<$q> as $crate::clock::ClockSlot>::Loan,
            /// Wakes to deliver after this operation.
            pub wakes: $crate::need::WakeBox<'a, $crate::call::PriorityOf<$q>>,
            /// Requests addressed to nodes of this kind.
            pub requests: $crate::need::RequestBox<'a, $crate::request::NodeRequest<$root, $root>>,
            /// Wakers for the components of this root.
            pub wakers: $wakers,
        }

        /// Wakers for components of the root.
        $vis struct $wakers {
            $($(#[doc = concat!("The waker for `", stringify!($name), "`.")]
                $name: $crate::need::ComponentWaker,)*)*
        }

        impl<$($g_decl_trail)*> $crate::driver::OperationView<$root> for $q
        where $($g_where)*
        {
            type View<'a> = $view<'a $($g_args_lead)*>;

            fn view<'a>(
                root: $crate::call::RootMut<'a, Self>,
                _: &$crate::structure::KeyAddress<$root, $root>,
                context: &'a mut $crate::call::ContextOf<Self>,
            ) -> ::core::option::Option<Self::View<'a>> {
                let source = $crate::driver::waker_source(&root);
                let context = $crate::driver::root_context::<Self>(context);
                ::core::option::Option::Some(
                    $view::__bind_operation_row(root.into_data(), source, context, (), None)
                )
            }
        }

        impl<'a $($g_decl_lead)*> $view<'a $($g_args_lead)*>
        where $($g_where)*
        {
            const __WANTS_KEY: bool = false;

            #[doc(hidden)]
            fn __bind_operation_row(
                data: &'a mut <$root as $crate::structure::KindFor<$crate::call::PartsOf<$q>>>::Data,
                #[allow(unused_variables)] source: $crate::driver::WakerSource,
                context: $crate::driver::RootContext<
                    'a, $crate::call::ClockOf<$q>, $crate::call::PriorityOf<$q>,
                    $crate::request::NodeRequest<$root, $root>,
                >,
                _: (),
                _: Option<()>,
            ) -> Self {
                let $storage { $($($name,)*)* .. } = data;
                let mut slots = 0..;
                let _ = &mut slots;
                let wakers = $wakers {
                    $($($name: source.component_at(slots.next().expect("component slots fit in usize")),)*)*
                };
                let $crate::driver::RootContext { clock, wakes, requests } = context;
                Self {
                    __nitori_gen: ::core::marker::PhantomData,
                    $(__nitori_scope: ::core::marker::PhantomData::<fn() -> $scope_ty>,)?
                    $($($name,)*)*
                    clock, wakes, requests, wakers,
                }
            }
        }
    };
}

/// The first part row in a root component store.
pub trait FirstPartRow {
    /// The row owned by the first part.
    type Row;
}

impl<Row, Fields: NonEmpty<Head = Row>> FirstPartRow for Fields {
    type Row = Row;
}

/// Access to a component in a composition's operation view.
///
/// The view selects the nearest node with the requested type. Use its
/// `parent` view to access components higher on the chain. When multiple
/// parts register the type at the nearest node, the generated view has no
/// `ViewField<T>` implementation for it. Use a declared need qualified with
/// [`FromPart`](crate::need::FromPart) to select the owning part.
pub trait ViewField<T> {
    /// The component reference carried by the view. Generated operation
    /// views carry an exclusive reference with the lifetime of the loan.
    type Field: core::ops::Deref<Target = T>;

    /// Consumes the view and returns its component reference.
    ///
    /// The reference keeps the original loan lifetime. Use `field` or
    /// `field_mut` to keep the view for further access. To consume a view
    /// for an ancestor explicitly, pass its `parent` view. A reference
    /// returned from an exclusive view can also be coerced to a shared one.
    /// Generated views also have `into_fields::<List![A, B]>()` to take
    /// several distinct fields from one view.
    fn into_field(self) -> Self::Field;

    /// Borrows the component.
    fn field(&self) -> &T;
    /// Borrows the component exclusively.
    fn field_mut(&mut self) -> &mut T;
    /// Returns the component's waker.
    fn waker(&self) -> ComponentWaker;
}

/// The disjoint component references of a generated view.
pub trait ViewFieldSlots {
    /// Slots that can each be taken once.
    type Slots;
    /// Moves the component references into slots.
    fn into_field_slots(self) -> Self::Slots;
}

/// One selectable component slot.
pub trait ViewFieldSlot<T>: ViewFieldSlots + ViewField<T> {
    /// The slot's unique number in this view.
    type Index: Numbered;
    /// Moves the reference from its slot.
    fn take_field(slots: &mut Self::Slots) -> Self::Field;
}

/// The type-level number assigned to a slot by the composition.
pub struct ViewFieldIndex<N>(core::marker::PhantomData<N>);

impl<N> Numbered for ViewFieldIndex<N> {
    type Number = N;
}

/// The result of selecting the listed components of a view.
pub trait SelectViewFields<V: ViewFieldSlots>: List {
    /// The selected references, in the order of the requested components.
    type Fields: List;
    /// The selected slot indices.
    type Indices: List;
    /// Takes the selected components out of their slots. The caller proves
    /// `DistinctViewFields` before selecting.
    fn select(slots: &mut V::Slots) -> Self::Fields;
}

/// The slots selected by one call are distinct.
#[diagnostic::on_unimplemented(
    message = "`into_fields` requests a component more than once",
    label = "component types must be distinct"
)]
pub trait DistinctViewFields {}

/// Whether a component may still be taken from these slots.
#[diagnostic::on_unimplemented(
    message = "`into_fields` requests a component more than once",
    label = "component types must be distinct"
)]
pub trait FieldNotSelected {}
impl FieldNotSelected for False {}

macro_rules! select_view_fields {
    (empty $empty:path) => {
        impl DistinctViewFields for $empty {}

        impl<V: ViewFieldSlots> SelectViewFields<V> for $empty {
            type Fields = List0;
            type Indices = List0;
            fn select(_: &mut V::Slots) -> List0 {
                List0
            }
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($head:ident $first:ident) $(($item:ident $rest:ident))*
    ) => {
        impl<$head: Numbered, $($item,)* $tail: FullList, Tail>
            DistinctViewFields for $krate::list::$shape<$head, $($item,)* $tail>
        where
            Self: NonEmpty<Head = $head, Tail = Tail>,
            Tail: DistinctViewFields + AnyIs<$head, Out: FieldNotSelected>,
        {}

        impl<V: ViewFieldSlot<$head>, $head, $($item,)* $tail: FullList, Tail: SelectViewFields<V>>
            SelectViewFields<V> for $krate::list::$shape<$head, $($item,)* $tail>
        where
            Self: NonEmpty<Head = $head, Tail = Tail>,
        {
            type Fields = <Tail::Fields as List>::Prepended<V::Field>;
            type Indices = <Tail::Indices as List>::Prepended<V::Index>;

            fn select(slots: &mut V::Slots) -> Self::Fields {
                let field = V::take_field(slots);
                Tail::select(slots).prepend(field)
            }
        }
    };
}
for_list_shapes!(select_view_fields);
