//! Disjoint rows on the route from the root to an external operation.

use super::{RootContext, WakerSource, context::DeferredRunnerNumber, waker_source};
use crate::{
    call::{
        __pack::{RequestAt, RequestStorage},
        ClockOf, Composition, ContextOf, PriorityOf, RootOf,
    },
    need::{DeferredPoint, Deferring, WakeBox},
    request::NodeRequest,
    structure::{
        Address, ChildAt, ChildIndex, ChildOfKind, ChildRef, ChildStores, HandleAt, KeyAddress,
        KeyAt, KeyRoute, KindFor, NodeKind, NodeMut, NodeRead, StorageAt, Store, StoreOf,
    },
};

type RequestLoans<'a, Q> =
    <<Q as Composition>::RequestBoxes as RequestStorage<RootOf<Q>>>::Loans<'a>;

/// The operation context, borrowed once for all the views on a path.
pub struct OperationContext<'a, Q: Composition> {
    pub(super) clock: &'a <ClockOf<Q> as crate::clock::ClockSlot>::Loan,
    pub(super) wakes: WakeBox<'a, PriorityOf<Q>>,
    requests: RequestLoans<'a, Q>,
    deferred: &'a core::cell::Cell<super::context::DeferredList>,
}

/// Splits the request boxes, clock, wake box and deferred points from the
/// node tree.
pub fn operation_context<Q: Composition>(context: &mut ContextOf<Q>) -> OperationContext<'_, Q> {
    let order = core::cell::Cell::from_mut(&mut context.order);
    OperationContext {
        clock: &context.clock,
        wakes: context.wakes.lend(),
        requests: context.requests.borrow_requests(order),
        deferred: core::cell::Cell::from_mut(&mut context.deferred),
    }
}

/// The handle that records the deferred point `P` at the node of `source`,
/// whose reactions the composition's runner `runner` runs; `None` when no
/// reaction to `P` is declared there.
#[doc(hidden)]
pub fn deferring<'a, Q: Composition, P: DeferredPoint>(
    context: &OperationContext<'a, Q>,
    source: WakerSource,
    runner: Option<DeferredRunnerNumber>,
) -> Deferring<'a, P> {
    Deferring::new(context.deferred, source.ident(), runner)
}

/// The address of the node a deferred point was recorded at: its keys
/// `route`, which lead to a node of the kind `K`.
///
/// Not checked: `K` must be the kind of the node `route` leads to. It holds
/// for the one caller, the dispatch that [`composition!`](crate::composition!)
/// writes: a runner's number is given together with the kind it runs at
/// (the `K` of its arm), and the driver passes the keys of a node of that
/// kind only, since it reads them from the table of the kind recorded at
/// the node. It is `pub` because that dispatch expands in the crate of the
/// composition; nothing else calls it.
#[doc(hidden)]
pub fn deferred_anchor<R: NodeKind, K>(route: KeyRoute<R>) -> KeyAddress<R, K> {
    KeyAddress::from_route(route)
}

/// Context entries for the nodes of one kind on the operation path.
pub fn kind_operation_context<'a, Q, K, I>(
    context: &OperationContext<'a, Q>,
) -> RootContext<'a, ClockOf<Q>, PriorityOf<Q>, NodeRequest<RootOf<Q>, K>>
where
    Q: Composition,
    K: NodeKind,
    RequestLoans<'a, Q>: RequestAt<'a, RootOf<Q>, K, I>,
{
    RootContext {
        clock: context.clock,
        wakes: context.wakes,
        requests: context.requests.request_at(),
    }
}

/// Obtains the child and the remaining address with its kind fixed.
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn child_address<K, C, I>(
    address: &Address<K>,
) -> Option<(HandleAt<K::Children, I>, Address<C>)>
where
    K: NodeKind,
    C: NodeKind,
    K::Children: ChildOfKind<C, I>,
{
    <K::Children as ChildIndex<I>>::project(address.below_here()?)
}

/// The key and remaining route of the next child in a key address.
pub struct ChildKeyStep<'a, C: NodeKind, Key> {
    /// The child's key, even if the child has not been built.
    pub key: &'a Key,
    /// The remainder of the route, starting at the child.
    pub below: &'a KeyRoute<C>,
}

/// Selects a keyed child from a route without accessing the tree.
#[doc(hidden)]
pub fn child_key_step<K, C, I>(
    route: &KeyRoute<K>,
) -> Option<ChildKeyStep<'_, C, KeyAt<K::Children, I>>>
where
    K: NodeKind,
    C: NodeKind,
    K::Children: ChildOfKind<C, I>,
{
    let (key, below) = <K::Children as ChildIndex<I>>::project_key(route.below_here()?)?;
    Some(ChildKeyStep { key, below })
}

