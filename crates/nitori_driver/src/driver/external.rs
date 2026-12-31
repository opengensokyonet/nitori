//! Need-based loans resolved after a composition has been generated.

use alloc::borrow::Cow;

use crate::{
    call::{Composition, ContextOf, RootMut, RootOf},
    need::{Need, Pos, View},
    structure::{Address, KeyAddress, KeyRoute, NodeKind, resolve_node},
};

use super::{Driver, OperateError, expect_live_plan};

mod authority;
pub(crate) mod facts;
mod fields;
mod members;
mod short;
mod tree;
mod wrappers;

pub use authority::{
    AuthorizeToken, AuthorizedCapability, AuthorizedNeed, AuthorizedProof, ExternalAuthority,
    PublicNeed,
};

use facts::*;

/// The view lent for `N` at a node of kind `K` in composition `Q`.
pub type Lent<'a, Q, K, N> = View<'a, N, <Q as Lend<K, N>>::Position>;

/// A composition that can lend the needs `N` at a node of kind `K`.
///
/// Use this bound with [`Driver::lend`] in code generic over the composition.
/// [`composition!`](crate::composition) supplies the facts used to resolve
/// these needs. A component on the path from the node to the root must have
/// a unique registration. Simultaneous borrows may share a field, or borrow
/// it exclusively once.
///
/// External lending supports [`Mut`](crate::need::Mut), [`Ref`](crate::need::Ref),
/// [`WakerOf`](crate::need::WakerOf), lists of simultaneous field and context
/// needs, [`Cap`](crate::need::Cap),
/// [`Requests`](crate::need::Requests), [`Clock`](crate::need::Clock), and
/// [`Wakes`](crate::need::Wakes). An [`Under`](crate::need::Under) loan
/// uses only the member's local components to select the kind and form the view.
/// [`At`](crate::need::At), `Under`, [`EachChild`](crate::need::EachChild),
/// [`SequentialNeeds`](crate::need::SequentialNeeds), and
/// [`Fire`](crate::need::Fire) take a whole loan or short branch.
/// An external `Fire` requires a reaction point registered by the composition
/// and externally lendable needs for each eligible reaction.
/// A component waker copies identity only. It can accompany a mutable
/// or shared reference to the same component, including within `Under`.
///
/// External lending currently rejects mixed tree paths in a simultaneous list,
/// nested or ancestor needs within `Under` members, part-qualified and
/// contribution needs, and own-key, own-address and
/// [`Defer`](crate::need::Defer) needs.
/// Compositions can declare such loans in `scoped` for
/// [`Driver::operate_named`].
#[diagnostic::on_unimplemented(
    message = "the composition cannot lend `{N}` from `{K}`",
    note = "external lending currently supports only the need forms documented by `Lend`"
)]
pub trait Lend<K: NodeKind, N: Need>: Composition {
    /// The structure-dependent position of the need's view.
    type Position: Pos;

