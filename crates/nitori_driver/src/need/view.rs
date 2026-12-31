//! What a need is lent as: positions, the shapes of a result and the
//! member-by-member access every shape gives.
use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List, List0, List1, List7, NonEmpty, for_list_shapes};

use super::MemberNeed;
use crate::driver::ProjectionVec;
use crate::structure::{ChildStorage, OptionStorage, SlotStorage};

/// Where a list of needs is lent: what follows from the structure for each
/// need, so that the view's type comes from the need alone, with the
/// position as a parameter ([`Need::View`]).
///
/// The composition supplies the position where the structure is known;
/// code generic over it takes an opaque parameter and uses
/// only what is declared here. An item a need does not use is
/// [`EmptyPos`].
pub trait Pos: 'static {
    /// The shape of the result of an [`Under`](super::Under): how many
    /// members it has and how they are told apart.
    type Shape: Shape = Single;
    /// The position of what a need wraps: the members' need of an
    /// [`Under`](super::Under), the need taken at the new lend point of an
    /// [`At`](super::At).
    type Inner: Pos = EmptyPos;
    /// The position of the first need of a list.
    type Head: Pos = EmptyPos;
    /// The position of the other needs of a list.
    type Tail: Pos = EmptyPos;
    /// What [`OwnAddress`](super::OwnAddress) is lent as: the address of
    /// the lend point by keys, from the root.
    type Address: 'static = ();
    /// The source of a loan that visits children one at a time.
    #[doc(hidden)]
    type Scope: super::ScopeSource = EmptyPos;
    /// The source retained between short borrows.
    #[doc(hidden)]
    type Branches: super::BranchSource = EmptyPos;
    /// The position of the first child subtree in a balanced branch tree.
    #[doc(hidden)]
    type Branch0: Pos = EmptyPos;
    /// The position of the second child subtree in a balanced branch tree.
    #[doc(hidden)]
    type Branch1: Pos = EmptyPos;
    /// The position of the third child subtree in a balanced branch tree.
    #[doc(hidden)]
    type Branch2: Pos = EmptyPos;
    /// The position of the fourth child subtree in a balanced branch tree.
    #[doc(hidden)]
    type Branch3: Pos = EmptyPos;
}

/// The position of nothing: every item of [`Pos`] unused.
pub struct EmptyPos;
impl Pos for EmptyPos {}

/// A need: what is taken from the tree around a lend point, and the view
/// it is lent as at the position `P`.
///
/// The view's type depends on the need, and on the structure only through
/// `P`, so a call written for any structure names its view from its
/// needs.
pub trait Need: 'static {
    /// The view, borrowed for `'t`, at the position `P`. It can be a
    /// single value, a canonical list, or a named structure.
    type View<'t, P: Pos>;
}

/// The view of the needs `N` at the position `P`, borrowed for `'t`.
pub type View<'t, N, P> = <N as Need>::View<'t, P>;

/// A list tail whose lent view is also a canonical list tail.
#[doc(hidden)]
pub trait FullListNeed: FullList + 'static {
    /// The view projected at the remaining position.
    type FullView<'t, P: Pos>: FullList;
}

