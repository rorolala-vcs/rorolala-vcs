#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

mod algorithm;
pub use algorithm::*;

mod backend;
pub use backend::*;

// Cutting is a domain of its own: the cut a write makes, its general forms, and, in time, the
// per-format policies that claim content by extension. It lives in its own crate because the policy
// registry has to be read by the store, while a policy must be able to implement the trait without
// depending on the store; with both here that is a cycle. It is re-exported rather than named by a
// caller, so nothing above storage knows the crate exists.
pub use rorolala_chunking::*;

mod codec;
pub use codec::*;

mod config;
pub use config::*;

mod error;
pub use error::*;

mod frame;
pub use frame::*;

mod fsck;
pub use fsck::*;

mod key;
pub use key::*;

mod locking;
pub use locking::*;

mod manifest;
pub use manifest::*;

mod pack;
pub use pack::*;

// The paths a store lays its objects down at are the store's own business, not part of what a
// caller asks of it, see `internals`.
pub mod internals;

mod presence;
pub use presence::*;

mod set;
pub use set::*;

pub mod protocols;

pub mod transfer;

mod version;
pub use version::*;

/// Reads the first eight bytes of `bytes` as a big-endian number, and the rest after them.
///
/// Three formats this crate writes (a manifest, a pack index and a transfer's key list) lead with a
/// count and then read a run of fixed-width fields, so the one way to take a number off the front of
/// a byte string is kept here rather than written three times.
pub(crate) fn split_u64(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (head, rest) = bytes.split_at_checked(size_of::<u64>())?;
    let head: [u8; 8] = head.try_into().ok()?;

    Some((u64::from_be_bytes(head), rest))
}

/// The store Rorolala keeps, wherever one of them is kept.
///
/// It is the one implementation [`protocols`] holds today, kept re-exported here so that what
/// a Workspace or a Vault hands back is one name rather than a path through the module it is
/// implemented in.
pub use protocols::RorolalaStorage;

/// A run of entries being written into packs, and a run of entries being read out of them.
///
/// Both are named here for the same reason [`RorolalaStorage`] is: a caller keeps one in a field
/// or hands it to a function, and a type it cannot write down it cannot do either with.
pub use protocols::{Batch, ObjectBatch, PublishReport};

/// The bytes a content is read as, named here for the same reason [`Batch`] is.
///
/// A content read is a run of ranges of mapped files and of buffers, so a caller that takes one of
/// the two boundaries, [`StorageBackend`] or [`TransferableBackend`], can name its answer without
/// depending on the crate the run is defined in.
pub use rorolala_utils_mapped::Bytes;

/// A collecting run's plan and its report, named here for the same reason [`Batch`] is.
///
/// The packing and the laying-out say their work through a `Progress`, the one
/// `rorolala_utils_progress` hands out, so that type is re-exported beside them rather than making
/// a caller name the crate it comes from.
pub use protocols::{CollectPlan, CollectReport};
pub use rorolala_utils_progress::Progress;
