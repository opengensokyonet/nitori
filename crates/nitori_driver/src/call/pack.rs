//! The pack of a composition: for every kind of its structure, what the
//! composition proved of it, reached through what is declared here; and
//! the operations the driver lends through it.
//!
//! The pack is a list with one item for each kind of the structure, in the
//! order of [`KindsOf`]: the positions of every call ([`CallList`]) and
//! every component ([`CompList`]) of the kind, of its build, and of the
//! reaction points the driver fires at it ([`KindOps`]). The composition
//! defines it as an opaque type, so code generic over the composition uses
//! only these traits; an empty list ends in a filler ([`NoKind`]) that is
//! never reached.
use core::{
    marker::PhantomData,
    pin::Pin,
    task::{self, Poll},
};

use nitori_hetero::list::{FullList, List, List0, List1, List2, List3, List4, List5, List6, List7};

use super::{
    Composition, ContextOf, PartsOf, PriorityOf, RootNode, RootOf,
    host::CallHost,
    kinds::{FindKind, ListRest, PartsCalls, PartsComps},
};
use crate::{
    component::{ArgsOf, EndCause},
    driver::{ChildOpsList, Core, KindTable},
    id::Numbered,
    structure::{
        KindFor, MoveError, NoChild, NodeIdent, NodeKind, RouteInfo,
        route::{InKid, IsSelf, Locate},
    },
};

// ------------------------------------------------------------------ kinds

/// A kind of the structure of `Q` as the pack reads it.
pub trait KindDesc<Q: Composition> {
    /// The kind ([`NoChild`] for the filler).
    type Kind: NodeKind;
    /// The way down to it from the root.
    type Il;
    /// The full key of its nodes.
    type Fk: Clone + PartialEq + 'static;
    /// What a new node of it is built at: its full key, or `()` for the
    /// root.
    type NewAt;
    /// The parts' shares in a node of it.
    type Data;
    /// The kinds of its calls, in the order they start.
    type Calls: List + ListRest;
    /// Its components, each a [`Comp`](super::Comp), in the order of the
    /// parts.
    type Comps: List + ListRest;
    /// What a new node with the full key `fk` is built at.
    fn new_at(fk: &Self::Fk) -> Self::NewAt;
}
/// The kind `K` as an item of the pack's list.
pub struct Desc<K>(PhantomData<fn() -> K>);
/// The filler after the last kind of the pack's list.
pub enum NoKind {}

/// What a new node of the kind `K` is built at, `Self` being the way
/// down to it: `()` for the root, its full key otherwise.
pub trait NewAt<Q: Composition, K> {
    /// What it is built at.
    type Out;
}
impl<Q: Composition, K> NewAt<Q, K> for IsSelf {
    type Out = ();
}
/// What a new node of the kind `K` with the full key `F` is built at,
/// `Self` being the way down to it.
pub trait NewAtOf<Q: Composition, K, F>: NewAt<Q, K> {
    /// What it is built at.
    fn new_at(fk: &F) -> Self::Out;
}
impl<Q: Composition, K, F> NewAtOf<Q, K, F> for IsSelf {
    fn new_at(_: &F) {}
}
impl<Q: Composition, K, F: Clone, I> NewAtOf<Q, K, F> for InKid<I>
where
    InKid<I>: NewAt<Q, K, Out = F>,
{
    fn new_at(fk: &F) -> F {
        fk.clone()
    }
}
impl<Q: Composition, K, I> NewAt<Q, K> for InKid<I>
where
    RootOf<Q>: Locate<K, InKid<I>>,
    (RootOf<Q>, <RootOf<Q> as Locate<K, InKid<I>>>::Route): RouteInfo<List0>,
{
    type Out = <(RootOf<Q>, <RootOf<Q> as Locate<K, InKid<I>>>::Route) as RouteInfo<List0>>::Key;
}