macro_rules! list_need {
    (empty $empty:path) => {
        impl Pos for $empty {}

        impl Need for $empty {
            type View<'t, P: Pos> = Self;
        }

        impl MemberNeed for $empty {
            type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self>;
        }

        impl FullListNeed for $empty {
            type FullView<'t, P: Pos> = Self;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        ($first:ident $value:ident) $(($rest:ident $other:ident))*
    ) => {
        impl<$first: Pos, $($rest: Pos,)* $r: FullList + Pos> Pos for
            $krate::list::$shape<$first, $($rest,)* $r>
        where
            Self: NonEmpty<Head = $first, Tail: Pos>,
        {
            type Head = $first;
            type Tail = <Self as NonEmpty>::Tail;
        }

        list_need!(@needs [$krate::list::$shape] [$r] [$first $( $rest )*]);
    };
    (@needs [$krate:ident::list::$shape:ident] [$r:ident] [$($item:ident)+]) => {
        impl<$($item: Need,)+ $r: FullListNeed> Need for
            $krate::list::$shape<$($item,)+ $r>
        {
            type View<'t, P: Pos> = list_need!(
                @views [$krate::list::$shape] [$r, 't, P] [] [$($item)+]
            );
        }

        impl<$($item: Need,)+ $r: FullListNeed> MemberNeed for
            $krate::list::$shape<$($item,)+ $r>
        {
            type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
        }

        list_need!(@full [$krate::list::$shape] [$r] [$($item)+]);
    };
    (@full [$krate:ident::list::List7] [$r:ident] [$($item:ident)+]) => {
        impl<$($item: Need,)+ $r: FullListNeed> FullListNeed for
            $krate::list::List7<$($item,)+ $r>
        {
            type FullView<'t, P: Pos> = <Self as Need>::View<'t, P>;
        }
    };
    (@full [$krate:ident::list::$shape:ident] [$r:ident] [$($item:ident)+]) => {};
    (@views [$krate:ident::list::$shape:ident] [$r:ident, $lt:lifetime, $pos:ty]
        [$($view:ty,)*] [$head:ident $($rest:ident)*]
    ) => {
        list_need!(@views [$krate::list::$shape] [$r, $lt, <$pos as Pos>::Tail]
            [$($view,)* <$head as Need>::View<$lt, <$pos as Pos>::Head>,] [$($rest)*])
    };
    (@views [$krate:ident::list::$shape:ident] [$r:ident, $lt:lifetime, $pos:ty]
        [$($view:ty,)*] []
    ) => {
        $krate::list::$shape<$($view,)* <$r as FullListNeed>::FullView<$lt, $pos>>
    };
}

for_list_shapes!(list_need);

/// The shape of the result of an [`Under`](super::Under), which the
/// structure decides: the anchor itself ([`Single`]), at most one node
/// ([`Optional`]), or nodes told apart by a key ([`Keyed`]).
pub trait Shape: 'static {
    /// What tells the members apart.
    type Key: Clone + PartialEq + 'static;
    /// The result, made of one `V` for each member.
    type Out<'t, V>: Members<V, Key = Self::Key>
    where
        V: 't;
}

/// The members are the anchor itself: the result is a [`SingleView`].
pub struct Single;
impl Shape for Single {
    type Key = ();
    type Out<'t, V>
        = SingleView<V>
    where
        V: 't;
}

/// The result of a [`Single`] shape: the one member's own value.
///
/// It dereferences to the value, and is the one member under the key `()`
/// of [`Members`].
pub struct SingleView<V>(V);
impl<V> SingleView<V> {
    /// Wraps the value of the single member.
    pub fn new(value: V) -> Self {
        Self(value)
    }

    /// The value itself.
    pub fn into_inner(self) -> V {
        self.0
    }
}
impl<V> core::ops::Deref for SingleView<V> {
    type Target = V;
    fn deref(&self) -> &V {
        &self.0
    }
}
impl<V> core::ops::DerefMut for SingleView<V> {
    fn deref_mut(&mut self) -> &mut V {
        &mut self.0
    }
}

/// Every level between the anchor and the members keeps at most one child:
/// the result is there or not.
pub struct Optional;
impl Shape for Optional {
    type Key = ();
    type Out<'t, V>
        = Option<V>
    where
        V: 't;
}

/// At least one level between the anchor and members keeps keyed children.
pub struct Keyed<K>(PhantomData<fn() -> K>);
impl<K: Clone + PartialEq + 'static> Shape for Keyed<K> {
    type Key = K;
    type Out<'t, V>
        = KeyedView<'t, K, V>
    where
        V: 't;
}

/// The members of a result, one by one, whatever its shape: a single
/// result is one member under the key `()`.
pub trait Members<V> {
    /// What tells the members apart.
    type Key;
    /// How many members there are.
    fn len(&self) -> usize;
    /// Whether there is no member.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Every member with its key.
    fn iter<'m>(&'m self) -> impl Iterator<Item = (&'m Self::Key, &'m V)>
    where
        V: 'm;
    /// Every member with its key, exclusive.
    fn iter_mut<'m>(&'m mut self) -> impl Iterator<Item = (&'m Self::Key, &'m mut V)>
    where
        V: 'm;
    /// The member under `key`.
    fn get(&self, key: &Self::Key) -> Option<&V>;
    /// The member under `key`, exclusive.
    fn get_mut(&mut self, key: &Self::Key) -> Option<&mut V>;
}

