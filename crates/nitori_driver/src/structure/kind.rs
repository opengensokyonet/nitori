//! Node kinds and their children.
use nitori_hetero::list::List0;

use super::{Address, ChildStorage, KeyRoute};

/// A kind of node: the kinds of its children.
///
/// A kind names the same children wherever it is used; two structures
/// that need different children use different kinds.
pub trait NodeKind: 'static + Sized {
    /// The children, a canonical list of [`ChildEntry`] types.
    type Children: ChildList;
    /// Why a node of this kind is asked to end, when the one ending it
    /// gives a reason; `()` by default.
    type EndReason: 'static = ();
    /// What the one adding a node of this kind gives it to start from;
    /// `()` by default. Each component takes out what it keeps of it, such
    /// as a value that moves once, and the calls take what is left.
    type Start: 'static = ();
    /// What a node of this kind can be asked to change in its own subtree,
    /// one closed type; `!` by default, for nothing. A request names its
    /// node by key address ([`NodeRequest`](crate::request::NodeRequest)).
    type Request: 'static = !;
    /// What handles the requests of a node of this kind
    /// ([`HandleRequest`](crate::request::HandleRequest)); by default
    /// [`NoRequests`](crate::request::NoRequests), which handles only a
    /// `Request` of `!`. The composition checks that it handles them at
    /// its priority.
    type Handler: 'static = crate::request::NoRequests;
}

/// The kind and the storage kind of the first child of an empty list of
/// children: there is none, and neither has a value.
pub enum NoChild {}
impl NodeKind for NoChild {
    type Children = List0;
    type Start = !;
}
impl super::storage::sealed::Sealed for NoChild {}
impl ChildStorage for NoChild {
    type Key = !;
    type Handle = !;
    type Store<N> = NoStore;
}
/// The store of [`NoChild`]: it keeps nothing.
#[derive(Default)]
pub struct NoStore;
impl<N> super::Store<N, !, !> for NoStore {
    fn insert(&mut self, key: !, _: N) -> Result<!, super::Occupied<N>> {
        match key {}
    }
    fn remove(&mut self, at: !) -> Option<N> {
        match at {}
    }
    fn get(&self, at: !) -> Option<&N> {
        match at {}
    }
    fn get_mut(&mut self, at: !) -> Option<&mut N> {
        match at {}
    }
    fn key(&self, at: !) -> Option<&!> {
        match at {}
    }
    fn find(&self, key: &!) -> Option<!> {
        match *key {}
    }
    fn handles(&self) -> impl Iterator<Item = !> {
        core::iter::empty()
    }
    fn iter_mut<'s>(&'s mut self) -> impl Iterator<Item = (&'s !, &'s mut N)>
    where
        N: 's,
    {
        core::iter::empty()
    }
}

/// An entry in a [`NodeKind::Children`] list: the child's kind and how its
/// parent keeps it. Implemented by [`SlotVec`](super::SlotVec) and
/// [`AtMostOne`](super::AtMostOne).
pub trait ChildEntry: sealed::Sealed + 'static {
    /// The child's kind.
    type Kind: NodeKind;
    /// How the parent keeps children of this kind.
    type Storage: ChildStorage;
}

pub(crate) mod sealed {
    pub trait Sealed {}
}

/// A list of children; the addresses below a node follow from it alone.
pub trait ChildList: 'static {
    /// Which child and its handle, then the address below it: a sum with
    /// one alternative for each child.
    type Addr: Copy + Eq + core::fmt::Debug;
    /// Which child and its key, then the key address below it: a sum with
    /// one alternative for each child.
    type KeyAddr: Clone + PartialEq + 'static;
    /// `addr` with its first `levels` levels (at least one) taken from
    /// `prefix`; `None` when the two go to different children there.
    fn splice(addr: &Self::Addr, prefix: &Self::Addr, levels: usize) -> Option<Self::Addr>;
    /// The kind of the first child ([`NoChild`] for none).
    type HeadKind: NodeKind;
    /// The storage kind of the first child ([`NoChild`] for none).
    type HeadStorage: ChildStorage;
    /// The other children.
    type Tail: ChildList;
    /// The children in the remaining segments.
    #[doc(hidden)]
    type SegmentTail: ChildList;
}
/// The child at the position `I` of a list.
pub trait ChildIndex<I>: ChildList {
    /// Its kind.
    type Kind: NodeKind;
    /// Its storage kind.
    type Storage: ChildStorage;
    /// The address, in the list's terms, of the node at `below` under the
    /// child at `handle`.
    fn inject(
        handle: <Self::Storage as ChildStorage>::Handle,
        below: Address<Self::Kind>,
    ) -> Self::Addr;
    /// The handle and the address below it, when `addr` is under the child
    /// at this position.
    #[allow(clippy::type_complexity)]
    fn project(
        addr: &Self::Addr,
    ) -> Option<(<Self::Storage as ChildStorage>::Handle, Address<Self::Kind>)>;
    /// The key address, in the list's terms, of the node at `below` under
    /// the child kept under `key`.
    fn inject_key(
        key: <Self::Storage as ChildStorage>::Key,
        below: KeyRoute<Self::Kind>,
    ) -> Self::KeyAddr;

    /// The key and remaining route when this child's alternative is active.
    #[allow(clippy::type_complexity)]
    fn project_key(
        addr: &Self::KeyAddr,
    ) -> Option<(&<Self::Storage as ChildStorage>::Key, &KeyRoute<Self::Kind>)>;
}
/// The child of kind `CK` is at the inferred position `I`.
pub trait ChildOfKind<CK, I>: ChildIndex<I, Kind = CK> {}
/// The children of the kind `K`.
pub type ChildrenOf<K> = <K as NodeKind>::Children;
/// The kind of the child at `I` of the list `L`.
pub type KindAt<L, I> = <L as ChildIndex<I>>::Kind;
/// The storage kind of the child at `I` of the list `L`.
pub type StorageAt<L, I> = <L as ChildIndex<I>>::Storage;
/// The key of the child at `I` of the list `L`.
pub type KeyAt<L, I> = <StorageAt<L, I> as ChildStorage>::Key;
/// The handle of the child at `I` of the list `L`.
pub type HandleAt<L, I> = <StorageAt<L, I> as ChildStorage>::Handle;