type FoundIl<Q, K> = <RootOf<Q> as FindKind<K>>::Il;
type FoundRoute<Q, K> = (RootOf<Q>, <RootOf<Q> as Locate<K, FoundIl<Q, K>>>::Route);
impl<Q: Composition, K> KindDesc<Q> for Desc<K>
where
    K: KindFor<PartsOf<Q>> + Numbered,
    RootOf<Q>: FindKind<K> + Locate<K, FoundIl<Q, K>>,
    FoundRoute<Q, K>: RouteInfo<List0>,
    FoundIl<Q, K>: NewAtOf<Q, K, <FoundRoute<Q, K> as RouteInfo<List0>>::Key>,
    PartsOf<Q>: PartsCalls<K, PartsOf<Q>> + PartsComps<K, PartsOf<Q>>,
{
    type Kind = K;
    type Il = FoundIl<Q, K>;
    type Fk = <FoundRoute<Q, K> as RouteInfo<List0>>::Key;
    type NewAt = <FoundIl<Q, K> as NewAt<Q, K>>::Out;
    type Data = <K as KindFor<PartsOf<Q>>>::Data;
    type Calls = <PartsOf<Q> as PartsCalls<K, PartsOf<Q>>>::Calls;
    type Comps = <PartsOf<Q> as PartsComps<K, PartsOf<Q>>>::Comps;
    fn new_at(fk: &Self::Fk) -> Self::NewAt {
        <FoundIl<Q, K> as NewAtOf<Q, K, Self::Fk>>::new_at(fk)
    }
}
impl<Q: Composition> KindDesc<Q> for NoKind {
    type Kind = NoChild;
    type Il = ();
    type Fk = !;
    type NewAt = !;
    type Data = ();
    type Calls = List0;
    type Comps = List0;
    fn new_at(fk: &!) -> ! {
        match *fk {}
    }
}

/// The way down to the kind `K` of `Q`'s structure.
pub(crate) type IlOf<Q, K> = <Desc<K> as KindDesc<Q>>::Il;
/// The full key of the nodes of the kind `K` of `Q`'s tree.
pub(crate) type FkOf<Q, K> = <Desc<K> as KindDesc<Q>>::Fk;
/// What the kind `D` of the pack starts from.
pub(crate) type StartOf<Q, D> = <<D as KindDesc<Q>>::Kind as NodeKind>::Start;
/// Why the kind `D` of the pack ends.
pub(crate) type EndReasonOf<Q, D> = <<D as KindDesc<Q>>::Kind as NodeKind>::EndReason;

/// The canonical list of a composition's kinds.
pub trait KindList<Q: Composition>: List {
    /// The first kind, or the sentinel for an empty list.
    type Head: KindDesc<Q>;
    /// The list without the first kind.
    type Tail: KindList<Q>;
    /// The kinds after the first segment.
    type SegmentTail: KindList<Q>;
    /// Number of kinds in the first segment.
    const WIDTH: usize;
}

impl<Q: Composition> KindList<Q> for List0 {
    type Head = NoKind;
    type Tail = List0;
    type SegmentTail = List0;
    const WIDTH: usize = 0;
}

macro_rules! kind_segment {
    ($shape:ident, $short:ident, $width:literal; $first:ident $(, $kind:ident)*) => {
        impl<Q: Composition, $first, $($kind,)* Rest: FullList + KindList<Q>> KindList<Q>
            for $shape<$first, $($kind,)* Rest>
        where
            Desc<$first>: KindDesc<Q>,
            kind_segment!(@tail $short [Rest] $($kind),*): KindList<Q>,
        {
            type Head = Desc<$first>;
            type Tail = kind_segment!(@tail $short [Rest] $($kind),*);
            type SegmentTail = Rest;
            const WIDTH: usize = $width;
        }
    };
    (@tail $short:ident [$tail:ty]) => { $tail };
    (@tail $short:ident [$tail:ty] $($kind:ty),+) => { $short<$($kind,)+ $tail> };
}
kind_segment!(List1, List0, 1; A);
kind_segment!(List2, List1, 2; A, B);
kind_segment!(List3, List2, 3; A, B, C);
kind_segment!(List4, List3, 4; A, B, C, D);
kind_segment!(List5, List4, 5; A, B, C, D, E);
kind_segment!(List6, List5, 6; A, B, C, D, E, F);
kind_segment!(List7, List6, 7; A, B, C, D, E, F, G);

// ------------------------------------------------------------------ the pack

/// What the driver keeps of the nodes of the kind `D`, proved as `O`.
pub type TableOf<Q, D, O> = KindTable<
    <D as KindDesc<Q>>::Fk,
    <<O as KindOps<Q, D>>::Calls as CallList<Q, D, <D as KindDesc<Q>>::Calls>>::Slots,
>;

/// Code that runs on one kind of the structure, whichever it is: what the
/// driver does at a node it keeps by number.
pub trait KindVisit<Q: Composition> {
    /// What it gives back.
    type Out;
    /// Run on the kind `D`, proved as `O`, whose nodes the driver keeps
    /// in `table`.
    fn visit<D: KindDesc<Q>, O: KindOps<Q, D>>(self, table: &mut TableOf<Q, D, O>) -> Self::Out;
}

mod named_tables;
mod rows;

