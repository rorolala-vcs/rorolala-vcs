#![doc = include_str!("../README.md")]
#![deny(missing_docs)]
#![deny(warnings)]
#![deny(rust_2018_idioms)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]

use std::path::{Path, PathBuf};

use rorolala_utils_constants::WORKSPACE_KEYS_DIR;
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::Locate;
use rorolala_vault::Vault;
use rorolala_workspace::Workspace;

use rorolala_auth::{Account, Accounts, KeyLocateRule, Member, Members};

pub mod address;
pub mod chunking_read;
pub mod config_read;
pub mod existence;
pub mod fetch;
pub mod gc;
pub mod history_read;
pub mod keys;
pub mod layout_read;
pub mod ownership_read;
pub mod remote;
pub mod status;
pub mod storage_read;
pub mod storage_set;
pub mod tree_refs;
pub mod write;

pub use address::*;
pub use chunking_read::*;
pub use config_read::*;
pub use existence::*;
pub use gc::*;
pub use history_read::*;
pub use layout_read::*;
pub use ownership_read::*;
pub use status::*;
pub use storage_read::*;
pub use storage_set::*;
pub use write::*;

/// Every action this build answers to: the API, its version, and the id it is reached by
pub use rorolala_daemon::APIS;

/// The newest model version of a Layout this build reads
pub use rorolala_layout::LAYOUT_MODEL_VERSION;

/// The newest model version of a store this build reads
pub use rorolala_storage::STORAGE_MODEL_VERSION;

/// Authentication
pub use rorolala_auth as auth;

/// Locating and normalizing local paths
pub use rorolala_utils_location as location;

/// Searching the built-in book: the articles, their descriptions and the fragments a query matched
pub use rorolala_book_search as book_search;

/// Background daemon
pub use rorolala_daemon as daemon;

/// Errors across the C ABI
pub use rorolala_errors as errors;

/// The ignore rules a Workspace or a Vault is managed by
pub use rorolala_ignore as ignore;

/// The reverse dependency index over a version control index
pub use rorolala_inverse_index as inverse_index;

/// The Layout a Workspace and a Vault keep: what each names, and what it holds
pub use rorolala_layout as layout;

/// Reading a Workspace's tree against the Layout it works from
pub use rorolala_workspace_analyze as workspace_analyze;

/// Transport and wire protocol
pub use rorolala_protocol as protocol;

/// Storage of file data, and the layout that places it
pub use rorolala_storage as storage;

/// A directory versioned as one file: its structure, and what a tree version names
pub use rorolala_tree as tree;

/// Client-side workspace
pub use rorolala_workspace as workspace;

/// Server-side vault
pub use rorolala_vault as vault;

/// Version control
pub use rorolala_vcs as vcs;

/// A terminal's other half: the pseudo-terminal a shell is run in
pub use rola_desktop_pty as desktop_pty;

/// The local key roots the current directory sits inside, highest priority first.
///
/// The Workspace comes before the Vault, since it is the copy being worked in, so a key
/// kept there shadows an equally named one in the Vault. The Vault then brings every scope
/// it is admitted to, see [`Vault::key_scopes`], its own first and the Vaults holding it
/// after, so a member kept in a sub-vault is looked for there before the root, and is not
/// found at all by a search that starts above it. The keyring itself does not know what
/// any of those are: this is where their directories are turned into the plain roots it
/// searches.
fn local_roots(vault: Option<&Vault>, workspace: Option<&Workspace>) -> Vec<PathBuf> {
    let mut roots = Vec::new();

    roots.extend(workspace.map(|held| held.get_root().join(WORKSPACE_KEYS_DIR)));
    if let Some(held) = vault {
        roots.extend(held.key_scopes());
    }

    roots
}

/// The Vault the current directory is inside, if it is inside one.
fn current_vault() -> Option<Vault> {
    Vault::locate(&std::env::current_dir().ok()?)
}

/// The Workspace the current directory is inside, if it is inside one.
fn current_workspace() -> Option<Workspace> {
    Workspace::locate(&std::env::current_dir().ok()?)
}

/// The local roots beside a Vault that was already found, and the Workspace the call is
/// made from.
fn roots_beside(vault: &Vault) -> Vec<PathBuf> {
    local_roots(Some(vault), current_workspace().as_ref())
}

/// The local roots the current directory sits inside.
fn roots_here() -> Vec<PathBuf> {
    let vault = current_vault();
    let workspace = current_workspace();

    local_roots(vault.as_ref(), workspace.as_ref())
}

