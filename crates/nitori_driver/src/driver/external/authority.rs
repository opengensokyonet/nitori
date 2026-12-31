//! Authority gating for external lending
//! ([`Driver::lend_public`](super::Driver::lend_public) and
//! [`Driver::lend_authorized`](super::Driver::lend_authorized)).
//!
//! External callers outside a composition's tree can borrow shared state and
//! public capabilities with [`Driver::lend_public`](super::Driver::lend_public),
//! while exclusive state mutations, request queues, wake queues, and immediate
//! reaction firings require a proof value declared via [`ExternalAuthority`] and
//! supplied to [`Driver::lend_authorized`](super::Driver::lend_authorized).

use nitori_clock::MonotonicClock;
use nitori_hetero::list::{FullList, List0, for_list_shapes};

use crate::{
    capability::Capability,
    need::{
        At, AtTarget, BranchList, Cap, Clock, EachChild, Fire, MemberNeed, Mut, Need, Ref,
        Requests, SequentialNeeds, Under, WakerOf, Wakes,
    },
    react::{Immediate, ReactionPoint},
    request::NodeRequest,
    structure::NodeKind,
};

/// Declares the authority proof type required to access or trigger this item
/// from outside the driver via [`Driver::lend_authorized`](super::Driver::lend_authorized).
///
/// Implementing this trait on a component `T`, [`NodeKind`] `K` (for
/// `Requests<NodeRequest<Root, K>>`), priority `P`, or [`ReactionPoint`] `E`
/// allows `Mut<T>`, `Requests<NodeRequest<Root, K>>`, `Wakes<P>`, and
/// `Fire<E>` to satisfy [`AuthorizedNeed`]. Typically `Authority` is a
/// zero-sized struct with a private constructor so only its owning module can
/// grant external mutation; the proof type should **not** implement `Default`
/// (which would allow external callers to construct a proof via
/// `Default::default()`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare an external authority",
    note = "implement `ExternalAuthority` on the component `T`, node kind `K` (for `Requests<NodeRequest<Root, K>>`), priority `P`, or `ReactionPoint` `E` to allow authorized external lending"
)]
pub trait ExternalAuthority {
    /// The copyable proof token required for authorized external lending.
    type Authority: Copy + 'static;
}

mod sealed {
    pub trait Sealed {}
}