pub use named_tables::{EmptyTable, HandleRequests, handle_named_request};
pub use rows::PackRows;

/// The pack of the kinds `L` of `Q`.
pub trait PackList<Q: Composition, L: KindList<Q>> {
    /// The table rows, in kind order.
    type Rows: PackRows<Q, L>;
    /// The generated tables, one named field per kind.
    type Tables: 'static;
    /// Every table, empty.
    fn tables() -> Self::Tables;
    /// The first kind's table.
    fn head_table(
        tables: &mut Self::Tables,
    ) -> &mut TableOf<Q, L::Head, <Self::Rows as PackRows<Q, L>>::Head> {
        let (refs, end) = Self::table_refs(tables);
        Self::Rows::head_ref(refs, end)
    }
    /// Borrows each table.
    fn table_refs(
        tables: &mut Self::Tables,
    ) -> (<Self::Rows as PackRows<Q, L>>::Refs<'_>, &mut EmptyTable<Q>);
    /// Run `v` on the kind `kind`, counted from the first.
    fn visit<V: KindVisit<Q>>(tables: &mut Self::Tables, kind: usize, v: V) -> Option<V::Out>;
}

pub(crate) mod kind_ops {
    use super::{Composition, KindDesc, RootNode, RootOf};
    use crate::{
        request::{NodeRequest, UndeliveredReason},
        structure::{KeyRoute, NodeIdent},
    };

    pub(crate) trait Sealed<Q: Composition, D: KindDesc<Q>> {
        fn key_route(at: &D::Fk) -> KeyRoute<RootOf<Q>>;
        fn undelivered(request: NodeRequest<RootOf<Q>, D::Kind>, reason: UndeliveredReason);
        fn insert_reserved(
            root: &mut RootNode<Q>,
            at: &D::Fk,
            data: D::Data,
            ident: NodeIdent,
        ) -> Result<NodeIdent, D::Data>;
    }
}

/// What the composition proved of the kind `D` of `Q`: its calls, its
/// components, its build and the reaction points the driver fires at it.
#[allow(private_bounds)]
pub trait KindOps<Q: Composition, D: KindDesc<Q>>: kind_ops::Sealed<Q, D> {
    /// Its calls.
    type Calls: CallList<Q, D, D::Calls>;
    /// Its components.
    type Comps: CompList<Q, D, D::Comps>;
    /// The shares of a new node at `at`, every component built in the
    /// order of the parts from `start`, the arguments and its build needs;
    /// `None` only when its parent is missing. A plan must build under a live parent.
    fn build(
        root: &mut RootNode<Q>,
        at: &D::NewAt,
        start: &mut StartOf<Q, D>,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<D::Data>;
    /// Fire [`NodeStarted`](crate::react::NodeStarted) at the node at
    /// `at`; `None` when it is not in the tree.
    fn started(root: &mut RootNode<Q>, at: &D::Fk, cx: &mut ContextOf<Q>) -> Option<()>;
    /// Fire [`NodeEnding`](crate::react::NodeEnding) at the node at
    /// `at`; `None` when it is not in the tree.
    fn ending(root: &mut RootNode<Q>, at: &D::Fk, cx: &mut ContextOf<Q>) -> Option<()>;
    /// [`build`](Self::build), for the new node with the full key `at`.
    fn build_at(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        start: &mut StartOf<Q, D>,
        args: &ArgsOf<PartsOf<Q>>,
        cx: &mut ContextOf<Q>,
    ) -> Option<D::Data>;
    /// Whether no node is kept at `at`: `None` when its parent is not
    /// there, or it is the root.
    fn vacant(root: &RootNode<Q>, at: &D::Fk) -> Option<bool>;
    /// Put a new node with the shares `data` into the tree at `at`, kept
    /// by the driver under `number`: which node it is and which its parent
    /// is. The shares come back when its parent is not there or keeps
    /// another node under its key, it is the root or no node serials remain.
    fn insert(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        data: D::Data,
        number: u32,
    ) -> Result<(NodeIdent, NodeIdent), D::Data>;
    /// Take the node at `at` out of the tree, with every node below it;
    /// `false` when it is not there, or it is the root.
    fn remove(root: &mut RootNode<Q>, at: &D::Fk) -> bool;
    /// What an edit handle does on each child of the kind.
    type Children: ChildOpsList<Q, D::Fk, <D::Kind as NodeKind>::Children>;
    /// Hand `request` to the kind's handler, for the node `number` with
    /// the full key `fk`.
    #[allow(private_interfaces)]
    fn handle(core: &mut Core<Q>, number: u32, fk: D::Fk, request: <D::Kind as NodeKind>::Request);
    /// Which node is at `at`, when one is.
    fn ident(root: &RootNode<Q>, at: &D::Fk) -> Option<NodeIdent>;
    /// Move the node at `from`, with every node below it, to `to`, under
    /// another parent, keeping its key: which node its new parent is.
    /// Nothing moves when it is not there, the new parent is not there or
    /// keeps a node under the key, or it is the root.
    fn transplant(root: &mut RootNode<Q>, from: &D::Fk, to: &D::Fk)
    -> Result<NodeIdent, MoveError>;
}
/// The filler's item of the pack.
pub struct NoKindPos;
impl<Q: Composition> kind_ops::Sealed<Q, NoKind> for NoKindPos {
    fn key_route(at: &!) -> crate::structure::KeyRoute<RootOf<Q>> {
        match *at {}
    }

