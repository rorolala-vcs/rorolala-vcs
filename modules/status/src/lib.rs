#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
// The `pub(crate)` items are the plumbing between this crate's own modules. `ownership` is
// re-exported by name below, so a `pub` helper there would leave the crate, and the lint reads the
// private module as making `pub` and `pub(crate)` one visibility. Those re-exports are what makes
// them differ.
#![allow(clippy::redundant_pub_crate)]

mod base;
mod existence;
mod ffi;
mod graph;
mod merge;
mod ownership;
mod status;
mod variant_graph;

// The base of a version is read through the index, which is the FFI surface's own business alone; what
// crosses is the standing itself, so the reader beside it is named here rather than re-exported.
pub use base::{Base, Relation, Standing, compare, every, wrong_base};
pub use existence::*;
pub use ffi::*;
pub use graph::*;
pub use merge::*;
pub use ownership::{Unowned, split, tracked_vault, unowned, upstream_version, vault_copy};
pub use status::*;
pub use variant_graph::*;
