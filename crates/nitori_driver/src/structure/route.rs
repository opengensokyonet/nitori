//! Typed routes between node kinds and the keys of their nodes.

use core::marker::PhantomData;

use nitori_hetero::list::{Append, FullList, List, List0, NonEmpty, ToRef, for_list_shapes};

use super::{
    ChildIndex, ChildStorage, KeyAddress, KindAt, NodeKind, OptionStorage, SlotStorage, StorageAt,
};

/// A full key with the key `k` of one more level.
pub trait PushKey<K> {
    /// The longer key.
    type Out;
    /// The longer key, `self` cloned.
    fn push_key(&self, k: K) -> Self::Out;
}
macro_rules! append_key {
    (empty $empty:path) => {
        impl<Key> PushKey<Key> for $empty {
            type Out = nitori_hetero::list::List1<Key>;
            fn push_key(&self, key: Key) -> Self::Out {
                nitori_hetero::list::List1(key, List0)
            }
        }
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($item:ident $field:ident))+
    ) => {
        impl<Key, $($item,)+ $tail: FullList> PushKey<Key> for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Clone + Append<Key>,
        {
            type Out = <Self as Append<Key>>::Output;
            fn push_key(&self, key: Key) -> Self::Out {
                self.clone().append(key)
            }
        }
    };
}
for_list_shapes!(append_key);

/// What a storage kind adds to the full key: nothing for at most one
/// child, the child's key for children by key.
pub trait FkStep<F>: ChildStorage {
    /// The child's full key.
    type Out: Clone + PartialEq + 'static;
    /// The child's full key from its parent's and its own key.
    fn push(parent: &F, key: &Self::Key) -> Self::Out;
}
impl<F: Clone + PartialEq + 'static> FkStep<F> for OptionStorage {
    type Out = F;
    fn push(parent: &F, _: &()) -> F {
        parent.clone()
    }
}
impl<F, K> FkStep<F> for SlotStorage<K>
where
    F: PushKey<K>,
    F::Out: Clone + PartialEq + 'static,
    K: Clone + Eq + 'static,
{
    type Out = F::Out;
    fn push(parent: &F, key: &K) -> F::Out {
        parent.push_key(key.clone())
    }
}

/// Reads one level from the list of references to a full key's items.
pub trait SplitKeyRefs<F>: ChildStorage {
    /// The references for the remaining levels.
    type Rest;
    /// The child's key and the remaining references.
    fn split_key_refs(full: F) -> (Self::Key, Self::Rest);
}

impl<F> SplitKeyRefs<F> for OptionStorage {
    type Rest = F;
    fn split_key_refs(full: F) -> ((), F) {
        ((), full)
    }
}

impl<'a, K: Clone + Eq + 'static, F: NonEmpty<Head = &'a K>> SplitKeyRefs<F> for SlotStorage<K> {
    type Rest = F::Tail;
    fn split_key_refs(full: F) -> (K, Self::Rest) {
        let step = full.pop_head();
        (step.head.clone(), step.tail)
    }
}

/// The kind `L` at or below the kind `Self`, at the route `Route` (a list
/// of positions among children); `I` is inferred.
#[diagnostic::on_unimplemented(
    message = "the structure has no kind `{L}` at or below `{Self}`",
    label = "not a kind of this structure"
)]
pub trait Locate<L, I> {
    /// The positions among children from `Self` down to `L`.
    type Route: List;
}
/// The kind is the one searched from.
pub struct IsSelf;
/// The kind is below one of the children.
pub struct InKid<I>(PhantomData<fn() -> I>);
impl<L: NodeKind> Locate<L, IsSelf> for L {
    type Route = List0;
}
impl<K: NodeKind, L, I> Locate<L, InKid<I>> for K
where
    K::Children: LocateIn<L, I>,
{
    type Route = <K::Children as LocateIn<L, I>>::Route;
}
/// The kind `L` below a list of children.
pub trait LocateIn<L, I> {
    /// The route, from the list's first position.
    type Route: List;
}
/// The address by keys of the node down the route `R` from a node of the
/// kind `K` (`Self` is `(K, R)`), from what is left `F` of its full key.
pub trait AddressOf<F> {
    /// The kind the route leads to.
    type Target: NodeKind;
    /// The address.
    fn address(full: &F) -> KeyAddress<Self::Kind0, Self::Target>;
    /// The kind the route starts at.
    type Kind0: NodeKind;
}
impl<K, R, F, Target> AddressOf<F> for (K, R)
where
    K: NodeKind,
    Target: NodeKind,
    F: 'static + for<'a> ToRef<'a>,
    (K, R): for<'a> AddressFrom<<F as ToRef<'a>>::Output, Kind0 = K, Target = Target>,
{
    type Target = Target;
    type Kind0 = K;
    fn address(full: &F) -> KeyAddress<K, Target> {
        Self::address_from(full.to_ref())
    }
}

trait AddressFrom<F> {
    type Target: NodeKind;
    type Kind0: NodeKind;
    fn address_from(full: F) -> KeyAddress<Self::Kind0, Self::Target>;
}

impl<K: NodeKind> AddressFrom<List0> for (K, List0) {
    type Target = K;
    type Kind0 = K;
    fn address_from(_: List0) -> KeyAddress<K, K> {
        KeyAddress::here()
    }
}

macro_rules! address_from_segment {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $field:ident) $(($item:ident $slot:ident))*
    ) => {
        impl<K: NodeKind, FullKey, J, $($item,)* $tail: FullList, Remaining> AddressFrom<FullKey>
                for (K, $krate::list::$shape<J, $($item,)* $tail>)
        where
            $krate::list::$shape<J, $($item,)* $tail>: NonEmpty<Tail = Remaining>,
            K::Children: ChildIndex<J>,
            StorageAt<K::Children, J>: SplitKeyRefs<FullKey>,
            (KindAt<K::Children, J>, Remaining): AddressFrom<
                    <StorageAt<K::Children, J> as SplitKeyRefs<FullKey>>::Rest,
                    Kind0 = KindAt<K::Children, J>,
                >,
        {
            type Target = <(KindAt<K::Children, J>, Remaining) as AddressFrom<
                <StorageAt<K::Children, J> as SplitKeyRefs<FullKey>>::Rest,
            >>::Target;
            type Kind0 = K;
            fn address_from(full: FullKey) -> KeyAddress<K, Self::Target> {
                let (key, rest) = <StorageAt<K::Children, J> as SplitKeyRefs<FullKey>>::split_key_refs(full);
                KeyAddress::<K, K>::below_at::<J, _>(
                    key,
                    <(KindAt<K::Children, J>, Remaining) as AddressFrom<_>>::address_from(rest),
                )
            }
        }
    };
}
for_list_shapes!(address_from_segment);