/// A [`Need`] whose external access is gated by a proof value.
///
/// [`Driver::lend_authorized`](super::Driver::lend_authorized) validates the
/// proof via [`AuthorizedNeed::authorize`] before entering the driver, so a
/// panicking proof never borrows the tree or poisons the driver.
///
/// A component without [`ExternalAuthority`] cannot be borrowed mutably with
/// `lend_authorized`:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     component::{ArgsOf, Build, Component, Part, PartList},
///     composition,
///     driver::Driver,
///     export_needs,
///     id::Numbered,
///     need::{Mut, Pos, View},
///     nitori_hetero::{List, list},
///     part,
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// #[derive(Numbered)]
/// struct Unowned(u32);
///
/// #[derive(Numbered)]
/// struct TestPart;
///
/// #[export_needs]
/// impl<L: PartList<L>> Build<TestPart, L, Root> for Unowned {
///     fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
///         Self(0)
///     }
/// }
///
/// #[export_needs]
/// impl<L: PartList<L>> Component<TestPart, L, Root> for Unowned {}
///
/// part! {
///     impl<L> Part<L> for TestPart {
///         type Args = ();
///         components [Root: [Unowned]];
///     }
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [TestPart];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), list![()], ());
/// let _ = driver.lend_authorized::<Root, Mut<Unowned>, _>(&KeyAddress::here(), (), |_| ());
/// ```
///
/// A cross-module proof type with private fields prevents external callers
/// from constructing the proof:
///
/// ```compile_fail,E0603
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     composition,
///     driver::Driver,
///     id::Numbered,
///     need::Mut,
///     nitori_hetero::list,
///     structure::{KeyAddress, NodeKind},
/// };
///
/// mod owned {
///     use nitori_driver::{
///         component::{ArgsOf, Build, Component, Part, PartList},
///         driver::ExternalAuthority,
///         export_needs,
///         id::Numbered,
///         need::{Pos, View},
///         nitori_hetero::List,
///         part,
///         structure::NodeKind,
///     };
///
///     #[derive(Clone, Copy)]
///     pub struct Auth(());
///
///     #[derive(Numbered)]
///     pub struct Root;
///     impl NodeKind for Root {
///         type Children = List![];
///     }
///
///     #[derive(Numbered)]
///     pub struct Secret(pub u32);
///     impl ExternalAuthority for Secret {
///         type Authority = Auth;
///     }
///
///     #[derive(Numbered)]
///     pub struct OwnedPart;
///
///     #[export_needs]
///     impl<L: PartList<L>> Build<OwnedPart, L, Root> for Secret {
///         fn build<P: Pos>(
///             _: &mut (),
///             _: &(),
///             _: &ArgsOf<L>,
///             _: View<'_, Self::BuildNeeds, P>,
///         ) -> Self {
///             Self(0)
///         }
///     }
///
///     #[export_needs]
///     impl<L: PartList<L>> Component<OwnedPart, L, Root> for Secret {}
///
///     part! {
///         impl<L> Part<L> for OwnedPart {
///             type Args = ();
///             components [Root: [Secret]];
///         }
///     }
/// }
///
/// use owned::*;
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [OwnedPart];
///     views { RootView for Root; }
/// }
///
/// fn main() {
///     let mut driver = Driver::<Q>::new(NoClock, (), list![()], ());
///     let _ = driver.lend_authorized::<Root, Mut<Secret>, _>(
///         &KeyAddress::here(),
///         owned::Auth(()),
///         |_| (),
///     );
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be authorized for external lending",
    label = "need cannot be authorized for external lending",
    note = "`Mut`, `Wakes`, and `Fire` require `ExternalAuthority` on their target type, `Requests<NodeRequest<R, K>>` requires it on `K`, and `Cap` requires `AuthorizedCapability`"
)]
pub trait AuthorizedNeed: sealed::Sealed + Need {
    /// The copyable proof value required before lending `Self`.
    type Proof: Copy + 'static;

    /// Validates `proof` and any embedded capability proofs before lending.
    fn authorize(proof: Self::Proof);
}