/// Borrows the child storage shared, with its kind fixed.
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn child_storage_ref<'a, K, C, P, I>(
    node: &'a impl NodeRead<K, P>,
) -> ChildRef<'a, StorageAt<K::Children, I>, C, P>
where
    K: KindFor<P>,
    C: KindFor<P>,
    K::Children: ChildAt<I, P> + ChildOfKind<C, I>,
    P: 'a,
    <K::Children as ChildStores<P>>::Stores: 'a,
    <C::Children as ChildStores<P>>::Stores: 'a,
    StoreOf<StorageAt<K::Children, I>, crate::structure::Node<C, P>>: 'a,
{
    ChildRef {
        store: <K::Children as ChildAt<I, P>>::store(node.shared_stores()),
    }
}

/// The data of a parent and a child under it. Each can be borrowed independently.
pub struct OperationStep<'a, Row, K: KindFor<P>, P, Key> {
    /// The data of the parent's component row.
    pub data: &'a mut Row,
    /// The parent's component waker source.
    pub source: WakerSource,
    /// The child found at the corresponding handle.
    pub child: NodeMut<'a, K, P>,
    /// The child's own key.
    pub key: Option<Key>,
    /// The rest of the address, starting at the child.
    pub below: Address<K>,
}

/// Splits the component row from the requested child on the operation path.
#[allow(clippy::type_complexity)]
pub fn operation_step<'a, K, C, P, I>(
    node: NodeMut<'a, K, P>,
    address: Address<K>,
    want_key: bool,
) -> Option<OperationStep<'a, K::Data, C, P, KeyAt<K::Children, I>>>
where
    K: KindFor<P>,
    C: KindFor<P>,
    K::Children: ChildAt<I, P> + ChildOfKind<C, I>,
    P: 'a,
    <K::Children as ChildStores<P>>::Stores: 'a,
    <C::Children as ChildStores<P>>::Stores: 'a,
    StoreOf<StorageAt<K::Children, I>, crate::structure::Node<C, P>>: 'a,
{
    let source = waker_source(&node);
    let NodeMut { data, children, .. } = node;
    let (handle, below) = <K::Children as ChildIndex<I>>::project(address.below_here()?)?;
    let store = <K::Children as ChildAt<I, P>>::store_mut(children.stores);
    let key = if want_key {
        Some(store.key(handle)?.clone())
    } else {
        None
    };
    let child = store.get_mut(handle)?.view_mut();
    Some(OperationStep {
        data,
        source,
        child,
        key,
        below,
    })
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_child_view {
    (
        @bind [
            [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
            $q:ty; $vis:vis $view:ident, $wakers:ident; $kind:ty; $storage:ident; [$($key:ty)?];
            [$($scope:ident = $scope_ty:ty)?];
            [$([$anchor:ty => $child_kind:ty; $ancestor:ident])+]
        ]
        [$([$($name:ident: $ty:ty),*])*]
    ) => {
        /// An external operation's view of this node and its ancestors.
        $vis struct $view<'a $($g_decl_lead)* $(, $scope = $scope_ty)?>
        where $($g_where)*
        {
            __nitori_gen: ::core::marker::PhantomData<fn() -> $g_end>,
            $(__nitori_scope: ::core::marker::PhantomData<fn() -> $scope>,)?
            $($(#[doc = concat!("Borrows the `", stringify!($name), "` component.")]
                $name: &'a mut $ty,)*)*
            $(/// This node's own key.
            pub key: $key,)?
            /// The view of this node's parent.
            pub parent: $crate::__compose_child_view!(@parent 'a [$($g_args_lead)*]; $($ancestor),+),
            /// The current clock loan or the empty clock slot.
            pub clock: &'a <$crate::call::ClockOf<$q> as $crate::clock::ClockSlot>::Loan,
            /// Wakes to deliver after this operation.
            pub wakes: $crate::need::WakeBox<'a, $crate::call::PriorityOf<$q>>,
            /// Requests addressed to nodes of this kind.
            pub requests: $crate::need::RequestBox<
                'a, $crate::request::NodeRequest<$crate::call::RootOf<$q>, $kind>
            >,
            /// Wakers for this node's components.
            pub wakers: $wakers,
        }

        /// Wakers for this node's components.
        $vis struct $wakers {
            $($(#[doc = concat!("The waker for `", stringify!($name), "`.")]
                $name: $crate::need::ComponentWaker,)*)*
        }

        impl<$($g_decl_trail)*> $crate::driver::OperationView<$kind> for $q
        where $($g_where)*
        {
            type View<'a> = $view<'a $($g_args_lead)*>;

            fn view<'a>(
                root: $crate::call::RootMut<'a, Self>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<Self>, $kind>,
                context: &'a mut $crate::call::ContextOf<Self>,
            ) -> Option<Self::View<'a>> {
                let address = $crate::structure::resolve_node(&root, at.route())?;

                let op_context = $crate::driver::operation_context::<Self>(context);
                let node = root.into_parts();
                let parent = ();
                let key = None;
                let want_key = $crate::__compose_child_view!(@wants_any [$($g_args_lead)*]; $view, $($ancestor),+);
                $crate::__compose_child_view!(
                    @steps [$($g_args_lead)*] [node address op_context parent key want_key];
                    $([$anchor => $child_kind; $ancestor])+
                );
                if ::core::option::Option::is_some(&address.below_here()) {
                    return None;
                }
                let source = $crate::driver::waker_source(&node);
                Some($view::<'_ $($g_args_lead)*>::__bind_operation_row(
                    node.data, source,
                    $crate::driver::kind_operation_context::<Self, $kind, _>(&op_context),
                    parent, key,
                ))
            }
        }

        impl<'a $($g_decl_lead)*> $view<'a $($g_args_lead)*>
        where $($g_where)*
        {
            const __WANTS_KEY: bool = $crate::__compose_child_view!(@wants_key [$($key)?]);

            #[doc(hidden)]
            fn __bind_operation_row(
                data: &'a mut <$kind as $crate::structure::KindFor<$crate::call::PartsOf<$q>>>::Data,
                #[allow(unused_variables)] source: $crate::driver::WakerSource,
                context: $crate::driver::RootContext<
                    'a, $crate::call::ClockOf<$q>, $crate::call::PriorityOf<$q>,
                    $crate::request::NodeRequest<$crate::call::RootOf<$q>, $kind>,
                >,
                parent: $crate::__compose_child_view!(@parent 'a [$($g_args_lead)*]; $($ancestor),+),
                key: Option<$crate::__compose_child_view!(@key_type [$($key)?])>,
            ) -> Self {
                let $storage { $($($name,)*)* .. } = data;
                let mut slots = 0..;
                let _ = &mut slots;
                let wakers = $wakers {
                    $($($name: source.component_at(slots.next().expect("component slots fit in usize")),)*)*
                };
                let $crate::driver::RootContext { clock, wakes, requests } = context;
                $crate::__compose_child_view!(@consume_key key [$($key)?]);
                Self {
                    __nitori_gen: ::core::marker::PhantomData,
                    $(__nitori_scope: ::core::marker::PhantomData::<fn() -> $scope_ty>,)?
                    $($($name,)*)*
                    $(key: $crate::__compose_child_view!(@key_value key [$key]),)?
                    parent, clock, wakes, requests, wakers,
                }
            }
        }
    };

    (@key_type []) => { impl Sized };
    (@key_type [$key:ty]) => { $key };
    (@key_value $key:ident [$ty:ty]) => { $key.expect("the declared view requested its own key") };
    (@wants_key []) => { false };
    (@wants_key [$ty:ty]) => { true };
    (@consume_key $key:ident []) => { let _ = $key; };
    (@consume_key $key:ident [$ty:ty]) => {};
    (@wants_any [$($g_args_lead:tt)*]; $view:ident) => {
        $view::<'_ $($g_args_lead)*>::__WANTS_KEY
    };
    (@wants_any [$($g_args_lead:tt)*]; $view:ident, $($rest:ident),+) => {
        $view::<'_ $($g_args_lead)*>::__WANTS_KEY
            || $crate::__compose_child_view!(@wants_any [$($g_args_lead)*]; $($rest),+)
    };
    (@steps $args:tt $vars:tt;) => {};
    (
        @steps [$($g_args_lead:tt)*] [$node:ident $address:ident $op_context:ident $parent:ident $key:ident $want_key:ident];
        [$anchor:ty => $child_kind:ty; $ancestor:ident] $($rest:tt)*
    ) => {
        let $crate::driver::OperationStep { data, source, child, below, key: child_key } =
            $crate::driver::operation_step::<$anchor, $child_kind, _, _>($node, $address, $want_key)?;
        let $parent = $ancestor::<'_ $($g_args_lead)*>::__bind_operation_row(
            data, source,
            $crate::driver::kind_operation_context::<Self, $anchor, _>(&$op_context),
            $parent, $key,
        );
        let $node = child;
        let $key = child_key;
        let $address = below;
        $crate::__compose_child_view!(
            @steps [$($g_args_lead)*] [$node $address $op_context $parent $key $want_key];
            $($rest)*
        );
    };
    (@parent $lt:lifetime [$($g_args_lead:tt)*]; $ancestor:ident) => { $ancestor<$lt $($g_args_lead)*> };
    (@parent $lt:lifetime $args:tt; $ancestor:ident, $($rest:ident),+) => {
        $crate::__compose_child_view!(@parent $lt $args; $($rest),+)
    };
}