/// Every member whose public key `rule` finds, highest priority first.
///
/// A member is named by a public key, which is meant to be shared, so it is looked for in
/// every scope the rule turns on, the local roots first, then the user's local data
/// directory, the filesystem root, and `ROLA_HOME`, with a name found higher up shadowing
/// the same name below it.
///
/// The local roots are the keys of the Workspace the call is made from and of `vault`, in
/// that order. The members cross as a set, read one index at a time; see [`Members`].
#[must_use]
#[lazyffi(export = rola_member_locate)]
pub fn member_locate(vault: &Vault, rule: &KeyLocateRule) -> Members {
    auth::locate_members(&roots_beside(vault), rule)
}

/// Every member `rule` finds beside the current Workspace, with no Vault to search beside.
///
/// [`member_locate`] takes a Vault because the Vault's own keys are one of the local roots it reads.
/// A caller that has no Vault used to pass a null pointer there, which the export cannot receive;
/// this is the same search with that root left out, and the rule's other scopes still answer. The
/// Workspace is found from the current directory.
///
/// # FFI
///
/// A `RolaMembers` the caller releases with `free_rola_members`.
#[must_use]
#[lazyffi(export = rola_member_locate_local)]
pub fn member_locate_local(rule: &KeyLocateRule) -> Members {
    let workspace = current_workspace();

    auth::locate_members(&local_roots(None, workspace.as_ref()), rule)
}

/// The member named `member_name`, if any scope the rule turns on holds its public key.
///
/// The lazy counterpart of [`member_locate`]: it stops at the first directory that has the
/// key rather than listing every one. The Vault and the Workspace are both looked for from
/// the current directory, since neither is given.
#[must_use]
#[lazyffi(export = rola_member_find)]
pub fn member_find(member_name: &str, rule: &KeyLocateRule) -> Option<Member> {
    auth::find_member(member_name, &roots_here(), rule)
}

/// Every account whose private key `rule` finds, highest priority first.
///
/// An account is named by a private key, which is not shared, so it is only ever looked
/// for in the local roots (beside the Workspace and `vault`, in that order) whatever the
/// rule says about the other scopes. The accounts cross as a set, read one index at a
/// time; see [`Accounts`].
#[must_use]
#[lazyffi(export = rola_account_locate)]
pub fn account_locate(vault: &Vault, rule: &KeyLocateRule) -> Accounts {
    auth::locate_accounts(&roots_beside(vault), rule)
}

/// Every account `rule` finds beside the current Workspace, with no Vault to search beside.
///
/// [`account_locate`] takes a Vault because the Vault's own keys are one of the local roots it reads.
/// A caller that has no Vault used to pass a null pointer there, which the export cannot receive;
/// this is the same search with that root left out, and the rule's other scopes still answer. The
/// Workspace is found from the current directory.
///
/// # FFI
///
/// A `RolaAccounts` the caller releases with `free_rola_accounts`.
#[must_use]
#[lazyffi(export = rola_account_locate_local)]
pub fn account_locate_local(rule: &KeyLocateRule) -> Accounts {
    let workspace = current_workspace();

    auth::locate_accounts(&local_roots(None, workspace.as_ref()), rule)
}

/// Every account whose private key is directly inside `keys`.
///
/// It is the user-scoped counterpart of [`account_locate`]: the caller names the directory that
/// holds the accounts, usually the user's own `rola/<name>/keys`, rather than a Workspace or a
/// Vault. The
/// rule still says which scopes to search, but an account is only ever a private key, so only the
/// local root named here can answer.
#[must_use]
#[lazyffi(export = rola_user_accounts)]
pub fn user_accounts(keys: &Path, rule: &KeyLocateRule) -> Accounts {
    auth::locate_accounts(&[keys.to_path_buf()], rule)
}

/// Every member whose public key is directly inside `keys`.
///
/// It is the user-scoped counterpart of [`member_locate`]. The rule's other scopes are still
/// searched, since a public key is meant to be shared; `keys` is the local root the caller names.
#[must_use]
#[lazyffi(export = rola_user_members)]
pub fn user_members(keys: &Path, rule: &KeyLocateRule) -> Members {
    auth::locate_members(&[keys.to_path_buf()], rule)
}

/// The account named `account_name`, if any scope the rule turns on holds its private key.
///
/// The lazy counterpart of [`account_locate`], which also only looks in the local roots.
/// The Vault and the Workspace are both looked for from the current directory.
#[must_use]
#[lazyffi(export = rola_account_find)]
pub fn account_find(account_name: &str, rule: &KeyLocateRule) -> Option<Account> {
    auth::find_account(account_name, &roots_here(), rule)
}

