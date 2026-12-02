//! Capabilities taken as needs.
use core::marker::PhantomData;

use super::{Need, Pos};
use crate::capability::Capability;

/// The object that a capability assembles from its declared inputs.
pub struct Cap<C>(PhantomData<fn() -> C>);
impl<C: Capability> Need for Cap<C> {
    type View<'t, P: Pos> = C::Object<'t, P::Inner>;
}