    fn undelivered(
        request: crate::request::NodeRequest<RootOf<Q>, NoChild>,
        _: crate::request::UndeliveredReason,
    ) {
        request.request
    }

    fn insert_reserved(_: &mut RootNode<Q>, at: &!, _: (), _: NodeIdent) -> Result<NodeIdent, ()> {
        match *at {}
    }
}
impl<Q: Composition> KindOps<Q, NoKind> for NoKindPos {
    type Calls = DeclaredSlots;
    type Comps = List0;
    fn build(
        _: &mut RootNode<Q>,
        at: &!,
        _: &mut !,
        _: &ArgsOf<PartsOf<Q>>,
        _: &mut ContextOf<Q>,
    ) -> Option<()> {
        match *at {}
    }
    fn started(_: &mut RootNode<Q>, at: &!, _: &mut ContextOf<Q>) -> Option<()> {
        match *at {}
    }
    fn ending(_: &mut RootNode<Q>, at: &!, _: &mut ContextOf<Q>) -> Option<()> {
        match *at {}
    }
    fn build_at(
        _: &mut RootNode<Q>,
        at: &!,
        _: &mut !,
        _: &ArgsOf<PartsOf<Q>>,
        _: &mut ContextOf<Q>,
    ) -> Option<()> {
        match *at {}
    }
    fn vacant(_: &RootNode<Q>, at: &!) -> Option<bool> {
        match *at {}
    }
    fn insert(_: &mut RootNode<Q>, at: &!, _: (), _: u32) -> Result<(NodeIdent, NodeIdent), ()> {
        match *at {}
    }
    fn remove(_: &mut RootNode<Q>, at: &!) -> bool {
        match *at {}
    }
    type Children = List0;
    #[allow(private_interfaces)]
    fn handle(_: &mut Core<Q>, _: u32, fk: !, _: !) {
        fk
    }
    fn ident(_: &RootNode<Q>, at: &!) -> Option<NodeIdent> {
        match *at {}
    }
    fn transplant(_: &mut RootNode<Q>, at: &!, _: &!) -> Result<NodeIdent, MoveError> {
        match *at {}
    }
}

/// What the composition proved of the calls `Cs` of the kind `D`: the
/// first one's, and the others'.
pub trait CallList<Q: Composition, D: KindDesc<Q>, Cs: ListRest> {
    /// The first call as it runs between polls (`()` for none).
    type HeadRunning;
    /// The others.
    type Tail: CallList<Q, D, Cs::Rest>;
    /// The first call of a new node, from what is left of its start.
    fn start_head(start: &mut StartOf<Q, D>) -> Self::HeadRunning;
    /// The calls from the first on as the driver keeps them: each in its
    /// box, or none once it returned.
    type Slots: 'static;
    /// How many calls there are from the first on.
    const COUNT: u32;
    /// Lend the first call its needs at the node at `at`, with what the
    /// driver keeps of it, `host`, and poll it once with `wcx`: `Ready`
    /// when it returned. `None` only when the node is not in the tree.
    fn poll_head(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        call: Pin<&mut Self::HeadRunning>,
        host: &mut CallHost<PriorityOf<Q>>,
        wcx: &mut task::Context<'_>,
    ) -> Option<Poll<()>>;
    /// Every call of a new node, from what is left of its start, in order,
    /// each in its box.
    fn start_slots(start: &mut StartOf<Q, D>) -> Self::Slots;
    /// Poll the call `j` of `slots`, from the first on, as
    /// [`poll_head`](Self::poll_head) does; a call that returned is
    /// dropped.
    #[allow(clippy::too_many_arguments)]
    fn poll_slot(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        slots: &mut Self::Slots,
        j: u32,
        host: &mut CallHost<PriorityOf<Q>>,
        wcx: &mut task::Context<'_>,
    ) -> SlotPoll;
}
/// What polling a call the driver keeps gave.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotPoll {
    /// The node is not in the tree.
    NotThere,
    /// No call there: it returned before.
    NoCall,
    /// It returned now, and was dropped.
    Returned,
    /// It waits.
    Pending,
}
/// Runs a kind's statically declared call programs.
pub struct DeclaredSlots;

impl<Q: Composition, D: KindDesc<Q>> CallList<Q, D, List0> for DeclaredSlots {
    type HeadRunning = ();
    type Tail = Self;
    type Slots = List0;
    const COUNT: u32 = 0;
    fn start_head(_: &mut StartOf<Q, D>) {}
    fn poll_head(
        _: &mut RootNode<Q>,
        _: &D::Fk,
        _: &mut ContextOf<Q>,
        _: Pin<&mut ()>,
        _: &mut CallHost<PriorityOf<Q>>,
        _: &mut task::Context<'_>,
    ) -> Option<Poll<()>> {
        Some(Poll::Ready(()))
    }
    fn start_slots(_: &mut StartOf<Q, D>) -> List0 {
        List0
    }
    fn poll_slot(
        _: &mut RootNode<Q>,
        _: &D::Fk,
        _: &mut ContextOf<Q>,
        _: &mut List0,
        _: u32,
        _: &mut CallHost<PriorityOf<Q>>,
        _: &mut task::Context<'_>,
    ) -> SlotPoll {
        SlotPoll::NoCall
    }
}

/// What the composition proved of the components `Cs` of the kind `D`:
/// the first one's, and the others'.
#[diagnostic::on_unimplemented(
    message = "the component plans do not match the components of `{D}`",
    note = "list a declared plan for every component in construction order, with the matching owner and state types"
)]
pub trait CompList<Q: Composition, D: KindDesc<Q>, Cs: ListRest> {
    /// The plans after the first one.
    type Tail: CompList<Q, D, Cs::Rest>;
    /// The plans after the first segment.
    type SegmentTail: CompList<Q, D, Cs::SegmentRest>;
    /// Wake the first component at the node at `at`; `None` only when
    /// the node is not in the tree.
    fn wake_head(root: &mut RootNode<Q>, at: &D::Fk, cx: &mut ContextOf<Q>) -> Option<()>;
    /// End the first component at the node at `at` for `cause`; `None`
    /// only when the node is not in the tree.
    fn end_head(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        cause: EndCause<'_, EndReasonOf<Q, D>>,
    ) -> Option<()>;
    /// Wake the component in the given slot in construction order.
    fn wake_slot(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        slot: usize,
    ) -> Option<()> {
        if slot == 0 {
            Self::wake_head(root, at, cx)
        } else {
            Self::Tail::wake_slot(root, at, cx, slot - 1)
        }
    }

