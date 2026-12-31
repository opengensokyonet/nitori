//! Support used by documentation examples. Not a stable API.

pub mod calls;

#[doc(hidden)]
pub use crate::react::choice::{ChoiceAt, Conditional};

/// Route and point checks used by the generated composition.
#[doc(hidden)]
pub use crate::driver::operation_capability::{distinct_points, reaction_checks};

/// Facts and projections consumed by `composition!` for external lending.
#[doc(hidden)]
pub mod lending {
    pub use crate::driver::external::facts::{
        BranchMatch, ChildPath, Declared, Descendants, DirectChild, Fact, Fact1, Fact2, Fact3,
        LocalField, MemberCandidates, MemberPath, NoReaction, NodeAt, PathRow, PathSlots,
        ReactionAt, ReactionIndex, ReactionsAt, RequestFor, RowSlots, SelectAt, Slot, SlotAt,
        UniqueMember, VisibleField, lend_members, live, member_store, member_store_ref,
    };
}