impl<V> Members<V> for SingleView<V> {
    type Key = ();
    fn len(&self) -> usize {
        1
    }
    fn iter<'m>(&'m self) -> impl Iterator<Item = (&'m (), &'m V)>
    where
        V: 'm,
    {
        core::iter::once((&(), &self.0))
    }
    fn iter_mut<'m>(&'m mut self) -> impl Iterator<Item = (&'m (), &'m mut V)>
    where
        V: 'm,
    {
        core::iter::once((&(), &mut self.0))
    }
    fn get(&self, _: &()) -> Option<&V> {
        Some(&self.0)
    }
    fn get_mut(&mut self, _: &()) -> Option<&mut V> {
        Some(&mut self.0)
    }
}

impl<V> Members<V> for Option<V> {
    type Key = ();
    fn len(&self) -> usize {
        usize::from(self.is_some())
    }
    fn iter<'m>(&'m self) -> impl Iterator<Item = (&'m (), &'m V)>
    where
        V: 'm,
    {
        Option::as_ref(self).into_iter().map(|v| (&(), v))
    }
    fn iter_mut<'m>(&'m mut self) -> impl Iterator<Item = (&'m (), &'m mut V)>
    where
        V: 'm,
    {
        Option::as_mut(self).into_iter().map(|v| (&(), v))
    }
    fn get(&self, _: &()) -> Option<&V> {
        Option::as_ref(self)
    }
    fn get_mut(&mut self, _: &()) -> Option<&mut V> {
        Option::as_mut(self)
    }
}

/// Members told apart by keys: the keys of the levels between the anchor
/// and each member, with what is taken at that member.
///
/// The members are in the order the driver keeps them; finding a key is
/// linear, as it is in the stores.
///
/// This view cannot outlive the loan that supplied it. To keep a
/// copyable value, such as a component waker, copy the value out during
/// the loan.
///
/// ```compile_fail,E0521
/// use nitori_driver::need::{ComponentWaker, KeyedView};
///
/// fn keep(_: KeyedView<'static, u32, ComponentWaker>) {}
/// fn escape(view: KeyedView<'_, u32, ComponentWaker>) {
///     keep(view);
/// }
/// ```
pub struct KeyedView<'t, K, V> {
    // The flag marks the lend point's own branch.
    members: Store<'t, K, V>,
}
// The view does not structurally pin its keys or member values.
impl<K, V> Unpin for KeyedView<'_, K, V> {}

/// The members of a [`KeyedView`], in the order the driver keeps them.
enum Store<'t, K, V> {
    /// Kept by the view itself, as a walk collected them.
    Owned(ProjectionVec<(K, V, bool)>),
    /// Borrowed from the storage of the view it was split from: the first
    /// segment, then the second, which is where the members of the two parts
    /// of [`KeyedView::split_own`] lie.
    Borrowed([&'t mut [(K, V, bool)]; 2]),
}

/// The two parts [`KeyedView::split_own`] cuts a view into, both writable.
///
/// Both are views of the same type as the one they came from, so each can be
/// indexed by key and split again.
pub struct OwnSplit<'s, K, V> {
    /// The members of the lend point's own branch.
    pub own: KeyedView<'s, K, V>,
    /// The other members, in their order without the own branch.
    pub others: KeyedView<'s, K, V>,
}