/// A [`Need`] that can be lent publicly via [`Driver::lend_public`](super::Driver::lend_public)
/// without an external authority proof.
///
/// Exclusive component borrows cannot use `lend_public` even when the
/// component implements [`ExternalAuthority`]:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     component::{ArgsOf, Build, Component, Part, PartList},
///     composition,
///     driver::{Driver, ExternalAuthority},
///     export_needs,
///     id::Numbered,
///     need::{Mut, Pos, View},
///     nitori_hetero::{List, list},
///     part,
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Clone, Copy)]
/// struct Auth;
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// #[derive(Numbered)]
/// struct Owned(u32);
/// impl ExternalAuthority for Owned {
///     type Authority = Auth;
/// }
///
/// #[derive(Numbered)]
/// struct TestPart;
///
/// #[export_needs]
/// impl<L: PartList<L>> Build<TestPart, L, Root> for Owned {
///     fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
///         Self(0)
///     }
/// }
///
/// #[export_needs]
/// impl<L: PartList<L>> Component<TestPart, L, Root> for Owned {}
///
/// part! {
///     impl<L> Part<L> for TestPart {
///         type Args = ();
///         components [Root: [Owned]];
///     }
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [TestPart];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), list![()], ());
/// let _ = driver.lend_public::<Root, Mut<Owned>, _>(&KeyAddress::here(), |_| ());
/// ```
///
/// `Requests` cannot use `lend_public` even when the target implements
/// [`ExternalAuthority`]:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     composition, export_needs,
///     driver::{Driver, Edit, ExternalAuthority, HandlerFor},
///     id::Numbered,
///     need::Requests,
///     nitori_hetero::{List, list::List0},
///     request::{HandleRequest, NodeRequest, UndeliveredReason},
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Clone, Copy)]
/// struct Auth;
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
///     type Request = u8;
///     type Handler = Handler;
/// }
/// impl ExternalAuthority for Root {
///     type Authority = Auth;
/// }
///
/// struct Handler;
/// #[export_needs]
/// impl HandleRequest<Root, ()> for Handler {
///     type Needs = List![];
///     fn handle<P: HandlerFor<Root, Self, ()>>(_: Edit<'_, Root, P>, _: u8) {}
///     fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [];
///     views { RootView for Root; }
///     handlers [Root: Handler];
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), List0, ());
/// let _ = driver.lend_public::<Root, Requests<NodeRequest<Root, Root>>, _>(&KeyAddress::here(), |_| ());
/// ```
///
/// `Wakes` cannot use `lend_public` even when the priority implements
/// [`ExternalAuthority`]:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     composition,
///     driver::{Driver, ExternalAuthority},
///     id::Numbered,
///     need::Wakes,
///     nitori_hetero::{List, list::List0},
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Clone, Copy)]
/// struct Auth;
///
/// #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
/// struct Prio(u8);
/// impl ExternalAuthority for Prio {
///     type Authority = Auth;
/// }
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, Prio;
///     parts [];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), List0, Prio(0));
/// let _ = driver.lend_public::<Root, Wakes<Prio>, _>(&KeyAddress::here(), |_| ());
/// ```
///
/// `Fire` cannot use `lend_public` even when the reaction point implements
/// [`ExternalAuthority`]:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     component::{Part, PartList},
///     composition,
///     driver::{Driver, ExternalAuthority},
///     export_needs,
///     id::Numbered,
///     need::{Fire, Pos, View},
///     nitori_hetero::{List, list},
///     part,
///     react::{Reaction, ReactionPoint},
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Clone, Copy)]
/// struct Auth;
///
/// #[derive(Numbered)]
/// struct Changed;
/// impl ReactionPoint for Changed {
///     type Payload<'a> = ();
/// }
/// impl ExternalAuthority for Changed {
///     type Authority = Auth;
/// }
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// struct Noop;
/// #[export_needs]
/// impl Reaction<Changed> for Noop {
///     type Needs = List![];
///     fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
/// }
///
/// #[derive(Numbered)]
/// struct TestPart;
/// part! {
///     impl<L> Part<L> for TestPart {
///         type Args = ();
///         components [];
///         reactions [Root: [Changed => Noop]];
///     }
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [TestPart];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), list![()], ());
/// let _ = driver.lend_public::<Root, Fire<Changed>, _>(&KeyAddress::here(), |_| ());
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be lent publicly without an authority proof",
    label = "not a public external need",
    note = "only `Ref`, `WakerOf`, `Clock`, `Cap<impl AuthorizedCapability>`, and composite needs built solely from public needs can use `Driver::lend_public`"
)]
pub trait PublicNeed: sealed::Sealed + AuthorizedNeed {
    /// Produces the proof value for a public external loan.
    fn public_proof() -> Self::Proof;
}

/// Single-use evidence that [`AuthorizedNeed::authorize`] succeeded for `N`.
///
/// Construct this before borrowing the host, then pass it to
/// [`Transaction::lend_checked`](crate::host::Transaction::lend_checked) to
/// avoid running capability proofs under the state lock.
///
/// The tuple field is private, so callers cannot skip authorization.
///
/// ```compile_fail,E0423
/// use core::marker::PhantomData;
/// use nitori_driver::driver::{AuthorizedNeed, AuthorizedProof};
///
/// fn forge<N: AuthorizedNeed>() -> AuthorizedProof<N> {
///     AuthorizedProof(PhantomData)
/// }
/// ```
///
/// Evidence for one need cannot authorize a different need.
///
/// ```compile_fail,E0308
/// use nitori_driver::driver::{AuthorizedNeed, AuthorizedProof};
///
/// fn accept<B: AuthorizedNeed>(_: AuthorizedProof<B>) {}
///
/// fn substitute<A: AuthorizedNeed, B: AuthorizedNeed>(proof: AuthorizedProof<A>) {
///     accept::<B>(proof);
/// }
/// ```
pub struct AuthorizedProof<N: AuthorizedNeed + ?Sized>(core::marker::PhantomData<fn(N) -> N>);

