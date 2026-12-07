//! Nodes: the parts' shares and the stores of the children.
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

use super::{ChildIndex, ChildList, NodeKind, StoreOf, share::Shares};
use crate::driver::SerialsExhaustedError;

static SERIALS: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
extern crate std;

#[cfg(test)]
std::thread_local! {
    static TEST_SERIALS: core::cell::RefCell<Option<AtomicU64>> = const {
        core::cell::RefCell::new(None)
    };
}

/// Use a separate counter for allocations made by a test on this thread.
#[cfg(test)]
pub(crate) fn with_test_serials<R>(next: u64, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<AtomicU64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_SERIALS.replace(self.0.take());
        }
    }

    let _restore = Restore(TEST_SERIALS.replace(Some(AtomicU64::new(next))));
    f()
}

/// A kind whose nodes are built for the list of parts `P`: every part has
/// a share in it and in every kind below it.
pub trait KindFor<P>: NodeKind<Children: ChildStores<P>> {
    /// The parts' shares in a node of this kind.
    type Data: 'static;
}
impl<K, P> KindFor<P> for K
where
    K: NodeKind<Children: ChildStores<P>>,
    P: Shares<K>,
{
    type Data = <P as Shares<K>>::Data;
}

/// The stores of a list of children for the parts `P`: each storage kind's
/// store of the child kind's nodes.
pub trait ChildStores<P>: ChildList {
    /// One store per child, in the order of the list.
    type Stores: Default;
}

/// The borrowed stores of a list of children.
#[doc(hidden)]
pub trait ChildViews<'a, P>: ChildStores<P> {
    /// Shared element access to each store.
    type Read;
    /// Exclusive element access to each store.
    type Write;

    /// Borrows the stores for reading.
    fn read(stores: &'a Self::Stores) -> Self::Read;

    /// Borrows the stores for reading and writing.
    fn write(stores: &'a mut Self::Stores) -> Self::Write;
}

/// Which node a node is: the number its driver keeps it under, which the
/// driver gives to another node once this one ended and nothing refers to
/// it, and a serial no other node of the process has.
///
/// Not reachable from outside the crate; `pub` because the lending's
/// plans name it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeIdent {
    /// The number in the driver's table; [`NodeIdent::NO_NUMBER`] for a
    /// node no driver keeps.
    pub(crate) number: u32,
    /// The serial, given when the node was made.
    pub(crate) serial: u64,
}
impl NodeIdent {
    /// The number of a node no driver keeps.
    pub(crate) const NO_NUMBER: u32 = u32::MAX;
    /// Reserve a process-wide serial, with no driver number yet.
    pub(crate) fn fresh() -> Result<Self, SerialsExhaustedError> {
        // Serials are only told apart. A relaxed update is enough to assign
        // each value once, and the counter stops at MAX.
        let reserve =
            |counter: &AtomicU64| counter.try_update(Relaxed, Relaxed, |next| next.checked_add(1));
        #[cfg(test)]
        let reserved =
            TEST_SERIALS.with_borrow(|counter| reserve(counter.as_ref().unwrap_or(&SERIALS)));
        #[cfg(not(test))]
        let reserved = reserve(&SERIALS);

        let serial = reserved.map_err(|_| SerialsExhaustedError)?;
        Ok(Self {
            number: Self::NO_NUMBER,
            serial,
        })
    }
}

/// A node of the kind `K` for the parts `P`: the parts' shares and the
/// stores of its children.
pub struct Node<K: KindFor<P>, P> {
    /// The parts' shares, one list per part.
    pub data: K::Data,
    /// The stores of the children, one per child of the kind.
    pub(crate) children: <K::Children as ChildStores<P>>::Stores,
    /// Which node it is.
    pub(crate) ident: NodeIdent,
    _parts: PhantomData<fn() -> P>,
}
impl<K: KindFor<P>, P> Node<K, P> {
    /// A node with the shares `data` and no children.
    pub(crate) fn new(data: K::Data) -> Self {
        let ident = NodeIdent::fresh().unwrap_or_else(|source| panic!("{source}"));
        Self::with_ident(data, ident)
    }

    /// A node with a serial already reserved by its caller.
    pub(crate) fn with_ident(data: K::Data, ident: NodeIdent) -> Self {
        Self {
            data,
            children: Default::default(),
            ident,
            _parts: PhantomData,
        }
    }