impl<K, V> KeyedView<'_, K, V> {
    fn from_members(members: impl IntoIterator<Item = (K, V, bool)>) -> Self {
        let mut stored = ProjectionVec::new();
        for member in members {
            stored.push(member);
        }
        Self {
            members: Store::Owned(stored),
        }
    }
    /// The members a walk collected, kept as they are.
    fn from_walk(members: ProjectionVec<(K, V, bool)>) -> Self {
        Self {
            members: Store::Owned(members),
        }
    }
    /// The members in order, as at most two slices.
    fn segments(&self) -> [&[(K, V, bool)]; 2] {
        match &self.members {
            Store::Owned(members) => [&**members, &[]],
            Store::Borrowed([first, second]) => [&**first, &**second],
        }
    }
    /// The members in order, as at most two slices, exclusive.
    fn segments_mut(&mut self) -> [&mut [(K, V, bool)]; 2] {
        match &mut self.members {
            Store::Owned(members) => [&mut **members, &mut []],
            Store::Borrowed([first, second]) => [&mut **first, &mut **second],
        }
    }
    /// The keys of the members.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.segments().into_iter().flatten().map(|(k, _, _)| k)
    }
    /// How many members there are.
    pub fn len(&self) -> usize {
        self.segments().iter().map(|segment| segment.len()).sum()
    }
    /// Whether there are no members.
    pub fn is_empty(&self) -> bool {
        self.segments().iter().all(|segment| segment.is_empty())
    }
    /// Every member with its key.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.segments()
            .into_iter()
            .flatten()
            .map(|(k, v, _)| (k, v))
    }
    /// Every member with its key, exclusive.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.segments_mut()
            .into_iter()
            .flatten()
            .map(|(k, v, _)| (&*k, v))
    }

    /// Cuts the view into the members of the lend point's own branch and
    /// the others, both exclusive.
    ///
    /// A member is in the own branch when it is the lend point, above it or
    /// below it: its kind is the lend point's, or one on the way up or
    /// down from it, and their full keys agree as far as the shorter goes.
    /// The members of a kind beside the lend point's, which is neither, are
    /// none of them in the own branch, whatever their keys.
    ///
    /// The parts borrow the members where they are: nothing is allocated or
    /// copied, and each part keeps the order its members have in this view.
    /// While they live, this view cannot be used. Each part can be split
    /// again; the own part has no others to split off, and the others have
    /// no own branch.
    pub fn split_own(&mut self) -> OwnSplit<'_, K, V> {
        let [first, second] = self.segments_mut();
        let run = own_run(first, second);
        if second.is_empty() {
            return split_slice(first, run);
        }
        if first.is_empty() {
            return split_slice(second, run);
        }

        // With two nonempty segments, the run either meets their boundary
        // or touches an outer end. Otherwise the others need three slices.
        let boundary = first.len();
        if run.start <= boundary && boundary <= run.end {
            let (before, left) = first.split_at_mut(run.start);
            let (right, after) = second.split_at_mut(run.end - boundary);
            OwnSplit::borrowed([left, right], [before, after])
        } else if run.start == 0 {
            let (own, after) = first.split_at_mut(run.end);
            OwnSplit::borrowed([own, &mut []], [after, second])
        } else if run.end == boundary + second.len() {
            let (before, own) = second.split_at_mut(run.start - boundary);
            OwnSplit::borrowed([&mut [], own], [first, before])
        } else {
            debug_assert!(
                false,
                "the others of a keyed view do not fit in two segments"
            );
            // Keep every member if the walk invariant was violated.
            OwnSplit::borrowed([&mut [], &mut []], [first, second])
        }
    }
}

impl<'s, K, V> OwnSplit<'s, K, V> {
    fn borrowed(own: [&'s mut [(K, V, bool)]; 2], others: [&'s mut [(K, V, bool)]; 2]) -> Self {
        Self {
            own: KeyedView {
                members: Store::Borrowed(own),
            },
            others: KeyedView {
                members: Store::Borrowed(others),
            },
        }
    }
}

/// A depth-first walk keeps the own branch in one run. A borrowed view
/// may have a segment boundary inside that run.
fn own_run<K, V>(first: &[(K, V, bool)], second: &[(K, V, bool)]) -> core::ops::Range<usize> {
    let mut members = first.iter().chain(second);
    let Some(start) = members.position(|m| m.2) else {
        let total = first.len() + second.len();
        return total..total;
    };
    let end = start + 1 + members.by_ref().take_while(|m| m.2).count();
    debug_assert!(
        members.all(|m| !m.2),
        "the own branch of a keyed view is not one run of its members",
    );
    start..end
}

/// A freshly collected view has just one slice.
fn split_slice<K, V>(
    members: &mut [(K, V, bool)],
    run: core::ops::Range<usize>,
) -> OwnSplit<'_, K, V> {
    let (before, rest) = members.split_at_mut(run.start);
    let (own, after) = rest.split_at_mut(run.len());
    OwnSplit::borrowed([own, &mut []], [before, after])
}