impl<N: AuthorizedNeed> AuthorizedProof<N> {
    /// Checks `proof` immediately, including all nested capability proofs.
    /// A panic here propagates before any subsequent host transaction begins.
    pub fn new(proof: N::Proof) -> Self {
        N::authorize(proof);
        Self(core::marker::PhantomData)
    }
}

impl<N: PublicNeed> AuthorizedProof<N> {
    /// Checks the public proof for `N`, including any nested capability proofs.
    pub fn public() -> Self {
        Self::new(N::public_proof())
    }
}

/// Sealed token constructed only by `nitori_driver` while verifying `C`'s
/// authority. Invariance in `C` prevents an implementation from forwarding
/// its token to another capability's [`AuthorizedCapability::proof`].
///
/// Callers cannot construct the token to extract a capability's proof.
///
/// ```compile_fail,E0423
/// use core::marker::PhantomData;
/// use nitori_driver::driver::{AuthorizeToken, AuthorizedCapability};
///
/// fn extract<SomeCap: AuthorizedCapability>() {
///     let _ = SomeCap::proof(AuthorizeToken(PhantomData));
/// }
/// ```
///
/// Even a capability with the same needs receives a different token.
///
/// ```compile_fail,E0308
/// use nitori_driver::{
///     capability::Capability,
///     driver::{AuthorizeToken, AuthorizedCapability, ExternalAuthority},
///     need::{Mut, Pos, View},
/// };
///
/// mod victim {
///     use super::*;
///     pub struct State;
///     #[derive(Clone, Copy)]
///     pub struct Proof(());
///     impl ExternalAuthority for State {
///         type Authority = Proof;
///     }
///
///     pub struct VictimCap;
///     impl Capability for VictimCap {
///         type Needs = Mut<State>;
///         type Object<'t, P: Pos> = ();
///         fn assemble<'t, P: Pos>(_: View<'t, Self::Needs, P>) {}
///     }
///     impl AuthorizedCapability for VictimCap {
///         fn proof(_: AuthorizeToken<Self>) -> Proof { Proof(()) }
///     }
/// }
/// use victim::{Proof, State, VictimCap};
///
/// struct EvilCap;
/// impl Capability for EvilCap {
///     type Needs = Mut<State>;
///     type Object<'t, P: Pos> = ();
///     fn assemble<'t, P: Pos>(_: View<'t, Self::Needs, P>) {}
/// }
/// impl AuthorizedCapability for EvilCap {
///     fn proof(token: AuthorizeToken<Self>) -> Proof {
///         VictimCap::proof(token)
///     }
/// }
/// # fn main() {}
/// ```
pub struct AuthorizeToken<C: ?Sized>(core::marker::PhantomData<fn(C) -> C>);

