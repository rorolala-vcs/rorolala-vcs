#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
// Some modules keep an item of theirs to the crate, and the glob re-exports below would carry a `pub`
// one out: the marker's name and the reading of it are the Layout's own business. The lint reads the
// private modules as making `pub` and `pub(crate)` the same visibility; the re-exports are what makes
// them differ.
#![allow(clippy::redundant_pub_crate)]

mod bytes;
mod data;
mod error;
mod layout;
mod log;
mod path;
mod record;
mod slot;
mod snapshot;
mod version;

pub use data::*;
pub use error::*;
pub use layout::*;
pub use path::*;
pub use version::*;