impl<K: PartialEq, V> KeyedView<'_, K, V> {
    /// The member under `key`.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
    /// The member under `key`, exclusive.
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.iter_mut().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}
impl<K: PartialEq, V> Members<V> for KeyedView<'_, K, V> {
    type Key = K;
    fn len(&self) -> usize {
        KeyedView::len(self)
    }
    fn iter<'m>(&'m self) -> impl Iterator<Item = (&'m K, &'m V)>
    where
        V: 'm,
    {
        KeyedView::iter(self)
    }
    fn iter_mut<'m>(&'m mut self) -> impl Iterator<Item = (&'m K, &'m mut V)>
    where
        V: 'm,
    {
        KeyedView::iter_mut(self)
    }
    fn get(&self, key: &K) -> Option<&V> {
        KeyedView::get(self, key)
    }
    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        KeyedView::get_mut(self, key)
    }
}

/// The storage of a direct child, independently of the order of view declarations.
#[doc(hidden)]
pub trait MemberStorage<K>: crate::structure::NodeKind {
    /// The storage of child kind `K`.
    type Storage: ChildStorage;
}

impl<Parent, Child, I> MemberStorage<Child> for Parent
where
    Parent: crate::structure::NodeKind,
    Parent::Children: crate::call::__pack::FindInKids<
            Child,
            I = crate::structure::AtChild<I, crate::structure::route::IsSelf>,
        > + crate::structure::ChildOfKind<Child, I>,
{
    type Storage = crate::structure::StorageAt<Parent::Children, I>;
}

/// A member route that ends at its anchor.
#[doc(hidden)]
pub struct Here;

/// A member route taking a child edge of storage kind `S` before `Tail`.
#[doc(hidden)]
pub struct Below<S, Tail>(PhantomData<fn() -> (S, Tail)>);

/// The keys and output shape for a plan's route from an anchor to its members.
#[doc(hidden)]
pub trait MemberRoute {
    /// Forms the output of a fixed path with at most one member.
    fn from_single<'t, V>(value: Option<V>) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't;
    /// The keys of the route in anchor-to-member order, skipping unkeyed edges.
    type Keys: MemberKeys;
    /// The shape of the resulting view.
    type Shape: Shape;
    /// Wraps the traversed members in the route's output shape.
    fn collect<'t, V>(
        values: impl IntoIterator<Item = (Self::Keys, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't;
    /// Wraps the members a walk collected in the route's output shape,
    /// reusing their collection where the shape keeps one.
    fn collect_walked<'t, V>(
        values: ProjectionVec<(Self::Keys, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        Self::collect(values)
    }
}

impl MemberRoute for Here {
    fn from_single<'t, V>(value: Option<V>) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        SingleView::new(value.expect("the zero-edge route selects its anchor"))
    }

    type Keys = List0;
    type Shape = Single;

    fn collect<'t, V>(
        values: impl IntoIterator<Item = (List0, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        let mut values = values.into_iter();
        // An empty route selects its live anchor.
        let (_, value, _) = values
            .next()
            .expect("a single member route selects its anchor");
        debug_assert!(values.next().is_none());
        SingleView::new(value)
    }

    fn collect_walked<'t, V>(
        values: ProjectionVec<(List0, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        debug_assert!(values.len() <= 1);
        // An empty route selects its live anchor.
        let (_, value, _) = values
            .into_first()
            .expect("a single member route selects its anchor");
        SingleView::new(value)
    }
}

impl<S: MemberEdge<Tail>, Tail: MemberRoute> MemberRoute for Below<S, Tail> {
    fn from_single<'t, V>(value: Option<V>) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        Self::Keys::from_single(value)
    }

    type Keys = S::Keys;
    type Shape = <Self::Keys as MemberKeys>::Shape;

    fn collect<'t, V>(
        values: impl IntoIterator<Item = (Self::Keys, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        Self::Keys::collect(values)
    }

    fn collect_walked<'t, V>(
        values: ProjectionVec<(Self::Keys, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        Self::Keys::collect_walked(values)
    }
}

impl<S: MemberEdge<Tail>, Tail: MemberRoute> Below<S, Tail> {
    /// Includes the current edge's key if the storage is keyed.
    pub fn prepend_key(key: &S::Key, tail: Tail::Keys) -> <Self as MemberRoute>::Keys {
        S::prepend_key(key, tail)
    }
}

