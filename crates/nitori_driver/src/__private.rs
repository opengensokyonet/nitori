//! Support used by documentation examples. Not a stable API.

pub mod calls;

/// Facts and projections consumed by `composition!` for external lending.
#[doc(hidden)]
pub mod lending {
    pub use crate::driver::external::{
        BranchMatch, ChildPath, Descendants, DirectChild, LocalField, MemberCandidates, MemberPath,
        NoReaction, NodeAt, PathRow, PathSlots, ReactionAt, ReactionIndex, ReactionsAt, RequestFor,
        RowSlots, SelectAt, Slot, SlotAt, UniqueMember, VisibleField, member_store,
        member_store_ref,
    };
}