/// The entries of a tree's structure.
///
/// A tree crosses as the entries its nodes project to rather than as its bytes: the format behind
/// those bytes is this crate's own, and a caller that read them back would be keeping a second copy
/// of it. What a caller is handed is the paths, the kinds and the content each names; a position
/// also says which `Uuid` and version it pins and what the position records about them.
#[lazyffi(export = RolaTreeEntries)]
#[derive(Debug, Clone, Default)]
pub struct TreeEntries {
    /// The entries, in the order the structure writes them.
    entries: Vec<TreeEntry>,
}

#[lazyffi(export = rola_)]
impl TreeEntries {
    /// How many entries the structure holds.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.entries.len()
    }

    /// The entry at `index`, or null past the end.
    #[must_use]
    pub fn at(&self, index: usize) -> Option<TreeEntry> {
        self.entries.get(index).cloned()
    }
}

impl TreeEntries {
    /// The entries `structure` holds, in the order it writes them.
    #[must_use]
    pub fn of(structure: &tree::TreeStructure) -> Self {
        Self {
            entries: structure
                .entries()
                .iter()
                .cloned()
                .map(|entry| TreeEntry { entry })
                .collect(),
        }
    }
}

/// One entry of a tree's structure.
#[lazyffi(export = RolaTreeEntry)]
#[derive(Debug, Clone)]
pub struct TreeEntry {
    /// The entry itself, which holds the path, kind, mode, storage and target, and a position's
    /// record.
    entry: tree::TreeEntry,
}

#[lazyffi(export = rola_)]
impl TreeEntry {
    /// The path, tree-root relative and `/` separated.
    #[must_use]
    pub fn path(&self) -> String {
        self.entry.path().to_owned()
    }

    /// What the path is: `file`, `directory`, `symlink` or `entry`.
    #[must_use]
    pub fn kind(&self) -> String {
        match self.entry.kind() {
            tree::EntryKind::File => "file",
            tree::EntryKind::Directory => "directory",
            tree::EntryKind::Symlink => "symlink",
            tree::EntryKind::Entry => "entry",
        }
        .to_owned()
    }

    /// What a position pins: `file` or `tree`, or an empty string when the path is not a position.
    #[must_use]
    pub fn entry_target_kind(&self) -> String {
        self.entry.record().map_or_else(String::new, |record| {
            if record.is_tree() { "tree" } else { "file" }.to_owned()
        })
    }

