//! The root's independently borrowed components and operation handles.

use nitori_clock::MonotonicClock;
use nitori_hetero::list::{FullList, List, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{
        __pack::{AnyIs, RootRequestStorage},
        ClockOf, Composition, ContextOf, PriorityOf, RootOf,
    },
    id::{False, NumberValue, Numbered, number_of},
    need::{ComponentWaker, LentClock, RequestBox, WakeBox},
    request::NodeRequest,
    structure::{KindFor, NodeIdent, NodeRead},
};

/// Context fields of an external operation at the root.
pub struct RootContext<'a, C: MonotonicClock, P, R> {
    /// The time read for this operation.
    pub clock: &'a LentClock<C>,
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
    /// Creates the waker for one component of this node.
    pub fn component<X: Numbered<Number: NumberValue>>(self, _: &X) -> ComponentWaker {
        ComponentWaker::new(
            self.0,
            crate::need::ComponentTarget::Number(number_of::<X>()),
        )
    }

    /// Creates the waker for a generated row's component slot.
    #[doc(hidden)]
    pub fn component_at(self, slot: usize) -> ComponentWaker {
        ComponentWaker::new(self.0, crate::need::ComponentTarget::Slot(slot))
    }
}
/// Reads the node identity without borrowing its data.
pub fn waker_source<K: KindFor<P>, P>(node: &impl NodeRead<K, P>) -> WakerSource {
    WakerSource(node.ident())
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_root_view {
    (@waker numbered $source:ident $slots:ident $name:ident) => {
        $source.component($name)
    };
    (@waker slots $source:ident $slots:ident $name:ident) => {
        $source.component_at($slots.next().expect("component slots fit in usize"))
    };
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
        $(handles [$($handle:ident: $handle_ty:ty = $value:expr),* $(,)?])?
    ) => {
        $crate::__compose_root_view!(
            @collect $definition [$($rows)* [[$($name: $ty),*] [$($($handle: $handle_ty = $value),*)?]]];
            $($remaining)*
        );
    };
    (@collect [stored [$parts:ty; $layout:ident; $vis:vis $storage:ident; $kind:ty]]
        [$([[$($name:ident: $ty:ty),*] [$($handle:ident: $handle_ty:ty = $value:expr),*]])*];
    ) => {
        $crate::__compose_component_row!(
            $parts; $layout; $vis $storage; $kind;
            $([$($name: $ty),*]),*
        );
    };
    (@collect [child $definition:tt] $rows:tt;) => {
        $crate::__compose_child_view!(@bind $definition $rows);
    };
    (
        @collect [$q:ty; $root:ty; $vis:vis $view:ident; $wakers:ident; $storage:tt; $field_vis:vis fields $waker_mode:ident]
        [$([[$($name:ident: $ty:ty),*] [$($handle:ident: $handle_ty:ty = $value:expr),*]])*];
    ) => {
        /// An external operation's view of the root.
        $vis struct $view<'a> {
            $($(#[doc = concat!("Borrows the `", stringify!($name), "` component.")]
                $field_vis $name: &'a mut $ty,)*)*
            $($(#[doc = concat!("Provides the declared `", stringify!($handle), "` handle.")]
                pub $handle: $handle_ty,)*)*
            /// The time read for this operation.
            pub clock: &'a $crate::need::LentClock<$crate::call::ClockOf<$q>>,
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
                $field_vis $name: $crate::need::ComponentWaker,)*)*
        }

        $crate::__compose_local_components!(
            [$q; $root; $view; $storage; [$([$($name),*])*]]
            [$([$($name: $ty,)*])*]
            |root, _at| { root.into_data() }
        );

        impl $crate::driver::OperationView<$root> for $q {
            type View<'a> = $view<'a>;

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

        impl<'a> $view<'a> {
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
                $crate::__bind_operation_fields!(data, $storage; $([$($name),*]),*);
                let mut slots = 0..;
                let _ = &mut slots;
                let wakers = $wakers {
                    $($($name: $crate::__compose_root_view!(@waker $waker_mode source slots $name),)*)*
                };
                let $crate::driver::RootContext { clock, wakes, requests } = context;
                Self {
                    $($($name,)*)*
                    $($($handle: $value,)*)*
                    clock, wakes, requests, wakers,
                }
            }
        }
    };
}

/// Supplies the local fields when the composition uses a hand-written view.
#[doc(hidden)]
pub trait OperationRow<'a, Q: crate::driver::OperationView<K>, K: crate::structure::NodeKind> {
    /// Borrows the row where the operation runs.
    fn __project_components(source: crate::driver::Projection<'a, '_, Q, K>)
    -> Option<Q::View<'a>>;
}

impl<'a, Q: crate::driver::OperationView<K>, K: crate::structure::NodeKind> OperationRow<'a, Q, K>
    for Q::View<'a>
{
    fn __project_components(
        source: crate::driver::Projection<'a, '_, Q, K>,
    ) -> Option<Q::View<'a>> {
        Q::view(source.root, source.at, source.context)
    }
}

// The local components can be projected without borrowing context or
// constructing the enclosing view and its ancestors.
#[doc(hidden)]
#[macro_export]
macro_rules! __compose_local_components {
    ($definition:tt $rows:tt |$root:ident, $at:ident| $row:block) => {
        $crate::__compose_local_components!(@fields $definition [|$root, $at| $row] []; $rows);
    };
    (@fields $definition:tt $body:tt [$($fields:tt)*]; [[$($row:tt)*] $($rest:tt)*]) => {
        $crate::__compose_local_components!(
            @fields $definition $body [$($fields)* $($row)*]; [$($rest)*]
        );
    };
    (@fields $definition:tt $body:tt []; []) => {};
    (
        @fields [$q:ty; $kind:ty; $view:ident; $storage:tt; $rows:tt]
        [|$root:ident, $at:ident| $row:block]
        [$($name:ident: $ty:ty,)+]; []
    ) => {
        $crate::__compose_local_components!(
            @declare [$q; $kind; $view; $storage; $rows]
            [$($name: $ty),+] |$root, $at| $row
        );
    };
    (
        @declare [$q:ty; $kind:ty; $view:ident; $storage:tt; [$([$($field:ident),*])*]]
        [$($name:ident: $ty:ty),+] |$root:ident, $at:ident| $row:block
    ) => {
        const _: () = {
            #[allow(dead_code)]
            struct Components<'a> {
                $(pub $name: &'a mut $ty,)+
            }

            impl<'a> $view<'a> {
                fn __project_components(
                    $crate::driver::Projection { root: $root, at: $at, context: _ }:
                        $crate::driver::Projection<'a, '_, $q, $kind>,
                ) -> ::core::option::Option<Components<'a>> {
                    let data = $row;
                    $crate::__bind_operation_fields!(data, $storage; $([$($field),*]),*);
                    Some(Components { $($name,)+ })
                }
            }
        };
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __bind_operation_fields {
    ($data:ident, [$storage:ident]; $([$($name:ident),*]),*) => {
        let $storage { $($($name,)*)* .. } = $data;
    };
    ($data:ident, []; $([$($name:ident),*]),*) => {
        let $crate::nitori_hetero::list_pat![
            $($crate::nitori_hetero::list_pat![$($name),*]),*
        ] = $data;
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
