//! Which way a full sync may carry.
//!
//! A full sync exchanges what each side holds, and the direction narrows what crosses without
//! changing what the two ends have to agree on. It is one value the Workspace sends to the Vault
//! before either side says what it holds, so both ends carry the same halves.

use rorolala_utils_lazyffi::lazyffi;
use serde::{Deserialize, Serialize};

/// Which way a full sync may carry.
///
/// # FFI
///
/// A `RolaDaemonSyncDirection` the caller fills. The enumerators follow declaration order:
/// `RolaDaemonSyncDirection_Both` is 0, `RolaDaemonSyncDirection_Up` is 1, and
/// `RolaDaemonSyncDirection_Down` is 2. A zeroed request is therefore `Both`, which is what a
/// caller had before the direction existed.
#[lazyffi(export = RolaDaemonSyncDirection)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDirection {
    /// Both directions: each side ends up holding everything the other had.
    #[default]
    Both,
    /// Only what the Workspace holds goes up, and the Vault is the side that changes.
    Up,
    /// Only what the Vault holds comes down, and the Workspace is the side that changes.
    Down,
}

impl SyncDirection {
    /// Whether a run may carry what the Workspace holds to the Vault.
    #[must_use]
    pub const fn moves_up(self) -> bool {
        matches!(self, Self::Up | Self::Both)
    }

    /// Whether a run may carry what the Vault holds to the Workspace.
    #[must_use]
    pub const fn moves_down(self) -> bool {
        matches!(self, Self::Down | Self::Both)
    }
}

#[cfg(test)]
mod tests {
    use super::SyncDirection;

    #[test]
    fn the_default_is_both_directions() {
        assert_eq!(SyncDirection::default(), SyncDirection::Both);
    }

    #[test]
    fn each_direction_names_the_halves_it_carries() {
        assert!(SyncDirection::Up.moves_up() && !SyncDirection::Up.moves_down());
        assert!(!SyncDirection::Down.moves_up() && SyncDirection::Down.moves_down());
        assert!(SyncDirection::Both.moves_up() && SyncDirection::Both.moves_down());
    }
}
