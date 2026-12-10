//! The shape produced when a declared loan selects a single node.

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::ExactlyOne {}
}

/// The shape of the view at the selected node.
pub trait Count: sealed::Sealed + 'static {
    /// The view of the selected node, `V`.
    type Out<V>;
}

/// The plan selects exactly one node and supplies its view.
pub struct ExactlyOne;
impl Count for ExactlyOne {
    type Out<V> = V;
}

/// The shape of the node selected by a declared [`At`](super::At) loan.
///
/// `#[derive(Numbered)]` supplies this marker for a component. A hand-written
/// component type can declare it directly.
///
/// [`Count`] is a sealed trait currently implemented only for [`ExactlyOne`]:
/// the declared `At` selector must return a live node carrying the target
/// component, and violating this contract panics when lending. Nodes that may
/// be absent cannot be targeted with [`At`](super::At); model them as
/// [`AtMostOne`](crate::structure::AtMostOne) children in the tree and reach
/// them via [`Under`](super::Under) (whose view shape is
/// [`Optional`](super::Optional)).
pub trait AtTarget {
    /// The result shape of a view at this target.
    type Count: Count;
}
