//! What a need is lent as: positions, the shapes of a result and the
//! member-by-member access every shape gives.
#[cfg(test)]
use alloc::vec::Vec;

use nitori_hetero::list::{FullList, NonEmpty, for_list_shapes};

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
/// ([`Optional`]).
pub trait Shape: 'static {
    /// What tells the members apart.
    type Key: Clone + PartialEq + 'static;
    /// The result, made of one `V` for each member.
    type Out<V>: Members<V, Key = Self::Key>;
}

/// The members are the anchor itself: the result is a [`SingleView`].
pub struct Single;
impl Shape for Single {
    type Key = ();
    type Out<V> = SingleView<V>;
}

/// The result of a [`Single`] shape: the one member's own value.
///
/// It dereferences to the value, and is the one member under the key `()`
/// of [`Members`].
pub struct SingleView<V>(V);
impl<V> SingleView<V> {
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
    type Out<V> = Option<V>;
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
#[cfg(test)]
pub(crate) struct KeyedView<K, V> {
    members: Vec<(K, V)>,
    /// For each member, whether it is in the lend point's own branch.
    own: Vec<bool>,
}
#[cfg(test)]
impl<K, V> KeyedView<K, V> {
    /// A view of `members`, none of them under the same key, each with
    /// whether it is in the lend point's own branch.
    pub(crate) fn new(members: Vec<(K, V, bool)>) -> Self {
        let (members, own) = members.into_iter().map(|(k, v, o)| ((k, v), o)).unzip();
        Self { members, own }
    }
    /// The keys of the members.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.members.iter().map(|(k, _)| k)
    }
    /// How many members there are.
    pub fn len(&self) -> usize {
        self.members.len()
    }
    /// Every member with its key.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.members.iter().map(|(k, v)| (k, v))
    }
    /// Every member with its key, exclusive.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.members.iter_mut().map(|(k, v)| (&*k, v))
    }
    /// The members of the lend point's own branch, exclusive, and the
    /// others, shared.
    ///
    /// A member is in the own branch when it is the lend point, above it or
    /// below it: its kind is the lend point's, or one on the way up or
    /// down from it, and their full keys agree as far as the shorter goes.
    /// The members of a kind beside the lend point's, which is neither, are
    /// none of them in the own branch, whatever their keys.
    #[allow(clippy::type_complexity)]
    pub fn split_own(&mut self) -> (KeyedView<K, &mut V>, KeyedView<K, &V>)
    where
        K: Clone,
    {
        let (mut own, mut rest) = (Vec::new(), Vec::new());
        for ((k, v), &o) in self.members.iter_mut().zip(&self.own) {
            if o {
                own.push((k.clone(), v, true));
            } else {
                rest.push((k.clone(), &*v, false));
            }
        }
        (KeyedView::new(own), KeyedView::new(rest))
    }
}
#[cfg(test)]
impl<K: PartialEq, V> KeyedView<K, V> {
    /// The member under `key`.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.members.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    /// The member under `key`, exclusive.
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.members
            .iter_mut()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
}
#[cfg(test)]
impl<K: PartialEq, V> Members<V> for KeyedView<K, V> {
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
