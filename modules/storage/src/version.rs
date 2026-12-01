//! The model version a store's content is written in.
//!
//! A store is more than the files it holds: what is under `obj/`, what a pack carries, what
//! `manifest/` names, and what an index says about them are one shape, and changing that shape
//! changes what a build can read. The version is the number that shape is at, so a build can say
//! whether it understands a store before it writes a byte into it rather than after.
//!
//! It is stated in the store's own `rolast.toml`, so it travels with the content and is read
//! without opening anything else. Only newer versions are refused: a store written by an older
//! build is a store this one still reads, which is what keeps an upgrade from needing a migration.

use std::path::PathBuf;

use crate::StorageConfigError;

/// The model version this build writes and reads.
///
/// It is the highest version this build understands, and a store states the version it is at.
pub const STORAGE_MODEL_VERSION: u16 = 1;

/// The first model version there was.
///
/// A store that states no version was written before there was one to state, and it was written in
/// this.
pub const FIRST_STORAGE_MODEL_VERSION: u16 = 1;

/// A model version this build does not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelTooNew {
    /// The version found.
    pub found: u16,
    /// The newest version this build reads.
    pub max: u16,
}

impl ModelTooNew {
    /// This, as the failure about the store whose configuration is at `path`.
    #[must_use]
    pub fn about(self, path: impl Into<PathBuf>) -> StorageConfigError {
        StorageConfigError::VersionTooNew {
            path: path.into(),
            found: self.found,
            max: self.max,
        }
    }
}

/// Whether a store written in `found` is one this build reads.
///
/// # Errors
///
/// Returns [`ModelTooNew`] when `found` is above [`STORAGE_MODEL_VERSION`]: the store was written
/// by a build that knows a shape this one does not, and reading it would be guessing at that shape.
pub const fn accept(found: u16) -> Result<(), ModelTooNew> {
    if found > STORAGE_MODEL_VERSION {
        return Err(ModelTooNew {
            found,
            max: STORAGE_MODEL_VERSION,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{FIRST_STORAGE_MODEL_VERSION, ModelTooNew, STORAGE_MODEL_VERSION, accept};

    #[test]
    fn the_first_version_is_one_a_store_without_one_is_read_as() {
        assert_eq!(FIRST_STORAGE_MODEL_VERSION, STORAGE_MODEL_VERSION);
    }

    #[test]
    fn the_version_this_build_writes_is_accepted() {
        assert!(accept(STORAGE_MODEL_VERSION).is_ok());
        assert!(accept(FIRST_STORAGE_MODEL_VERSION).is_ok());
    }

    #[test]
    fn a_newer_version_names_what_it_found_and_what_this_build_reads() {
        let too_new = accept(STORAGE_MODEL_VERSION + 1).unwrap_err();

        assert_eq!(
            too_new,
            ModelTooNew {
                found: STORAGE_MODEL_VERSION + 1,
                max: STORAGE_MODEL_VERSION,
            }
        );
    }
}
