//! What a composition reads off its structure: every kind, where each is,
//! that none is at two places, the calls and components of each kind, and
//! a request box for each kind.
use alloc::vec::Vec;

use nitori_hetero::list::{FullList, List, List0, NonEmpty, for_list_shapes};

pub use crate::react::selection::{AllKinds, KidKinds};
use crate::{
    driver::context::RequestList,
    id::{False, NumberEq, Numbered, True},
    request::NodeRequest,
    structure::{
        KeyRoute, NodeKind,
        route::{InKid, IsSelf},
    },
};

/// The declared view kinds, in the same order as the tree's kinds.
#[diagnostic::on_unimplemented(
    message = "`views` must list the node kinds in tree preorder",
    note = "expected kind order: `{Expected}`",
    note = "list the root first, then each child's whole subtree in `NodeKind::Children` order"
)]
pub trait ViewsInPreorder<Expected> {
    /// Checks the order when the composition is compiled.
    const CHECK: () = ();
}
impl<Kinds> ViewsInPreorder<Kinds> for Kinds {}

// ------------------------------------------------------------------ where a kind is

/// Where the kind `K` is at or below the kind `Self`, found by the kinds'
/// numbers: `Il` is the way down to it a lending takes.
pub trait FindKind<K> {
    /// The way down.
    type Il;
}
impl<S: NodeKind + Numbered, K: Numbered> FindKind<K> for S
where
    S::Number: NumberEq<K::Number>,
    <S::Number as NumberEq<K::Number>>::Out: FindAt<S, K>,
{
    type Il = <<S::Number as NumberEq<K::Number>>::Out as FindAt<S, K>>::Il;
}
/// The way down to `K` from `S`, `Self` saying whether `S` is `K`.
pub trait FindAt<S, K> {
    /// The way down.
    type Il;
}
impl<S, K> FindAt<S, K> for True {
    type Il = IsSelf;
}
impl<S: NodeKind, K> FindAt<S, K> for False
where
    S::Children: FindInKids<K>,
{
    type Il = InKid<<S::Children as FindInKids<K>>::I>;
}
/// The way down to `K` below a list of children: under the first child
/// that has it at or below it.
pub trait FindInKids<K> {
    /// The way down, from the list's first position.
    type I;
}
/// Whether the kind `K` is at or below the kind `Self`: [`True`] or
/// [`False`].
pub trait HasKind<K> {
    /// The answer.
    type Out;
}
impl<S: AllKinds, K> HasKind<K> for S
where
    S::Kinds: AnyIs<K>,
{
    type Out = <S::Kinds as AnyIs<K>>::Out;
}
/// Whether one of the kinds `Self` is `K`.
pub trait AnyIs<K> {
    /// The answer.
    type Out;
}
impl<K, Parts: AnyIs<K>, Layout> AnyIs<K> for crate::structure::PartsWithRows<Parts, Layout> {
    type Out = Parts::Out;
}

/// `Self` or `B`.
pub trait Or<B> {
    /// The answer.
    type Out;
}
impl<B> Or<B> for True {
    type Out = True;
}
impl<B> Or<B> for False {
    type Out = B;
}

// ------------------------------------------------------------------ one place each

/// Every kind of the list `Self` is in it once: the kinds of a structure
/// are each at one place.
pub trait KindsOnce {}
macro_rules! kinds_once {
    (empty $empty:path) => {
        impl KindsOnce for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $head:ident) $(($kind:ident $field:ident))*
    ) => {
        impl<$first: Numbered, $($kind,)* $tail: FullList> KindsOnce
            for $krate::list::$shape<$first, $($kind,)* $tail>
        where
            <Self as NonEmpty>::Tail: KindsOnce + KindNotIn<$first>,
        {}
    };
}
for_list_shapes!(kinds_once);
/// The kind `K` is none of the kinds `Self`.
pub(crate) trait KindNotIn<K> {}
impl<K, L: AnyIs<K, Out: OtherKind<K>>> KindNotIn<K> for L {}
/// Another kind than `K`: [`False`] only.
#[diagnostic::on_unimplemented(
    message = "the node kind `{K}` is at two places of the structure",
    label = "`{K}` comes again",
    note = "a kind names the same children wherever it is used, and the lend points and the requests of a structure are told apart by kind: give each place its own kind"
)]
pub trait OtherKind<K> {}
impl<K> OtherKind<K> for False {}

// ------------------------------------------------------------------ lists

/// A list of types as what follows its first item: an empty list is
/// followed by itself.
pub trait ListRest {
    /// What follows the first item.
    type Rest: ListRest;
    /// The list after this segment.
    type SegmentRest: ListRest;
}
impl ListRest for List0 {
    type Rest = Self;
    type SegmentRest = Self;
}