    /// The `Uuid` a position follows, or an empty string when the path is not a position.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.entry
            .record()
            .map_or_else(String::new, |record| record.id().to_string())
    }

    /// The version a position pins, as hex, or an empty string when the path is not a position.
    #[must_use]
    pub fn version(&self) -> String {
        self.entry.record().map_or_else(String::new, |record| {
            crate::storage::Key::new(record.version()).hex()
        })
    }

    /// The account that holds a position, or an empty string when none does or the path is not a position.
    #[must_use]
    pub fn owner(&self) -> String {
        self.entry
            .record()
            .and_then(tree::EntryRecord::owner)
            .unwrap_or_default()
            .to_owned()
    }

    /// What a position says about itself, or an empty string when the path is not a position.
    #[must_use]
    pub fn description(&self) -> String {
        self.entry
            .record()
            .map_or("", tree::EntryRecord::description)
            .to_owned()
    }

    /// The cut a position prefers, or an empty string when none is named or the path is not a position.
    #[must_use]
    pub fn preference(&self) -> String {
        self.entry
            .record()
            .and_then(tree::EntryRecord::preference)
            .unwrap_or_default()
            .to_owned()
    }

    /// The mode, when the entry is a file: `regular` or `executable`.
    #[must_use]
    pub fn mode(&self) -> String {
        match self.entry.mode() {
            Some(tree::FileMode::Regular) => "regular",
            Some(tree::FileMode::Executable) => "executable",
            None => "",
        }
        .to_owned()
    }

    /// The key a file's content is stored under, or an empty string.
    #[must_use]
    pub fn storage(&self) -> String {
        self.entry
            .storage()
            .map_or_else(String::new, ToString::to_string)
    }

    /// What a symbolic link points at, or an empty string.
    #[must_use]
    pub fn target(&self) -> String {
        self.entry.target().unwrap_or_default().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use rorolala_layout::{EntryKind as TargetKind, MutableData};
    use rorolala_storage::Key;
    use rorolala_tree::{EntryRecord, FileMode, TreeEntry as RawEntry, TreeStructure};
    use uuid::Uuid;

    use super::TreeEntries;
    use super::{account_find, member_find};

    fn structure() -> TreeStructure {
        TreeStructure::build(
            None,
            [
                RawEntry::file("a.txt", FileMode::Regular, Key::new([1; 32])),
                RawEntry::file("run.sh", FileMode::Executable, Key::new([2; 32])),
                RawEntry::directory("renders"),
                RawEntry::symlink("latest", "a.txt"),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_structure_becomes_entries_with_their_words() {
        let entries = TreeEntries::of(&structure());

        assert_eq!(entries.count(), 4);
        assert!(entries.at(4).is_none());

        let find = |path: &str| {
            (0..entries.count())
                .filter_map(|index| entries.at(index))
                .find(|entry| entry.path() == path)
                .unwrap()
        };

        let file = find("a.txt");
        assert_eq!(file.kind(), "file");
        assert_eq!(file.mode(), "regular");
        assert_ne!(file.storage(), "");
        assert_eq!(file.target(), "");

        assert_eq!(find("run.sh").mode(), "executable");

        let directory = find("renders");
        assert_eq!(directory.kind(), "directory");
        assert_eq!(directory.mode(), "");
        assert_eq!(directory.storage(), "");

        let link = find("latest");
        assert_eq!(link.kind(), "symlink");
        assert_eq!(link.mode(), "");
        assert_eq!(link.target(), "a.txt");
    }

    #[test]
    fn a_position_crosses_with_the_record_it_carries() {
        let file = MutableData::new(
            Some("alice".to_owned()),
            [5; 32],
            "the pinned file".to_owned(),
        )
        .with_preference(Some("maya-binary".to_owned()));
        let tree = MutableData::new(
            Some("bob".to_owned()),
            [6; 32],
            "the pinned tree".to_owned(),
        )
        .with_kind(TargetKind::Tree)
        .with_preference(Some("psd".to_owned()));
        let structure = TreeStructure::build(
            None,
            [
                RawEntry::file("a.txt", FileMode::Regular, Key::new([1; 32])),
                RawEntry::entry(
                    "pinned.psd",
                    EntryRecord::of(Uuid::from_u128(7), &file, Key::new([2; 32])).unwrap(),
                ),
                RawEntry::entry(
                    "pinned-tree",
                    EntryRecord::of(Uuid::from_u128(8), &tree, Key::new([3; 32])).unwrap(),
                ),
            ],
        )
        .unwrap();
        let entries = TreeEntries::of(&structure);
        let find = |path: &str| {
            (0..entries.count())
                .filter_map(|index| entries.at(index))
                .find(|entry| entry.path() == path)
                .unwrap()
        };

        let pinned = find("pinned.psd");
        assert_eq!(pinned.kind(), "entry");
        assert_eq!(pinned.entry_target_kind(), "file");
        assert_eq!(pinned.uuid(), "00000000-0000-0000-0000-000000000007");
        assert_eq!(pinned.version(), Key::new([5; 32]).hex());
        assert_eq!(pinned.owner(), "alice");
        assert_eq!(pinned.description(), "the pinned file");
        assert_eq!(pinned.preference(), "maya-binary");
        assert_eq!(pinned.mode(), "");
        assert_eq!(pinned.storage(), "");
        assert_eq!(pinned.target(), "");

        let outer = find("pinned-tree");
        assert_eq!(outer.kind(), "entry");
        assert_eq!(outer.entry_target_kind(), "tree");
        assert_eq!(outer.uuid(), "00000000-0000-0000-0000-000000000008");
        assert_eq!(outer.version(), Key::new([6; 32]).hex());
        assert_eq!(outer.owner(), "bob");
        assert_eq!(outer.description(), "the pinned tree");
        assert_eq!(outer.preference(), "psd");

        let plain = find("a.txt");
        assert_eq!(plain.entry_target_kind(), "");
        assert_eq!(plain.uuid(), "");
        assert_eq!(plain.version(), "");
        assert_eq!(plain.owner(), "");
        assert_eq!(plain.description(), "");
        assert_eq!(plain.preference(), "");
    }

    #[test]
    fn a_name_nothing_holds_is_not_found_beside_the_current_directory() {
        let rule = rorolala_auth::KeyLocateRule::new();

        assert!(account_find("rola-cov-nobody", &rule).is_none());
        assert!(member_find("rola-cov-nobody", &rule).is_none());
    }
}