    /// Wake the component numbered `number`, from the first on, at the
    /// node at `at`; `None` when none has that number, `Some(None)` when
    /// the node is not in the tree.
    fn wake_number(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        number: u64,
    ) -> Option<Option<()>>;
    /// End every component from the first on, in order, at the node at
    /// `at`, for `cause`. A missing node has no components to end.
    fn end_all(
        root: &mut RootNode<Q>,
        at: &D::Fk,
        cx: &mut ContextOf<Q>,
        cause: EndCause<'_, EndReasonOf<Q, D>>,
    );
}
impl<Q: Composition, D: KindDesc<Q>> CompList<Q, D, List0> for List0 {
    type Tail = List0;
    type SegmentTail = List0;
    fn wake_slot(_: &mut RootNode<Q>, _: &D::Fk, _: &mut ContextOf<Q>, _: usize) -> Option<()> {
        None
    }
    fn wake_number(
        _: &mut RootNode<Q>,
        _: &D::Fk,
        _: &mut ContextOf<Q>,
        _: u64,
    ) -> Option<Option<()>> {
        None
    }
    fn end_all(
        _: &mut RootNode<Q>,
        _: &D::Fk,
        _: &mut ContextOf<Q>,
        _: EndCause<'_, EndReasonOf<Q, D>>,
    ) {
    }
    fn wake_head(_: &mut RootNode<Q>, _: &D::Fk, _: &mut ContextOf<Q>) -> Option<()> {
        Some(())
    }
    fn end_head(
        _: &mut RootNode<Q>,
        _: &D::Fk,
        _: &mut ContextOf<Q>,
        _: EndCause<'_, EndReasonOf<Q, D>>,
    ) -> Option<()> {
        Some(())
    }
}