    /// Views of the child stores in their declared order.
    pub fn children<'a>(&'a self) -> <K::Children as ChildViews<'a, P>>::Read
    where
        K::Children: ChildViews<'a, P>,
    {
        K::Children::read(&self.children)
    }

    pub(crate) fn view_root_mut(&mut self) -> RootBorrow<'_, Self> {
        RootBorrow { node: self }
    }

    pub(crate) fn view_mut(&mut self) -> NodeMut<'_, K, P> {
        NodeMut {
            data: &mut self.data,
            children: ChildrenMut {
                stores: &mut self.children,
            },
            ident: self.ident,
        }
    }
}

/// Exclusive access to a root without lending the owning node itself.
///
/// Only the component row and existing child elements can be borrowed from it.
/// Keeping the owning reference private prevents replacing or swapping nodes.
///
/// ```compile_fail,E0614
/// use nitori_driver::call::{Composition, RootMut, RootNode};
///
/// fn replace<Q: Composition>(mut loan: RootMut<'_, Q>, replacement: RootNode<Q>) {
///     *loan = replacement;
/// }
/// ```
#[doc(hidden)]
pub struct RootBorrow<'a, N> {
    node: &'a mut N,
}

impl<N> RootBorrow<'_, N> {
    /// Reborrows the root for a shorter period.
    pub fn reborrow(&mut self) -> RootBorrow<'_, N> {
        RootBorrow { node: self.node }
    }
}

impl<'a, K: KindFor<P>, P> RootBorrow<'a, Node<K, P>> {
    /// Reads the root's component row.
    pub fn data(&self) -> &K::Data {
        &self.node.data
    }

    /// Changes the root's component row through a short borrow.
    pub fn data_mut(&mut self) -> &mut K::Data {
        &mut self.node.data
    }

    /// Gives the component row for the lifetime of the root loan.
    pub fn into_data(self) -> &'a mut K::Data {
        &mut self.node.data
    }

    /// Reads the child stores in their declared order.
    pub fn children<'s>(&'s self) -> <K::Children as ChildViews<'s, P>>::Read
    where
        K::Children: ChildViews<'s, P>,
    {
        self.node.children()
    }

    /// The root node, shared. Generated code splits a loan with it.
    #[doc(hidden)]
    pub fn node_ref(&self) -> &Node<K, P> {
        self.node
    }

    /// The root node, shared for the whole loan. Generated code splits a
    /// loan with it.
    #[doc(hidden)]
    pub fn into_node_ref(self) -> &'a Node<K, P> {
        self.node
    }

    /// Gives disjoint access to the component row and existing child elements.
    pub fn into_parts(self) -> NodeMut<'a, K, P> {
        self.node.view_mut()
    }
}

/// Mutable component data and child access at one node.
///
/// The whole node cannot be replaced through a component loan.
///
/// ```compile_fail,E0614
/// use nitori_driver::structure::{KindFor, Node, NodeMut};
///
/// fn replace<K: KindFor<P>, P>(mut loan: NodeMut<'_, K, P>, replacement: Node<K, P>) {
///     *loan = replacement;
/// }
/// ```
///
/// Code the composition macros generate destructures this type to take the
/// row and the child stores apart. That needs the fields to stay public and
/// the type to have no `Drop`.
pub struct NodeMut<'a, K: KindFor<P>, P> {
    /// The component row.
    pub data: &'a mut K::Data,
    /// Exclusive element access to the child stores.
    pub children: ChildrenMut<'a, K, P>,
    pub(crate) ident: NodeIdent,
}

impl<K: KindFor<P>, P> NodeMut<'_, K, P> {
    /// Borrows the child stores for reading in their declared order.
    pub fn children<'a>(&'a self) -> <K::Children as ChildViews<'a, P>>::Read
    where
        K::Children: ChildViews<'a, P>,
    {
        self.children.borrow()
    }

    /// Borrows this view for a shorter period.
    pub fn reborrow(&mut self) -> NodeMut<'_, K, P> {
        NodeMut {
            data: self.data,
            children: ChildrenMut {
                stores: self.children.stores,
            },
            ident: self.ident,
        }
    }
}

/// Disjoint access to the child stores without structural edits.
pub struct ChildrenMut<'a, K: KindFor<P>, P> {
    pub(crate) stores: &'a mut <K::Children as ChildStores<P>>::Stores,
}

