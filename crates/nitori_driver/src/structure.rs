//! The structure of a tree: node kinds, the storage of their children,
//! nodes, typed paths and the driver's addresses.
//!
//! The code that uses the driver declares its structure. A node kind
//! ([`NodeKind`]) lists its children as [`SlotVec`] or [`AtMostOne`] entries.
//! The kinds below a kind are declared the same way, so the
//! structure is a tree of kinds with one root. A kind may not be its own
//! child or descendant, and is at one place of the structure only.
//!
//! What a node holds comes from the parts: each part lists a share
//! ([`Share`]) for each kind of node it extends
//! ([`Part::Shares`](crate::component::Part::Shares)) and keeps nothing in
//! the other kinds; a node's data is the list of the parts' shares
//! ([`KindFor::Data`]). The parts do not enter the structure:
//! a typed path ([`Step`], [`End`]) and an address ([`Address`]) follow from
//! the kinds alone, whatever the parts are.
mod address;
mod child_access;
mod edit;
mod kind;
mod layout;
mod node;
mod path;
pub(crate) mod route;
mod route_info;
mod segmented;
mod segmented_edits;
mod segmented_parts;
mod segmented_routes;
mod segmented_shares;
mod segmented_stores;
mod share;
mod storage;

pub use address::{Address, ChildAddresses, KeyAddress, KeyRoute, resolve_node};
pub(crate) use address::{resolve_ident, resolve_stores};
pub use child_access::{ChildMut, ChildRef};
#[cfg(test)]
pub(crate) use edit::insert;
pub use edit::{MoveError, OccupiedError};
pub use kind::{
    ChildEntry, ChildIndex, ChildList, ChildOfKind, ChildrenOf, HandleAt, KeyAt, KindAt, NoChild,
    NoStore, NodeKind, StorageAt,
};
#[doc(hidden)]
pub use layout::{PartsWithRows, RowLayout, StoredRow, check_stored_row};
pub(crate) use node::NodeIdent;
#[doc(hidden)]
pub use node::RootBorrow;
pub use node::access::NodeRead;
#[cfg(test)]
pub(crate) use node::with_test_serials;
pub use node::{ChildAt, ChildStores, ChildViews, ChildrenMut, KindFor, Node, NodeMut};
pub use path::{
    Append, End, FromAddress, KeyedPath, NodePath, ParentPath, PathFrom, SplitLast, Step,
};
pub(crate) use route_info::RouteInfo;
pub(crate) use segmented_routes::AtChild;
pub use share::Share;
pub(crate) use share::ShareAt;
pub use storage::{AtMostOne, ChildStorage, Occupied, SlotVec, Store, StoreOf};
pub(crate) use storage::{OptionStorage, SlotStorage};