/// Adds a storage edge to a member route.
#[doc(hidden)]
pub trait MemberEdge<Tail: MemberRoute>: ChildStorage {
    /// The keys of the new route.
    type Keys: MemberKeys;
    /// Includes the edge key when the storage is keyed.
    fn prepend_key(key: &Self::Key, tail: Tail::Keys) -> Self::Keys;
}

impl<Tail: MemberRoute> MemberEdge<Tail> for OptionStorage {
    type Keys = Tail::Keys;

    fn prepend_key(_: &(), tail: Tail::Keys) -> Self::Keys {
        tail
    }
}

impl<K: Clone + Eq + 'static, Tail: MemberRoute> MemberEdge<Tail> for SlotStorage<K>
where
    <Tail::Keys as List>::Prepended<K>: MemberKeys,
{
    type Keys = <Tail::Keys as List>::Prepended<K>;

    fn prepend_key(key: &K, tail: Tail::Keys) -> Self::Keys {
        tail.prepend(key.clone())
    }
}

/// A canonical list of the keys on a route below an anchor.
#[doc(hidden)]
pub trait MemberKeys: List {
    /// Forms the output of a fixed path, after the generated plan checks the shape.
    fn from_single<'t, V>(_: Option<V>) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        unreachable!("a keyed path must use its keyed projection")
    }

    /// The output shape when this list describes a nonempty route.
    type Shape: Shape;
    /// Wraps the traversed members, using a bare key for a single keyed edge.
    fn collect<'t, V>(
        values: impl IntoIterator<Item = (Self, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't;
    /// Wraps the members a walk collected, reusing their collection.
    fn collect_walked<'t, V>(
        values: ProjectionVec<(Self, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        Self::collect(values)
    }
}

impl MemberKeys for List0 {
    type Shape = Optional;

    fn from_single<'t, V>(value: Option<V>) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        value
    }

    fn collect<'t, V>(
        values: impl IntoIterator<Item = (Self, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        let mut values = values.into_iter();
        let value = values.next().map(|(_, value, _)| value);
        debug_assert!(values.next().is_none());
        value
    }

    fn collect_walked<'t, V>(
        values: ProjectionVec<(Self, V, bool)>,
    ) -> <Self::Shape as Shape>::Out<'t, V>
    where
        V: 't,
    {
        debug_assert!(values.len() <= 1);
        values.into_first().map(|(_, value, _)| value)
    }
}

impl<K: Clone + PartialEq + 'static> MemberKeys for List1<K> {
    type Shape = Keyed<K>;

    fn collect<'t, V>(values: impl IntoIterator<Item = (Self, V, bool)>) -> KeyedView<'t, K, V>
    where
        V: 't,
    {
        KeyedView::from_members(
            values
                .into_iter()
                .map(|(List1(key, List0), value, own)| (key, value, own)),
        )
    }

    fn collect_walked<'t, V>(values: ProjectionVec<(Self, V, bool)>) -> KeyedView<'t, K, V>
    where
        V: 't,
    {
        KeyedView::from_walk(values.map(|(List1(key, List0), value, own)| (key, value, own)))
    }
}

macro_rules! multiple_member_keys {
    (empty $empty:path) => {};
    (segment $krate:ident::list::List1; $r:ident $tail:ident; ($first:ident $value:ident)) => {
        // A List1 segment can precede a full segment.
        multiple_member_keys!(@impl [Head, A, B, C, D, E, F, G, $r: FullList]
            [List1<Head, List7<A, B, C, D, E, F, G, $r>>]);
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        $(($item:ident $value:ident))+
    ) => {
        multiple_member_keys!(@impl [$($item,)+ $r: FullList]
            [$krate::list::$shape<$($item,)+ $r>]);
    };
    (@impl [$($param:tt)*] [$keys:ty]) => {
        impl<$($param)*> MemberKeys for $keys
        where
            Self: Clone + PartialEq + 'static,
        {
            type Shape = Keyed<Self>;

            fn collect<'t, V>(values: impl IntoIterator<Item = (Self, V, bool)>) -> KeyedView<'t, Self, V> where V: 't {
                KeyedView::from_members(values)
            }

            fn collect_walked<'t, V>(values: ProjectionVec<(Self, V, bool)>) -> KeyedView<'t, Self, V> where V: 't {
                KeyedView::from_walk(values)
            }
        }
    };
}

for_list_shapes!(multiple_member_keys);