impl<'a, K: KindFor<P>, P> ChildrenMut<'a, K, P> {
    /// Borrows the child stores for reading in their declared order.
    pub fn borrow<'s>(&'s self) -> <K::Children as ChildViews<'s, P>>::Read
    where
        K::Children: ChildViews<'s, P>,
    {
        K::Children::read(self.stores)
    }

    /// Borrows the child stores for reading for the lifetime of the view.
    pub fn into_read(self) -> <K::Children as ChildViews<'a, P>>::Read
    where
        K::Children: ChildViews<'a, P>,
    {
        K::Children::read(self.stores)
    }

    /// Borrows the child stores for reading and writing in their declared order.
    pub fn borrow_mut<'s>(&'s mut self) -> <K::Children as ChildViews<'s, P>>::Write
    where
        K::Children: ChildViews<'s, P>,
    {
        K::Children::write(self.stores)
    }

    /// Gives disjoint child store views for the lifetime of the node view.
    pub fn into_mut(self) -> <K::Children as ChildViews<'a, P>>::Write
    where
        K::Children: ChildViews<'a, P>,
    {
        K::Children::write(self.stores)
    }
}

pub(crate) mod access {
    use super::{ChildStores, KindFor, Node, NodeIdent, NodeMut, RootBorrow};
    use crate::structure::{Address, ChildAddresses, KeyRoute, resolve_stores};

    /// Shared access to a node for route lookup and component wake identity.
    #[doc(hidden)]
    pub trait NodeRead<K: KindFor<P>, P> {
        /// The identity used by the driver to address wakes.
        fn ident(&self) -> NodeIdent;

        /// Resolves a route from this node.
        fn resolve(&self, route: &KeyRoute<K>) -> Option<Address<K>>
        where
            K::Children: ChildAddresses<P>;

        /// The child row, borrowed for shared access only.
        fn shared_stores(&self) -> &<K::Children as ChildStores<P>>::Stores;
    }

    impl<K: KindFor<P>, P, N: NodeRead<K, P>> NodeRead<K, P> for &N {
        fn ident(&self) -> NodeIdent {
            N::ident(self)
        }

        fn resolve(&self, route: &KeyRoute<K>) -> Option<Address<K>>
        where
            K::Children: ChildAddresses<P>,
        {
            N::resolve(self, route)
        }

        fn shared_stores(&self) -> &<K::Children as ChildStores<P>>::Stores {
            N::shared_stores(self)
        }
    }

    impl<K: KindFor<P>, P> NodeRead<K, P> for Node<K, P> {
        fn ident(&self) -> NodeIdent {
            self.ident
        }

        fn resolve(&self, route: &KeyRoute<K>) -> Option<Address<K>>
        where
            K::Children: ChildAddresses<P>,
        {
            resolve_stores(&self.children, route)
        }

        fn shared_stores(&self) -> &<K::Children as ChildStores<P>>::Stores {
            &self.children
        }
    }

    impl<K: KindFor<P>, P> NodeRead<K, P> for RootBorrow<'_, Node<K, P>> {
        fn ident(&self) -> NodeIdent {
            self.node.ident
        }

        fn resolve(&self, route: &KeyRoute<K>) -> Option<Address<K>>
        where
            K::Children: ChildAddresses<P>,
        {
            resolve_stores::<K, P>(&self.node.children, route)
        }

        fn shared_stores(&self) -> &<K::Children as ChildStores<P>>::Stores {
            &self.node.children
        }
    }

    impl<K: KindFor<P>, P> NodeRead<K, P> for NodeMut<'_, K, P> {
        fn ident(&self) -> NodeIdent {
            self.ident
        }

        fn resolve(&self, route: &KeyRoute<K>) -> Option<Address<K>>
        where
            K::Children: ChildAddresses<P>,
        {
            resolve_stores(self.children.stores, route)
        }

        fn shared_stores(&self) -> &<K::Children as ChildStores<P>>::Stores {
            self.children.stores
        }
    }
}

/// The store of the child at `I`, for the parts `P`.
pub trait ChildAt<I, P>: ChildIndex<I, Kind: KindFor<P>> + ChildStores<P> {
    /// The store.
    fn store(stores: &Self::Stores) -> &StoreOf<Self::Storage, Node<Self::Kind, P>>;
    /// The store, exclusive.
    fn store_mut(stores: &mut Self::Stores) -> &mut StoreOf<Self::Storage, Node<Self::Kind, P>>;
}