    #[doc(hidden)]
    fn project(loan: Loan<'_, Self>) -> Lent<'_, Self, K, N>;
}

impl<Q, K, N, P> Lend<K, N> for Q
where
    Q: Composition,
    K: NodeKind,
    N: Project<Q, K, Position = P>,
    P: Pos,
{
    type Position = P;

    fn project(loan: Loan<'_, Q>) -> Lent<'_, Q, K, N> {
        N::project(loan)
    }
}

impl<Q: Composition> Driver<Q> {
    /// Borrows the needs `N` at the given address for the duration of `f`.
    ///
    /// See [`Lend`] for supported need expressions. The clock, requests, and
    /// wakes follow the same operation batch as [`Driver::operate`].
    ///
    /// Returns `Ok(None)` when there is no live node at `at`,
    /// [`OperateError::Ended`] when the root has ended, or
    /// [`OperateError::Panicked`] after a previous driver entry unwound.
    ///
    /// # Panics
    ///
    /// A panic in the closure or in the work it starts unwinds through this
    /// entry, wakes the outer waker registered on the last poll, and leaves
    /// the driver unable to run further operations. So does one in dropping
    /// what ended in the entry before, as in [`operate`](Driver::operate).
    ///
    /// Also panics when an [`At`](crate::need::At) locator's [`SelectAt`]
    /// selector does not return a live node carrying the target component
    /// ([`AtTarget::Count`](crate::need::AtTarget::Count) is sealed and
    /// currently supports only [`ExactlyOne`](crate::need::ExactlyOne)).
    /// Nodes that may be absent cannot be targeted with `At`; model them as
    /// [`AtMostOne`](crate::structure::AtMostOne) children in the tree and
    /// reach them via [`Under`](crate::need::Under) (whose view shape is
    /// [`Optional`](crate::need::Optional)).
    pub fn lend<K: NodeKind, N: Need, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.operate_at(at, |core| {
            core.read_clock();
            let route = at.route();
            let address =
                expect_live_plan::<K, N, _>(resolve_node(&core.root, route), "external lending");
            f(Q::project(Loan {
                root: core.root.view_root_mut(),
                context: &mut core.cx,
                address,
                route: Cow::Borrowed(route),
            }))
        })
    }

    /// Borrows the needs `N` at the given address with an authority `proof`.
    ///
    /// Evaluates [`AuthorizedNeed::authorize`] on `proof` (including any nested
    /// [`AuthorizedCapability::proof`] calls) before entering the driver, so a
    /// panicking proof never borrows the tree or poisons the driver.
    ///
    /// Returns `Ok(None)` when there is no live node at `at`,
    /// [`OperateError::Ended`] when the root has ended, or
    /// [`OperateError::Panicked`] after a previous driver entry unwound.
    ///
    /// # Panics
    ///
    /// Evaluating `proof` (and any nested [`AuthorizedCapability::proof`] calls)
    /// happens before entering the driver, so a panic there does not borrow the
    /// tree or poison the driver.
    ///
    /// Once entered, a panic in the closure `f` or in the work it starts
    /// unwinds through this entry, wakes the outer waker registered on the
    /// last poll, and leaves the driver unable to run further operations.
    /// Also panics if an [`At`](crate::need::At) locator's [`SelectAt`]
    /// selector violates its contract as described on [`Driver::lend`].
    pub fn lend_authorized<K: NodeKind, N: AuthorizedNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        proof: N::Proof,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        N::authorize(proof);
        self.lend::<K, N, R>(at, f)
    }

    /// Borrows public needs `N` at the given address without an explicit proof.
    ///
    /// Equivalent to calling [`Driver::lend_authorized`] with
    /// [`PublicNeed::public_proof()`].
    ///
    /// Returns `Ok(None)` when there is no live node at `at`,
    /// [`OperateError::Ended`] when the root has ended, or
    /// [`OperateError::Panicked`] after a previous driver entry unwound.
    ///
    /// # Panics
    ///
    /// Any nested [`AuthorizedCapability::proof`] evaluation runs before
    /// entering the driver and does not poison it if it panics.
    ///
    /// Once entered, a panic in the closure `f`, in the work it starts, or
    /// from an [`At`](crate::need::At) locator's [`SelectAt`] contract
    /// violation unwinds through this entry, wakes the outer waker registered
    /// on the last poll, and poisons the driver as described on
    /// [`Driver::lend`].
    pub fn lend_public<K: NodeKind, N: PublicNeed, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(Lent<'a, Q, K, N>) -> R,
    ) -> Result<Option<R>, OperateError>
    where
        Q: Lend<K, N>,
    {
        self.lend_authorized::<K, N, R>(at, N::public_proof(), f)
    }
}

mod loan {
    use super::{Address, Composition, ContextOf, Cow, KeyRoute, RootMut, RootOf};

    /// The live lend point and the resources held for its loan.
    pub struct Loan<'a, Q: Composition> {
        pub(super) root: RootMut<'a, Q>,
        pub(super) context: &'a mut ContextOf<Q>,
        pub(super) address: Address<RootOf<Q>>,
        pub(super) route: Cow<'a, KeyRoute<RootOf<Q>>>,
    }
}
use loan::Loan;

impl<Q: Composition> Loan<'_, Q> {
    fn reborrow(&mut self) -> Loan<'_, Q> {
        Loan {
            root: self.root.reborrow(),
            context: self.context,
            address: self.address,
            route: Cow::Borrowed(&self.route),
        }
    }

    fn at<K: NodeKind, N: Need>(self, at: KeyAddress<RootOf<Q>, K>) -> Self {
        let address = expect_live_plan::<K, N, _>(
            resolve_node(&self.root, at.route()),
            "external lending target",
        );
        Self {
            address,
            route: Cow::Owned(at.into_route()),
            ..self
        }
    }
}

/// Projects one whole loan or one short-loan branch.
#[diagnostic::on_unimplemented(
    message = "this need form is not yet supported for external lending"
)]
pub(crate) trait Project<Q: Composition, K: NodeKind>: Need {
    type Position: Pos;
    fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position>;
}