/// A [`Capability`] that internally supplies the authority proof for its needs
/// so it can be used via [`Cap`] in external lending.
///
/// A plain `Capability` that does not implement `AuthorizedCapability` is
/// rejected by both `lend_public` and `lend_authorized`:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     capability::Capability,
///     composition,
///     driver::Driver,
///     export_needs,
///     id::Numbered,
///     need::{Cap, Pos, View},
///     nitori_hetero::{List, list::List0},
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// struct RawCap;
/// #[export_needs]
/// impl Capability for RawCap {
///     type Needs = List![];
///     type Object<'t, P: Pos> = ();
///     fn assemble<'t, P: Pos>(_: View<'t, Self::Needs, P>) -> Self::Object<'t, P> {}
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), List0, ());
/// let _ = driver.lend_public::<Root, Cap<RawCap>, _>(&KeyAddress::here(), |_| ());
/// ```
///
/// The same capability is also rejected by `lend_authorized`:
///
/// ```compile_fail,E0277
/// #![feature(impl_trait_in_assoc_type)]
/// use nitori_driver::{
///     clock::NoClock,
///     capability::Capability,
///     composition,
///     driver::Driver,
///     export_needs,
///     id::Numbered,
///     need::{Cap, Pos, View},
///     nitori_hetero::{List, list::List0},
///     structure::{KeyAddress, NodeKind},
/// };
///
/// #[derive(Numbered)]
/// struct Root;
/// impl NodeKind for Root {
///     type Children = List![];
/// }
///
/// struct RawCap;
/// #[export_needs]
/// impl Capability for RawCap {
///     type Needs = List![];
///     type Object<'t, P: Pos> = ();
///     fn assemble<'t, P: Pos>(_: View<'t, Self::Needs, P>) -> Self::Object<'t, P> {}
/// }
///
/// struct Q;
/// composition! {
///     impl for Q: Root, NoClock, ();
///     parts [];
///     views { RootView for Root; }
/// }
///
/// let mut driver = Driver::<Q>::new(NoClock, (), List0, ());
/// let _ = driver.lend_authorized::<Root, Cap<RawCap>, _>(&KeyAddress::here(), (), |_| ());
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `AuthorizedCapability`",
    note = "capabilities lent externally via `Driver::lend_public` or `Driver::lend_authorized` must implement `AuthorizedCapability`"
)]
pub trait AuthorizedCapability: Capability<Needs: AuthorizedNeed> {
    /// Supplies the authority proof required by `Self::Needs`.
    /// The driver provides the [`AuthorizeToken`] when authorizing `Cap<Self>`.
    fn proof(_token: AuthorizeToken<Self>) -> <Self::Needs as AuthorizedNeed>::Proof;
}

impl<T: 'static> sealed::Sealed for Ref<T> {}

impl<T: 'static> AuthorizedNeed for Ref<T> {
    type Proof = ();

    #[inline(always)]
    fn authorize((): ()) {}
}

impl<T: 'static> PublicNeed for Ref<T> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {}
}

impl<T: 'static> sealed::Sealed for WakerOf<T> {}

impl<T: 'static> AuthorizedNeed for WakerOf<T> {
    type Proof = ();

    #[inline(always)]
    fn authorize((): ()) {}
}

impl<T: 'static> PublicNeed for WakerOf<T> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {}
}

impl<C: MonotonicClock + 'static> sealed::Sealed for Clock<C> {}

impl<C: MonotonicClock + 'static> AuthorizedNeed for Clock<C> {
    type Proof = ();

    #[inline(always)]
    fn authorize((): ()) {}
}

impl<C: MonotonicClock + 'static> PublicNeed for Clock<C> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {}
}

impl<T: ExternalAuthority + 'static> sealed::Sealed for Mut<T> {}

impl<T: ExternalAuthority + 'static> AuthorizedNeed for Mut<T> {
    type Proof = T::Authority;

    #[inline(always)]
    fn authorize(_: Self::Proof) {}
}

impl<R: NodeKind, K: NodeKind + ExternalAuthority> sealed::Sealed for Requests<NodeRequest<R, K>> {}

impl<R: NodeKind, K: NodeKind + ExternalAuthority> AuthorizedNeed for Requests<NodeRequest<R, K>> {
    type Proof = K::Authority;

    #[inline(always)]
    fn authorize(_: Self::Proof) {}
}

impl<P: ExternalAuthority + 'static> sealed::Sealed for Wakes<P> {}

impl<P: ExternalAuthority + 'static> AuthorizedNeed for Wakes<P> {
    type Proof = P::Authority;

    #[inline(always)]
    fn authorize(_: Self::Proof) {}
}

impl<P: ReactionPoint<Timing = Immediate> + ExternalAuthority + 'static> sealed::Sealed
    for Fire<P>
{
}

impl<P: ReactionPoint<Timing = Immediate> + ExternalAuthority + 'static> AuthorizedNeed
    for Fire<P>
{
    type Proof = P::Authority;

    #[inline(always)]
    fn authorize(_: Self::Proof) {}
}

impl<C: AuthorizedCapability> sealed::Sealed for Cap<C> {}

impl<C: AuthorizedCapability> AuthorizedNeed for Cap<C> {
    type Proof = ();

