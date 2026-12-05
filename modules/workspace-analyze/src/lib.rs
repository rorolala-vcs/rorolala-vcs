#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

mod cache;
mod error;
pub mod fingerprint;
mod scan;
mod stamp;
mod tree_diff;

pub use cache::{Cache, Entry};
pub use error::*;
pub use scan::{Found, walk};
pub use stamp::{Identity, Stamp, Time};
pub use tree_diff::*;