#[cfg(test)]
mod list_tests {
    use core::marker::PhantomData;

    use nitori_hetero::list::{List, list, list_pat};

    use super::*;
    use crate::need::{Mut, OwnAddress, Ref};

    struct AddressPos<T>(PhantomData<T>);
    impl<T: 'static> Pos for AddressPos<T> {
        type Address = T;
    }

    #[test]
    fn member_keys_keep_the_whole_route_across_segments() {
        type Edge<T> = Below<SlotStorage<u8>, T>;
        type OneSegment = Edge<Edge<Edge<Edge<Edge<Edge<Edge<Here>>>>>>>;
        type Route = Edge<Below<OptionStorage, OneSegment>>;

        let tail = list![2u8, 3u8, 4u8, 5u8, 6u8, 7u8, 8u8];
        let tail = Below::<OptionStorage, OneSegment>::prepend_key(&(), tail);
        let keys = Route::prepend_key(&1u8, tail);
        let view = Route::collect([(keys, "member", true)]);

        assert_eq!(
            view.get(&list![1u8, 2u8, 3u8, 4u8, 5u8, 6u8, 7u8, 8u8]),
            Some(&"member"),
        );
    }

    #[test]
    fn list_view_carries_positions_across_segments() {
        type Needs = List![
            Ref<u8>,
            OwnAddress,
            OwnAddress,
            Mut<u16>,
            Ref<u8>,
            Ref<u8>,
            Ref<u8>,
            Ref<u8>,
            OwnAddress,
        ];
        type Position = List![
            EmptyPos,
            AddressPos<u16>,
            AddressPos<u32>,
            EmptyPos,
            EmptyPos,
            EmptyPos,
            EmptyPos,
            EmptyPos,
            AddressPos<u64>,
        ];

        let shared = 2u8;
        let mut exclusive = 3u16;
        let view: View<'_, Needs, Position> = list![
            &shared,
            5u16,
            7u32,
            &mut exclusive,
            &shared,
            &shared,
            &shared,
            &shared,
            11u64,
        ];
        let list_pat![shared, before, after, exclusive_ref, _, _, _, _, last] = view;
        *exclusive_ref += u16::from(*shared);
        assert_eq!((exclusive, before, after, last), (5, 5, 7, 11));
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::marker::PhantomPinned;

    use super::{KeyedView, OwnSplit, Store};

    #[test]
    fn keyed_view_does_not_pin_its_members() {
        fn assert_unpin<T: Unpin>() {}
        assert_unpin::<KeyedView<'_, PhantomPinned, PhantomPinned>>();
    }

    fn view(members: &[(u8, u32, bool)]) -> KeyedView<'static, u8, u32> {
        KeyedView::from_members(members.iter().copied())
    }

    fn keys(view: &KeyedView<'_, u8, u32>) -> Vec<u8> {
        view.keys().copied().collect()
    }

    fn values(view: &KeyedView<'_, u8, u32>) -> Vec<u32> {
        view.iter().map(|(_, value)| *value).collect()
    }

    #[test]
    fn split_own_cuts_the_run_and_keeps_the_order_of_the_others() {
        let mut view = view(&[
            (1, 10, false),
            (2, 20, false),
            (3, 30, true),
            (4, 40, true),
            (5, 50, false),
        ]);
        let OwnSplit { own, others } = view.split_own();
        assert_eq!((keys(&own), own.len()), (vec![3, 4], 2));
        assert_eq!((keys(&others), others.len()), (vec![1, 2, 5], 3));
        assert_eq!(values(&others), [10, 20, 50]);
        assert_eq!(others.get(&5), Some(&50));
        assert_eq!(others.get(&3), None);
        // The view is whole again once the parts are done.
        assert_eq!(keys(&view), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn split_own_at_the_ends_and_with_no_own_member() {
        let mut at_start = view(&[(1, 10, true), (2, 20, false)]);
        let OwnSplit { own, others } = at_start.split_own();
        assert_eq!((keys(&own), keys(&others)), (vec![1], vec![2]));
        let mut at_end = view(&[(1, 10, false), (2, 20, true)]);
        let OwnSplit { own, others } = at_end.split_own();
        assert_eq!((keys(&own), keys(&others)), (vec![2], vec![1]));
        let mut none = view(&[(1, 10, false), (2, 20, false)]);
        let OwnSplit { own, others } = none.split_own();
        assert_eq!((own.is_empty(), keys(&others)), (true, vec![1, 2]));
        let mut all = view(&[(1, 10, true), (2, 20, true)]);
        let OwnSplit { own, others } = all.split_own();
        assert_eq!((keys(&own), others.is_empty()), (vec![1, 2], true));
        let mut empty = view(&[]);
        let OwnSplit { own, others } = empty.split_own();
        assert!(own.is_empty() && others.is_empty());
    }

    #[test]
    fn both_parts_are_writable() {
        let mut view = view(&[
            (1, 10, false),
            (2, 20, true),
            (3, 30, false),
            (4, 40, false),
        ]);
        {
            let OwnSplit {
                mut own,
                mut others,
            } = view.split_own();
            *own.get_mut(&2).unwrap() += 1;
            *others.get_mut(&1).unwrap() += 2;
            *others.get_mut(&4).unwrap() += 3;
            for (_, value) in others.iter_mut() {
                *value += 100;
            }
            assert!(own.get_mut(&1).is_none());
        }
        assert_eq!(values(&view), [112, 21, 130, 143]);
    }

    #[test]
    fn the_parts_split_again() {
        let mut view = view(&[(1, 10, false), (2, 20, true), (3, 30, true), (4, 40, false)]);
        let OwnSplit {
            mut own,
            mut others,
        } = view.split_own();
        {
            let again = own.split_own();
            assert_eq!(keys(&again.own), [2, 3]);
            assert!(again.others.is_empty());
        }
        {
            let again = others.split_own();
            assert!(again.own.is_empty());
            assert_eq!(keys(&again.others), [1, 4]);
        }
        // A part split into two segments splits again into the same.
        let OwnSplit {
            own: inner,
            others: rest,
        } = others.split_own();
        assert_eq!((keys(&inner), keys(&rest)), (vec![], vec![1, 4]));
        let OwnSplit {
            own: again,
            others: nothing,
        } = own.split_own();
        assert_eq!((keys(&again), nothing.len()), (vec![2, 3], 0));
    }

    #[test]
    fn a_run_across_the_two_segments_is_cut_in_two_and_two() {
        let mut members = [
            (1u8, 10u32, false),
            (2, 20, true),
            (3, 30, true),
            (4, 40, false),
        ];
        let (head, tail) = members.split_at_mut(2);
        let mut view = KeyedView {
            members: Store::Borrowed([head, tail]),
        };
        let OwnSplit {
            mut own,
            mut others,
        } = view.split_own();
        assert_eq!((keys(&own), keys(&others)), (vec![2, 3], vec![1, 4]));
        *own.get_mut(&3).unwrap() += 1;
        *others.get_mut(&4).unwrap() += 1;
        assert_eq!(others.get(&1), Some(&10));
        assert_eq!(
            (values(&own), values(&others)),
            (vec![20, 31], vec![10, 41])
        );
    }

    #[test]
    fn every_run_in_two_pairs_keeps_order_and_writes_in_place() {
        // A pair cannot contain a run with leftovers on both sides.
        for start in 0..=4 {
            for end in start..=4 {
                let run = start..end;
                let mut members = [0, 1, 2, 3].map(|key| (key, 0, run.contains(&key)));
                let (head, tail) = members.split_at_mut(2);
                let mut view = KeyedView {
                    members: Store::Borrowed([head, tail]),
                };
                let OwnSplit {
                    mut own,
                    mut others,
                } = view.split_own();
                assert_eq!(keys(&own), run.clone().collect::<Vec<_>>());
                assert_eq!(keys(&others), (0..start).chain(end..4).collect::<Vec<_>>());
                for (_, value) in own.split_own().own.iter_mut() {
                    *value = 1;
                }
                for (_, value) in others.split_own().others.iter_mut() {
                    *value = 2;
                }
                for (key, value, _) in members {
                    assert_eq!(value, if run.contains(&key) { 1 } else { 2 });
                }
            }
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "not one run")]
    fn a_member_of_the_own_branch_after_the_run_is_caught_in_debug() {
        let mut view = view(&[(1, 10, true), (2, 20, false), (3, 30, true)]);
        let _ = view.split_own();
    }
}
