//! The names a tree directory and its own data go by.

/// The directory whose presence makes a directory a tree.
pub const MARK: &str = ".rola-tree";

/// The Workspace's own data directory, which is not part of a tree's work.
pub const DATA: &str = ".rola";

/// The Layout entry id the tree keeps for itself, inside the mark.
///
/// It is what a reading uses to tell a tree that moved from a tree that was lost and another that
/// appeared: the directory carries the id wherever it goes.
pub const ENTRY_ID: &str = rorolala_utils_constants::TREE_ENTRY_ID_FILE;

/// The tree's staging store, inside the mark.
pub const STAGING: &str = "staging";

/// The staged tree structure, inside the staging store.
pub const STAGED_TREE: &str = "tree";

/// The entry changes a commit would carry, inside the staging store.
///
/// It is what the structure cannot say on its own: the structure names the positions a tree holds,
/// but a commit also has to say which of them came from another `Uuid` and which moved to another
/// version, which is what a reader of the version history asks for.
pub const STAGED_ENTRIES: &str = "entries";

/// The tree's baseline, inside the mark.
pub const BASELINE: &str = "base";

/// The root node key of the recorded version, inside the baseline.
///
/// A tree version is a node tree rather than one flat object, so what the baseline keeps is the key
/// of the root node: the nodes themselves live in the store, and a reading of the baseline goes
/// there for them.
pub const BASELINE_ROOT: &str = "tree";

/// The record that keeps the version, the root key and the recorded structure, inside the baseline.
pub const BASELINE_RECORD: &str = "record";

/// The Layout version the baseline copy belongs to, inside the baseline.
pub const BASELINE_VERSION: &str = "version";

/// The digest cache of the files the tree holds, inside the baseline.
pub const BASELINE_ENTRIES: &str = "entries";

/// The description of the next version, inside the mark.
pub const DESCRIPTION: &str = "description";

/// The paths of the merge conflicts waiting in the tree, inside the mark.
pub const CONFLICTS: &str = "conflicts";

/// The lock a run holds while it changes the staging area, inside the mark.
pub const LOCK: &str = "lock";

/// The file of ignore rules a tree may keep at its root, which is part of its work.
pub const IGNORE: &str = ".rolaignore";

/// The marker in the name of a conflict copy.
pub const CONFLICT_MARK: &str = "~theirs";
