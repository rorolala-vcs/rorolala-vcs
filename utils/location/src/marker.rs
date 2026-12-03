//! Which marker makes a directory a place, and which marker outranks the other.
//!
//! A directory can carry both a Workspace's data directory and a Vault's configuration. The
//! Workspace is the one that answers for it: the work recorded in that directory is the
//! Workspace's, and a Vault read there would keep the index of that work in the work tree itself.
//! Every search for a place reads the two markers through these, so one directory is one place.

use std::path::Path;

use rorolala_utils_constants::{VAULT_CONFIG_PATH, WORKSPACE_DATA_DIR};

/// Whether `dir` holds a Workspace's data directory.
///
/// This is the marker a Workspace is found by, and the one that outranks a Vault's in the same
/// directory.
#[must_use]
pub fn holds_workspace(dir: &Path) -> bool {
    dir.join(WORKSPACE_DATA_DIR).is_dir()
}

/// Whether `dir` is a Vault that no Workspace at the same directory outranks.
///
/// A directory holding a Workspace as well is a Workspace, so it is not a Vault however the
/// configuration beside it is written. A Vault that is reached by being named exactly is not a
/// search and is unaffected: this answers what a walk upwards finds.
#[must_use]
pub fn holds_vault(dir: &Path) -> bool {
    dir.join(VAULT_CONFIG_PATH).exists() && !holds_workspace(dir)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use rorolala_utils_constants::{VAULT_CONFIG_PATH, WORKSPACE_DATA_DIR};

    use super::{holds_vault, holds_workspace};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rorolala-location-marker-{}-{label}",
            std::process::id()
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    #[test]
    fn a_directory_with_neither_marker_is_neither() {
        let dir = scratch("neither");

        assert!(!holds_workspace(&dir));
        assert!(!holds_vault(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vault_alone_is_a_vault() {
        let dir = scratch("vault");
        fs::write(dir.join(VAULT_CONFIG_PATH), b"").unwrap();

        assert!(!holds_workspace(&dir));
        assert!(holds_vault(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_workspace_shadows_a_vault_in_the_same_directory() {
        let dir = scratch("both");
        fs::write(dir.join(VAULT_CONFIG_PATH), b"").unwrap();
        fs::create_dir_all(dir.join(WORKSPACE_DATA_DIR)).unwrap();

        assert!(holds_workspace(&dir));
        assert!(!holds_vault(&dir));

        let _ = fs::remove_dir_all(&dir);
    }
}
