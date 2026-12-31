//! Facts shared with the generated lending plans.

pub use super::fields::{LocalField, VisibleField};
pub use super::members::{Descendants, MemberCandidates, UniqueMember, lend_members, live};
pub use super::short::{
    ChildPath, Declared, DirectChild, NoReaction, ReactionAt, ReactionIndex, ReactionsAt,
};
pub use super::tree::{
    BranchMatch, MemberPath, NodeAt, PathRow, PathSlots, RowSlots, Slot, SlotAt, member_store,
    member_store_ref,
};
pub use super::wrappers::{RequestFor, SelectAt};

mod fact_sealed {
    pub trait Sealed {}
}

/// Non-fundamental marker wrapping query parameters of `__private::lending`
/// fact traits so RFC 2451 rejects foreign implementations for another
/// crate's composition.
pub struct Fact<T: ?Sized>(core::marker::PhantomData<fn() -> T>);

impl<T: ?Sized> fact_sealed::Sealed for Fact<T> {}

/// Sealed unpacker for a 1-parameter [`Fact`].
pub trait Fact1: fact_sealed::Sealed {
    /// The wrapped type parameter.
    type First;
}
impl<A> Fact1 for Fact<A> {
    type First = A;
}

/// Sealed unpacker for a 2-parameter [`Fact`].
pub trait Fact2: fact_sealed::Sealed {
    /// The first wrapped type parameter.
    type First;
    /// The second wrapped type parameter.
    type Second;
}
impl<A, B> Fact2 for Fact<(A, B)> {
    type First = A;
    type Second = B;
}

/// Sealed unpacker for a 3-parameter [`Fact`].
pub trait Fact3: fact_sealed::Sealed {
    /// The first wrapped type parameter.
    type First;
    /// The second wrapped type parameter.
    type Second;
    /// The third wrapped type parameter.
    type Third;
}
impl<A, B, C> Fact3 for Fact<(A, B, C)> {
    type First = A;
    type Second = B;
    type Third = C;
}
