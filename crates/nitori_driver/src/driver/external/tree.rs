//! Splits a path into typed slots and traverses stores for member loans.

use crate::{
    call::{Composition, PartsOf, RootMut, RootOf},
    driver::child_key_step,
    need::{MemberRoute, Shape},
    structure::{
        Address, ChildAt, ChildMut, ChildOfKind, ChildRef, ChildStores, KeyAt, KeyRoute, KindFor,
        NodeKind, NodeMut, StorageAt,
    },
};

/// A field in a split row. The solver checks that any exclusive use is
/// the only use of its column before projection starts.
pub enum Slot<'a, T> {
    /// The original exclusive reference.
    Exclusive(&'a mut T),
    /// A shared reference that can be copied for every shared use.
    Shared(&'a T),
    /// The exclusive reference was moved out.
    Taken,
}

impl<'a, T> Slot<'a, T> {
    pub(super) fn take(&mut self) -> &'a mut T {
        let Self::Exclusive(value) = core::mem::replace(self, Self::Taken) else {
            unreachable!("external lending proved this column has one exclusive use");
        };
        value
    }

    pub(super) fn share(&mut self) -> &'a T {
        match self {
            Self::Exclusive(_) => {
                let value: &'a T = self.take();
                *self = Self::Shared(value);
                value
            }
            Self::Shared(value) => value,
            Self::Taken => {
                unreachable!("external lending proved this column has only shared uses")
            }
        }
    }
}

/// A composition's slots for every component of one kind.
pub trait RowSlots<K: KindFor<PartsOf<Self>>>: Composition {
    /// The generated row of slots.
    type Row<'a>;
    /// Splits a row into independently borrowable slots.
    fn split(data: &mut K::Data) -> Self::Row<'_>;
}

/// The slot at a composition-local column of a row.
pub trait SlotAt<K: KindFor<PartsOf<Self>>, Column, T: 'static>: RowSlots<K> {
    /// Selects the slot at the generated column.
    fn slot<'s, 'a>(row: &'s mut Self::Row<'a>) -> &'s mut Slot<'a, T>;
}

/// A composition's disjoint rows from the root through kind `K`.
pub trait PathSlots<K>: Composition {
    /// The generated rows of slots.
    type Path<'a>;
    /// Splits the rows along the given live address.
    fn split_path(root: RootMut<'_, Self>, address: Address<RootOf<Self>>) -> Self::Path<'_>;
}

/// Selects an ancestor row, or the lend point's own row, in a split path.
pub trait PathRow<K, Owner: KindFor<PartsOf<Self>>>: PathSlots<K> + RowSlots<Owner> {
    /// Selects the row belonging to `Owner`.
    fn row<'s, 'a>(path: &'s mut Self::Path<'a>) -> &'s mut Self::Row<'a>;
}

/// Access to a live ancestor and the corresponding prefix of its key route.
pub trait NodeAt<K: KindFor<PartsOf<Self>>>: Composition {
    /// Borrows the chosen ancestor.
    fn node_at(
        root: RootMut<'_, Self>,
        address: Address<RootOf<Self>>,
    ) -> NodeMut<'_, K, PartsOf<Self>>;

    /// Borrows the child stores of the chosen ancestor.
    fn stores_at<'s>(
        root: &'s RootMut<'_, Self>,
        address: Address<RootOf<Self>>,
    ) -> &'s <K::Children as ChildStores<PartsOf<Self>>>::Stores;

    /// Advances the lend point's key route to the chosen ancestor.
    fn route_at(route: &KeyRoute<RootOf<Self>>) -> &KeyRoute<K>;
}

/// Tracks whether a visited member is in the lend point's own branch.
pub enum BranchMatch<'a, K: NodeKind> {
    /// The lend point is at or below the visited node.
    Below(&'a KeyRoute<K>),
    /// The lend point is above the visited node.
    Above,
    /// The lend point is in a different branch.
    Other,
}

impl<K: NodeKind> Copy for BranchMatch<'_, K> {}
impl<K: NodeKind> Clone for BranchMatch<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, K: NodeKind> BranchMatch<'a, K> {
    /// Compares the next edge and key to the lend point's route.
    pub fn child<C: NodeKind, I>(self, key: &KeyAt<K::Children, I>) -> BranchMatch<'a, C>
    where
        K::Children: ChildOfKind<C, I>,
    {
        match self {
            Self::Below(route) if route.below_here().is_none() => BranchMatch::Above,
            Self::Below(route) => match child_key_step::<K, C, I>(route) {
                Some(step) if step.key == key => BranchMatch::Below(step.below),
                _ => BranchMatch::Other,
            },
            Self::Above => BranchMatch::Above,
            Self::Other => BranchMatch::Other,
        }
    }

    /// Whether the current member lies in the lend point's own branch.
    pub fn is_own(self) -> bool {
        !matches!(self, Self::Other)
    }
}

/// A generated route from an anchor kind to a member kind.
pub trait MemberPath<A: KindFor<PartsOf<Self>>, M: KindFor<PartsOf<Self>>>: Composition {
    /// The storage shapes and key types along this route.
    type Route: MemberRoute;

    /// Projects the members and collects the views in the route's shape.
    fn members<'a, V>(
        node: NodeMut<'a, A, PartsOf<Self>>,
        own: BranchMatch<'_, A>,
        project: impl Fn(&'a mut M::Data) -> V + Copy,
    ) -> <<Self::Route as MemberRoute>::Shape as Shape>::Out<'a, V>
    where
        V: 'a;
}

/// Borrows one child store from a split node.
pub fn member_store<K, C, P, I>(
    node: NodeMut<'_, K, P>,
) -> ChildMut<'_, StorageAt<K::Children, I>, C, P>
where
    K: KindFor<P>,
    C: KindFor<P>,
    K::Children: ChildAt<I, P> + ChildOfKind<C, I>,
{
    ChildMut {
        store: <K::Children as ChildAt<I, P>>::store_mut(node.children.stores),
    }
}

/// Borrows a child store from the ancestor's shared stores.
pub fn member_store_ref<K, C, P, I>(
    stores: &<K::Children as ChildStores<P>>::Stores,
) -> ChildRef<'_, StorageAt<K::Children, I>, C, P>
where
    K: KindFor<P>,
    C: KindFor<P>,
    K::Children: ChildAt<I, P> + ChildOfKind<C, I>,
{
    ChildRef {
        store: <K::Children as ChildAt<I, P>>::store(stores),
    }
}