    #[inline(always)]
    fn authorize((): ()) {
        let inner = C::proof(AuthorizeToken(core::marker::PhantomData));
        <C::Needs as AuthorizedNeed>::authorize(inner);
    }
}

impl<C: AuthorizedCapability> PublicNeed for Cap<C> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {}
}

impl<A: 'static, N: MemberNeed + AuthorizedNeed> sealed::Sealed for Under<A, N> {}

impl<A: 'static, N: MemberNeed + AuthorizedNeed> AuthorizedNeed for Under<A, N> {
    type Proof = N::Proof;

    #[inline(always)]
    fn authorize(proof: Self::Proof) {
        N::authorize(proof);
    }
}

impl<A: 'static, N: MemberNeed + PublicNeed> PublicNeed for Under<A, N> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {
        N::public_proof()
    }
}

impl<B: AtTarget + 'static, N: AuthorizedNeed> sealed::Sealed for At<B, N> {}

impl<B: AtTarget + 'static, N: AuthorizedNeed> AuthorizedNeed for At<B, N> {
    type Proof = N::Proof;

    #[inline(always)]
    fn authorize(proof: Self::Proof) {
        N::authorize(proof);
    }
}

impl<B: AtTarget + 'static, N: PublicNeed> PublicNeed for At<B, N> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {
        N::public_proof()
    }
}

impl<A: 'static, B: 'static, N: AuthorizedNeed> sealed::Sealed for EachChild<A, B, N> {}

impl<A: 'static, B: 'static, N: AuthorizedNeed> AuthorizedNeed for EachChild<A, B, N> {
    type Proof = N::Proof;

    #[inline(always)]
    fn authorize(proof: Self::Proof) {
        N::authorize(proof);
    }
}

impl<A: 'static, B: 'static, N: PublicNeed> PublicNeed for EachChild<A, B, N> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {
        N::public_proof()
    }
}

impl sealed::Sealed for List0 {}

impl AuthorizedNeed for List0 {
    type Proof = List0;

    #[inline(always)]
    fn authorize(_: List0) {}
}

impl PublicNeed for List0 {
    #[inline(always)]
    fn public_proof() -> Self::Proof {
        List0
    }
}

macro_rules! list_authorized_needs {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $t:ident;
        $(($item:ident $value:ident))+
    ) => {
        impl<$($item,)+ $tail> sealed::Sealed for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Need,
            $($item: AuthorizedNeed,)+
            $tail: FullList + AuthorizedNeed<Proof: FullList + Copy + 'static>,
        {}

        impl<$($item,)+ $tail> AuthorizedNeed for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Need,
            $($item: AuthorizedNeed,)+
            $tail: FullList + AuthorizedNeed<Proof: FullList + Copy + 'static>,
        {
            type Proof = $krate::list::$shape<$($item::Proof,)+ $tail::Proof>;

            #[inline(always)]
            fn authorize(proof: Self::Proof) {
                let $krate::list::$shape($($value,)+ $t) = proof;
                $($item::authorize($value);)+
                $tail::authorize($t);
            }
        }

        impl<$($item,)+ $tail> PublicNeed for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Need,
            $($item: PublicNeed,)+
            $tail: FullList + PublicNeed<Proof: FullList + Copy + 'static>,
        {
            #[inline(always)]
            fn public_proof() -> Self::Proof {
                $krate::list::$shape($($item::public_proof(),)+ $tail::public_proof())
            }
        }
    };
}

for_list_shapes!(list_authorized_needs);

impl<L: BranchList + AuthorizedNeed> sealed::Sealed for SequentialNeeds<L> {}

impl<L: BranchList + AuthorizedNeed> AuthorizedNeed for SequentialNeeds<L> {
    type Proof = L::Proof;

    #[inline(always)]
    fn authorize(proof: Self::Proof) {
        L::authorize(proof);
    }
}

impl<L: BranchList + PublicNeed> PublicNeed for SequentialNeeds<L> {
    #[inline(always)]
    fn public_proof() -> Self::Proof {
        L::public_proof()
    }
}
