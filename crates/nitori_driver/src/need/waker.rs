//! The waker of a component: what is woken to call it again.
use core::marker::PhantomData;

use super::{MemberNeed, Need, Pos, Shape};
use crate::structure::NodeIdent;

/// The waker of a component of type `X`, without borrowing that component.
///
#[doc = include_str!("waker.md")]
pub struct WakerOf<X>(PhantomData<fn() -> X>);
impl<X: 'static> Need for WakerOf<X> {
    type View<'t, P: Pos> = ComponentWaker;
}
impl<X: 'static> MemberNeed for WakerOf<X> {
    type Collected<'t, P: Pos> = <P::Shape as Shape>::Out<'t, Self::View<'t, P::Inner>>;
}

/// What [`WakerOf`]`<X>` is lent as: the waker of the component `X` of
/// one node, which the driver made.
///
/// It names the node and the component, and holds nothing of either: it
/// is copied freely, compared, and sent to another thread. Two are equal
/// when they are of the same component of the same node. A node that
/// ended is not woken by it, nor is another node built later under the
/// same key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ComponentWaker {
    node: NodeIdent,
    slot: usize,
}

impl ComponentWaker {
    pub(crate) fn new(node: NodeIdent, slot: usize) -> Self {
        Self { node, slot }
    }
    /// The node it wakes.
    pub(crate) fn node(&self) -> NodeIdent {
        self.node
    }
    /// The component's slot in the node's construction order.
    pub(crate) fn slot(&self) -> usize {
        self.slot
    }
}