macro_rules! list_metadata {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($kind:ident $field:ident))+
    ) => {
        impl<$($kind,)+ $tail: FullList + ListRest> ListRest for $krate::list::$shape<$($kind,)+ $tail>
        where
            <Self as NonEmpty>::Tail: ListRest,
        {
            type Rest = <Self as NonEmpty>::Tail;
            type SegmentRest = $tail;
        }
    };
}

for_list_shapes!(list_metadata);

/// The calls of a list of parts `Self` of the composition of the parts
/// `L` at the kind `K`: every part's calls there, in the order of the
/// parts.
pub trait PartsCalls<K, L> {
    /// The kinds of calls.
    type Calls: List + ListRest;
}
impl<K, L, Parts: PartsCalls<K, L>, Layout> PartsCalls<K, L>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    type Calls = Parts::Calls;
}

/// The component `C` in the share of the part `O`.
pub struct Comp<O, C>(core::marker::PhantomData<fn() -> (O, C)>);
/// The components `Self` of the part `O`, each as a [`Comp`].
pub trait InPart<O>: List {
    /// The list of components, with their owners.
    type Out: List + ListRest;
}

#[doc(hidden)]
pub trait FullInPart<O>: FullList + InPart<O, Out: FullList> {}

macro_rules! components_with_owner {
    (empty $empty:path) => {
        impl<Owner> InPart<Owner> for $empty {
            type Out = Self;
        }
        impl<Owner> FullInPart<Owner> for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        $(($item:ident $field:ident))+
    ) => {
        impl<Owner, $($item,)+ $tail: FullInPart<Owner>> InPart<Owner>
            for $krate::list::$shape<$($item,)+ $tail>
        where
            $krate::list::$shape<$(Comp<Owner, $item>,)+ $tail::Out>: ListRest,
        {
            type Out = $krate::list::$shape<$(Comp<Owner, $item>,)+ $tail::Out>;
        }
        components_with_owner!(@full [$krate $shape] [$tail] [$($item),+]);
    };
    (@full [$krate:ident List7] [$tail:ident] [$($item:ident),+]) => {
        impl<Owner, $($item,)+ $tail: FullInPart<Owner>> FullInPart<Owner>
            for $krate::list::List7<$($item,)+ $tail>
        where
            Self: InPart<Owner, Out: FullList>,
        {}
    };
    (@full [$krate:ident $shape:ident] [$tail:ident] [$($item:ident),+]) => {};
}
for_list_shapes!(components_with_owner);

/// The components of a list of parts `Self` of the composition of the
/// parts `L` at the kind `K`, each as a [`Comp`], in the order of the
/// parts.
pub trait PartsComps<K, L> {
    /// The components.
    type Comps: List + ListRest;
}
impl<K, L, Parts: PartsComps<K, L>, Layout> PartsComps<K, L>
    for crate::structure::PartsWithRows<Parts, Layout>
{
    type Comps = Parts::Comps;
}

// ------------------------------------------------------------------ request boxes

/// The request storage for a whole composition, including the root box.
pub trait RootRequestStorage<R: NodeKind>: RequestStorage<R> {
    /// The root's request box.
    fn root_box(&mut self) -> &mut RequestList<NodeRequest<R, R>>;
}

/// The request storage selected by a composition.
pub trait RequestStorage<R: NodeKind>: RequestQueues<R> + 'static {
    /// The request boxes borrowed for one operation.
    type Loans<'a>;

    /// Each box starts empty.
    fn empty() -> Self;

    /// Borrows all boxes using the same queue order.
    fn borrow_requests<'a>(&'a mut self, order: &'a core::cell::Cell<u64>) -> Self::Loans<'a>;
}

/// Selects a box from the request loans of a composition.
pub trait RequestAt<'a, R: NodeKind, K: NodeKind, I> {
    /// The request box for nodes of kind `K`.
    fn request_at(&self) -> crate::need::RequestBox<'a, NodeRequest<R, K>>;
}

/// Selects the request list of the nodes of kind `K` from the request
/// boxes of a composition, for the driver.
pub trait RequestListAt<R: NodeKind, K: NodeKind> {
    /// The request list for nodes of kind `K`.
    fn request_list(&mut self) -> &mut RequestList<NodeRequest<R, K>>;
}

/// The queue order across all request boxes.
pub type QueueOrder = Vec<(u64, usize)>;

/// The request boxes `Self` of every kind of a structure whose root is
/// of the kind `R`, as the driver handles them: by the number of the
/// kind, counted from the first box.
pub trait RequestQueues<R: NodeKind> {
    /// Queue the requests put in so far, and note every one queued with
    /// its place in the order and its kind, the first box being `kind`.
    fn enqueue_all(&mut self, kind: usize, out: &mut Vec<(u64, usize)>);
    /// The route of the first request queued in the box `kind`, with its
    /// place in the order.
    fn first(&self, kind: usize) -> Option<(u64, &KeyRoute<R>)>;
}
