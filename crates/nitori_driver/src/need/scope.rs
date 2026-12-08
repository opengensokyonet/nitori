//! Short successive loans of the children kept under one anchor.

use alloc::borrow::Cow;
use core::{iter, marker::PhantomData};

use crate::{
    call::{Composition, ContextOf, RootMut, RootOf},
    structure::{ChildStorage, KeyAddress, NodeKind},
};

use super::{EmptyPos, MemberStorage, Need, Pos, View};

/// Lends each child of an anchor in turn, letting successive loans
/// borrow the same ancestor exclusively.
///
/// `A` selects the unique anchor on the current path. `B` selects a
/// direct child kind by its component. `N` is borrowed from each child
/// as the lending point. Only one such loan is live at a time. Declare
/// the scope as the only input, with the fields for each step in `N`.
pub struct EachChild<A, B, N>(
    PhantomData<fn() -> A>,
    PhantomData<fn() -> B>,
    PhantomData<fn() -> N>,
);

impl<A: 'static, B: 'static, N: Need> Need for EachChild<A, B, N> {
    type View<'t, P: Pos> = Scope<'t, N, P>;
}

/// The source of a generated child scope.
#[doc(hidden)]
pub trait ScopeSource: 'static {
    /// The key of a child.
    type Key: Clone + 'static;
    /// The borrow that the scope holds between steps.
    type State<'t>;
}

impl ScopeSource for EmptyPos {
    type Key = ();
    type State<'t> = ();
}

/// The inputs retained while lending one child at a time.
#[doc(hidden)]
pub struct ScopeState<'t, Q: Composition, K: NodeKind> {
    /// The node tree.
    pub root: RootMut<'t, Q>,
    /// The chosen anchor. A reborrowed state shares its parent's anchor
    /// instead of copying the keys.
    pub anchor: Cow<'t, KeyAddress<RootOf<Q>, K>>,
    /// The context of the current loan.
    pub context: &'t mut ContextOf<Q>,
}

impl<'t, Q: Composition, K: NodeKind> ScopeState<'t, Q, K> {
    /// A state that keeps an anchor built for it.
    #[inline]
    pub fn owned(
        root: RootMut<'t, Q>,
        context: &'t mut ContextOf<Q>,
        anchor: KeyAddress<RootOf<Q>, K>,
    ) -> Self {
        Self {
            root,
            anchor: Cow::Owned(anchor),
            context,
        }
    }
}

/// The generated position of a child scope.
#[doc(hidden)]
pub struct ChildScopePosition<Q, K, B, P>(
    PhantomData<Q>,
    PhantomData<K>,
    PhantomData<B>,
    PhantomData<P>,
);

impl<Q: Composition, K: MemberStorage<B>, B: NodeKind, P: Pos> Pos
    for ChildScopePosition<Q, K, B, P>
{
    type Inner = P;
    type Scope = Self;
}
impl<Q: Composition, K: MemberStorage<B>, B: NodeKind, P: Pos> ScopeSource
    for ChildScopePosition<Q, K, B, P>
{
    type Key = <K::Storage as ChildStorage>::Key;
    type State<'t> = ScopeState<'t, Q, K>;
}

type Key<P> = <<P as Pos>::Scope as ScopeSource>::Key;
type State<'t, P> = <<P as Pos>::Scope as ScopeSource>::State<'t>;
type NextKey<'t, P> = for<'s> fn(&'s State<'t, P>, &mut usize) -> Option<&'s Key<P>>;
type FindKey<'t, P> = for<'s> fn(&'s State<'t, P>, &Key<P>) -> Option<&'s Key<P>>;
type LendChild<'t, N, P> =
    for<'s> fn(&'s mut State<'t, P>, &Key<P>) -> View<'s, N, <P as Pos>::Inner>;

/// The children of an anchor, borrowed one at a time.
///
/// Each view is only live during its callback. The next invocation can
/// borrow the same ancestor and see the effects of the previous one.
pub struct Scope<'t, N: Need, P: Pos> {
    state: State<'t, P>,
    next_key: NextKey<'t, P>,
    find_key: FindKey<'t, P>,
    lend: LendChild<'t, N, P>,
}

impl<'t, N: Need, P: Pos> Scope<'t, N, P> {
    /// Attaches the generated traversal and member projection.
    #[doc(hidden)]
    pub fn new(
        state: State<'t, P>,
        next_key: NextKey<'t, P>,
        find_key: FindKey<'t, P>,
        lend: LendChild<'t, N, P>,
    ) -> Self {
        Self {
            state,
            next_key,
            find_key,
            lend,
        }
    }

    /// The keys of the children, in storage order.
    pub fn keys(&self) -> impl Iterator<Item = &Key<P>> {
        let mut cursor = 0;
        iter::from_fn(move || (self.next_key)(&self.state, &mut cursor))
    }

    /// Borrows the child kept under `key` and returns `Some` with the result of `f`.
    ///
    /// Returns `None` without calling `f` if the key is absent. As with
    /// [`for_each_mut`](Self::for_each_mut), the loan ends when the callback
    /// returns. You can use the two methods in either order on the same scope.
    ///
    /// The lookup follows the path to the anchor and uses the child store's
    /// key lookup. In that store, finding a child takes constant time for
    /// [`AtMostOne`](crate::structure::AtMostOne) and is linear in the number
    /// of slots for [`SlotVec`](crate::structure::SlotVec).
    pub fn with_key<R>(
        &mut self,
        key: &Key<P>,
        f: impl for<'m> FnOnce(View<'m, N, P::Inner>) -> R,
    ) -> Option<R> {
        // Use the stored key for the loan, just as for_each_mut does.
        let key = (self.find_key)(&self.state, key)?.clone();
        Some(f((self.lend)(&mut self.state, &key)))
    }

    /// Runs `f` on each child in storage order, releasing each loan before
    /// borrowing the next. There are no callbacks when the store is empty.
    pub fn for_each_mut(&mut self, mut f: impl for<'m> FnMut(&Key<P>, View<'m, N, P::Inner>)) {
        let mut cursor = 0;
        while let Some(key) = (self.next_key)(&self.state, &mut cursor).cloned() {
            f(&key, (self.lend)(&mut self.state, &key));
        }
    }
}
