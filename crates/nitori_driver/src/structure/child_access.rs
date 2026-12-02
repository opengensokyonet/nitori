//! Element access to a live node's child store.

use super::{ChildStorage, ChildStores, KindFor, Node, NodeMut, OptionStorage, Store, StoreOf};

/// Shared access to one kind of child under a node.
pub struct ChildRef<'a, S: ChildStorage, K: KindFor<P>, P> {
    pub(crate) store: &'a StoreOf<S, Node<K, P>>,
}

impl<S: ChildStorage, K: KindFor<P>, P> Copy for ChildRef<'_, S, K, P> {}
impl<S: ChildStorage, K: KindFor<P>, P> Clone for ChildRef<'_, S, K, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, S: ChildStorage, K: KindFor<P>, P> ChildRef<'a, S, K, P> {
    /// The handle of the child kept under this key.
    pub fn find(self, key: &S::Key) -> Option<S::Handle> {
        self.store.find(key)
    }

    /// The key of the child at this handle.
    pub fn key(self, at: S::Handle) -> Option<&'a S::Key> {
        self.store.key(at)
    }

    /// The child at this handle.
    pub fn get(self, at: S::Handle) -> Option<&'a Node<K, P>> {
        self.store.get(at)
    }

    /// Advances a child scope cursor to the next live key.
    #[doc(hidden)]
    pub fn next_key(self, slot: &mut usize) -> Option<&'a S::Key> {
        self.store.next_key(slot)
    }

    /// The handles of the children in storage order.
    pub fn handles(self) -> impl Iterator<Item = S::Handle> + 'a
    where
        P: 'a,
    {
        self.store.handles()
    }

    /// The children with their keys in storage order.
    pub fn iter(self) -> impl Iterator<Item = (&'a S::Key, &'a Node<K, P>)>
    where
        P: 'a,
        <K::Children as ChildStores<P>>::Stores: 'a,
    {
        self.store.iter()
    }
}

impl<'a, K: KindFor<P>, P> ChildRef<'a, OptionStorage, K, P> {
    /// The only child, when present.
    pub fn as_ref(self) -> Option<&'a Node<K, P>> {
        self.get(())
    }
}

/// Exclusive element access to one kind of child under a node.
///
/// The view can change component data and read keys. The driver retains
/// the stores themselves so that its node and call tables stay in sync.
///
/// An exclusive view of a single child cannot take the node out of its slot.
///
/// ```compile_fail,E0599
/// use nitori_driver::structure::{AtMostOne, ChildEntry, ChildMut, KindFor};
///
/// fn remove<K: KindFor<P>, P>(mut child: ChildMut<'_, <AtMostOne<K> as ChildEntry>::Storage, K, P>) {
///     child.take();
/// }
/// ```
pub struct ChildMut<'a, S: ChildStorage, K: KindFor<P>, P> {
    pub(crate) store: &'a mut StoreOf<S, Node<K, P>>,
}

impl<'a, S: ChildStorage, K: KindFor<P>, P: 'a> ChildMut<'a, S, K, P> {
    /// Borrows this view for a shorter period.
    pub fn reborrow(&mut self) -> ChildMut<'_, S, K, P> {
        ChildMut { store: self.store }
    }

    /// Borrows the children for reading.
    pub fn borrow(&self) -> ChildRef<'_, S, K, P> {
        ChildRef { store: self.store }
    }

    /// Gives shared access for the original lifetime.
    pub fn into_read(self) -> ChildRef<'a, S, K, P> {
        ChildRef { store: self.store }
    }

    /// The handle of the child kept under this key.
    pub fn find(&self, key: &S::Key) -> Option<S::Handle> {
        self.borrow().find(key)
    }

    /// The key of the child at this handle.
    pub fn key(&self, at: S::Handle) -> Option<&S::Key> {
        self.borrow().key(at)
    }

    /// The child at this handle.
    pub fn get(&self, at: S::Handle) -> Option<&Node<K, P>> {
        self.borrow().get(at)
    }

    /// The children with their keys in storage order.
    pub fn iter<'s>(&'s self) -> impl Iterator<Item = (&'s S::Key, &'s Node<K, P>)>
    where
        P: 's,
        <K::Children as ChildStores<P>>::Stores: 's,
    {
        self.borrow().iter()
    }

    /// Exclusive access to the child at this handle.
    pub fn get_mut(self, at: S::Handle) -> Option<NodeMut<'a, K, P>> {
        self.store.get_mut(at).map(Node::view_mut)
    }

    /// Exclusive access to the child kept under this key.
    pub fn get_key_mut(self, key: &S::Key) -> Option<NodeMut<'a, K, P>> {
        let at = self.find(key)?;
        self.get_mut(at)
    }

    /// Exclusive views of the children with their keys in storage order.
    pub fn iter_mut(self) -> impl Iterator<Item = (&'a S::Key, NodeMut<'a, K, P>)>
    where
        P: 'a,
        <K::Children as ChildStores<P>>::Stores: 'a,
    {
        self.store
            .iter_mut()
            .map(|(key, node)| (key, node.view_mut()))
    }
}

impl<'a, K: KindFor<P>, P: 'a> ChildMut<'a, OptionStorage, K, P> {
    /// The only child, when present.
    pub fn as_ref(&self) -> Option<&Node<K, P>> {
        self.get(())
    }

    /// Exclusive access to the only child, when present.
    pub fn as_mut(self) -> Option<NodeMut<'a, K, P>> {
        self.get_mut(())
    }
}
