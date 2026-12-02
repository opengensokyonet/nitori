//! Capabilities taken as needs.
use core::marker::PhantomData;

use super::{Need, Pos};
use crate::capability::Capability;

/// The object that a capability assembles from its declared inputs.
///
/// Annotate the `Capability` implementation with
/// [`export_needs`](crate::export_needs) for an automatically generated loan.
/// The composition matches the inputs at this borrow's node. Use
/// [`At`](super::At) to assemble it at a selected node.
pub struct Cap<C>(PhantomData<fn() -> C>);
impl<C: Capability> Need for Cap<C> {
    type View<'t, P: Pos> = C::Object<'t, P::Inner>;
}
