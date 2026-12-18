#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

mod baseline;
mod closure;
pub mod consts;
mod error;
mod files;
mod merge;
mod node;
mod rules;
mod scan;
mod staging;
mod status;
mod structure;
mod tree;

pub use baseline::Baseline;
pub use closure::{Missing, closure_store_keys, grounded};
pub use error::TreeError;
pub use merge::{Merged, merge};
pub use node::{MAX_DEPTH, NodeEntry, NodeEntryKind, NodeSource, TreeNode, TreeNodes, TreeReader};
pub use rules::TreeRules;
pub use scan::{Positions, Scanned, pinned_positions, scan, scan_positions};
pub use staging::{EntryUpdate, Staging, updates_between};
pub use status::{
    Change, ChangeKind, Conflict, TreeStatus, Untracked, compare, conflict_copy, diff,
};
pub use structure::{EntryKind, EntryRecord, FileMode, TreeEntry, TreeStructure};
pub use tree::{
    Recorded, Tree, is_control_file, marked, read_description, read_storage, read_structure, rekey,
    version_of,
};
