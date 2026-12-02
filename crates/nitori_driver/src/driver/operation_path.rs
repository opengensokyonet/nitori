//! Disjoint rows on the route from the root to an external operation.

use super::{RootContext, WakerSource, waker_source};
use crate::{
    call::{
        __pack::{RequestAt, RequestStorage},
        ClockOf, Composition, ContextOf, PriorityOf, RootOf,
    },
    need::{LentClock, WakeBox},
    request::NodeRequest,
    structure::{
        Address, ChildAt, ChildIndex, ChildMut, ChildOfKind, ChildRef, ChildStores, HandleAt,
        KeyAt, KeyRoute, KindFor, NodeKind, NodeMut, NodeRead, StorageAt, Store, StoreOf,
    },
};

type RequestLoans<'a, Q> =
    <<Q as Composition>::RequestBoxes as RequestStorage<RootOf<Q>>>::Loans<'a>;

/// The operation context, borrowed once for all the views on a path.
pub struct OperationContext<'a, Q: Composition> {
    clock: &'a LentClock<ClockOf<Q>>,
    wakes: WakeBox<'a, PriorityOf<Q>>,
    requests: RequestLoans<'a, Q>,
}

/// Splits the request boxes, clock and wake box from the node tree.
pub fn operation_context<Q: Composition>(context: &mut ContextOf<Q>) -> OperationContext<'_, Q> {
    let order = core::cell::Cell::from_mut(&mut context.order);
    OperationContext {
        clock: &context.clock,
        wakes: context.wakes.lend(),
        requests: context.requests.borrow_requests(order),
    }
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

/// Borrows the child storage selected by its kind.
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn child_storage<'a, K, C, P, I>(
    node: NodeMut<'a, K, P>,
) -> ChildMut<'a, StorageAt<K::Children, I>, C, P>
where
    K: KindFor<P>,
    C: KindFor<P>,
    K::Children: ChildAt<I, P> + ChildOfKind<C, I>,
    P: 'a,
    <K::Children as ChildStores<P>>::Stores: 'a,
    <C::Children as ChildStores<P>>::Stores: 'a,
    StoreOf<StorageAt<K::Children, I>, crate::structure::Node<C, P>>: 'a,
{
    ChildMut {
        store: <K::Children as ChildAt<I, P>>::store_mut(node.children.stores),
    }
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
            $q:ty; $vis:vis $view:ident, $wakers:ident; $kind:ty; $storage:tt; [$($key:ty)?];
            [$([$anchor:ty => $child_kind:ty; $ancestor:ident])+]; $field_vis:vis fields $waker_mode:ident
        ]
        [$([[$($name:ident: $ty:ty),*] [$($handle:ident: $handle_ty:ty = $value:expr),*]])*]
    ) => {
        /// An external operation's view of this node and its ancestors.
        $vis struct $view<'a> {
            $($(#[doc = concat!("Borrows the `", stringify!($name), "` component.")]
                $field_vis $name: &'a mut $ty,)*)*
            $($(#[doc = concat!("Provides the declared `", stringify!($handle), "` handle.")]
                pub $handle: $handle_ty,)*)*
            $(/// This node's own key.
            pub key: $key,)?
            /// The view of this node's parent.
            pub parent: $crate::__compose_child_view!(@parent 'a; $($ancestor),+),
            /// The time read for this operation.
            pub clock: &'a $crate::need::LentClock<$crate::call::ClockOf<$q>>,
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
                $field_vis $name: $crate::need::ComponentWaker,)*)*
        }

        $crate::__compose_local_components!(
            [$q; $kind; $view; $storage; [$([$($name),*])*]]
            [$([$($name: $ty,)*])*]
            |root, at| {
                let address = $crate::structure::resolve_node(&root, at.route())?;
                let node = root.into_parts();
                $(
                    let (handle, below) = $crate::driver::child_address::<$anchor, $child_kind, _>(&address)?;
                    let node = $crate::driver::child_storage::<$anchor, $child_kind, _, _>(node)
                        .get_mut(handle)?;
                    let address = below;
                )+
                if address.below_here().is_some() {
                    return None;
                }
                node.data
            }
        );

        impl $crate::driver::OperationView<$kind> for $q {
            type View<'a> = $view<'a>;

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
                let want_key = $view::__WANTS_KEY $(|| $ancestor::__WANTS_KEY)+;
                $(
                    let $crate::driver::OperationStep { data, source, child, below, key: child_key } =
                        $crate::driver::operation_step::<$anchor, $child_kind, _, _>(node, address, want_key)?;
                    let parent = $ancestor::__bind_operation_row(
                        data, source,
                        $crate::driver::kind_operation_context::<Self, $anchor, _>(&op_context),
                        parent, key,
                    );
                    let node = child;
                    let key = child_key;
                    let address = below;
                )+
                if address.below_here().is_some() {
                    return None;
                }
                let source = $crate::driver::waker_source(&node);
                Some($view::__bind_operation_row(
                    node.data, source,
                    $crate::driver::kind_operation_context::<Self, $kind, _>(&op_context),
                    parent, key,
                ))
            }
        }

        impl<'a> $view<'a> {
            const __WANTS_KEY: bool = $crate::__compose_child_view!(@wants_key [$($key)?]);

            #[doc(hidden)]
            fn __bind_operation_row(
                data: &'a mut <$kind as $crate::structure::KindFor<$crate::call::PartsOf<$q>>>::Data,
                #[allow(unused_variables)] source: $crate::driver::WakerSource,
                context: $crate::driver::RootContext<
                    'a, $crate::call::ClockOf<$q>, $crate::call::PriorityOf<$q>,
                    $crate::request::NodeRequest<$crate::call::RootOf<$q>, $kind>,
                >,
                parent: $crate::__compose_child_view!(@parent 'a; $($ancestor),+),
                key: Option<$crate::__compose_child_view!(@key_type [$($key)?])>,
            ) -> Self {
                $crate::__bind_operation_fields!(data, $storage; $([$($name),*]),*);
                let mut slots = 0..;
                let _ = &mut slots;
                let wakers = $wakers {
                    $($($name: $crate::__compose_root_view!(@waker $waker_mode source slots $name),)*)*
                };
                let $crate::driver::RootContext { clock, wakes, requests } = context;
                $crate::__compose_child_view!(@consume_key key [$($key)?]);
                Self {
                    $($($name,)*)*
                    $($($handle: $value,)*)*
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
    (@parent $lt:lifetime; $ancestor:ident) => { $ancestor<$lt> };
    (@parent $lt:lifetime; $ancestor:ident, $($rest:ident),+) => {
        $crate::__compose_child_view!(@parent $lt; $($rest),+)
    };
}
