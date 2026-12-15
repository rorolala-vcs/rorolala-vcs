//! Puts a path on one version, and settles the tree against the Layout it works from.
//!
//! Two things meet here. The plain one is [`align_entry`]: a path, a version, and what the record
//! says about it, which is what a checkout or the C ABI asks for. The other is the whole of
//! `rola align`: a reading of the tree against the Layout, and what a run then does about one path
//! the reading found, whether that is confirming a loss, confirming or taking back a move, asserting
//! one, or putting content back.
//!
//! The order of the second is here rather than in the command because it is a sequence of writes to
//! one Workspace: the reading is taken once, what it found is acted on once, and a run that stops
//! partway leaves exactly what it had already written. The command chooses a mode and says the
//! results in its own words; a failure that has no category of its own is said in the words the
//! command hands in through [`Messages`], and the watching a fetch reports to comes in through
//! [`Carry::progress`].

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use log::info;
use rorolala_auth::Account;
use rorolala_errors::Failure as _;
use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{EntryKind, Layout, LayoutError, LayoutPath, MutableData};
use rorolala_protocol::VaultAddress;
use rorolala_storage::{Blake3Hash, Key, StorageSet};
use rorolala_tree::{
    Change as TreeChange, ChangeKind as TreeChangeKind, EntryKind as TreeEntryKind, EntryRecord,
    Staging, Tree, TreeReader, TreeStatus, TreeStructure,
};
use rorolala_utils_constants::WORKSPACE_IGNORE_RULES_DIR;
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_utils_progress::Progress;
use rorolala_vault::Vault;
use rorolala_vcs::VCSIndex;
use rorolala_workspace::{Merging, Pending, Workspace};
use rorolala_workspace_analyze::{
    Cache, PathRename, Stamp, TreeDiff, cache_path, entry_of, fingerprint, tree_diff,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::fetch::Sources;
use crate::status::{VariantMove, variant_moves};
use crate::write::bring::write_worktree;
use crate::write::entry::{self, PlaceKind, Position};
use crate::write::journal::{content_of, files_under};
use crate::write::request::{Common, WriteCommon};
use crate::write::storage::extract_file;
use crate::write::{
    Cancellation, WriteError, WriteProgress,
    checkout::{Restored, WriteRestore, restore, restore_vault},
    layout::set_all,
};

/// Puts the content of `version` at `path` and makes the entry say what `owner`, `description` and
/// `preference` say.
///
/// # Errors
///
/// Returns the failures [`restore`] names, and [`WriteError::Layout`] when the entry cannot be
/// written.
pub fn align_entry(
    workspace: &Workspace,
    cwd: &Path,
    path: &str,
    version: &str,
    owner: Option<&str>,
    description: &str,
    preference: Option<&str>,
) -> Result<Restored, WriteError> {
    let restored = restore(workspace, cwd, path, version)?;
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;

    align_in(&layout, &restored, owner, description, preference)
}

/// Puts the content of `version` at `path` in a Vault and makes the entry say what `owner`,
/// `description` and `preference` say.
///
/// # Errors
///
/// Returns the failures [`restore_vault`] names, and [`WriteError::Layout`] when the entry cannot
/// be written.
pub fn align_vault_entry(
    vault: &Vault,
    cwd: &Path,
    path: &str,
    version: &str,
    owner: Option<&str>,
    description: &str,
    preference: Option<&str>,
) -> Result<Restored, WriteError> {
    let restored = restore_vault(vault, cwd, path, version)?;
    let layout = vault.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;

    align_in(&layout, &restored, owner, description, preference)
}

/// Writes the entry an aligned path now names, in one call.
fn align_in(
    layout: &Layout,
    restored: &Restored,
    owner: Option<&str>,
    description: &str,
    preference: Option<&str>,
) -> Result<Restored, WriteError> {
    set_all(
        layout,
        restored.id,
        *restored.version.digest(),
        owner,
        description,
        preference,
    )?;

    Ok(restored.clone())
}

/// Puts a path under a Workspace on one version and writes what the record says about it.
///
/// # FFI
///
/// A `RolaWriteRestore *` the caller releases with `free_rola_write_restore`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `owner` and `preference`
/// are empty when the entry has none.
///
/// It is the single-entry form: it aligns one path with one version. The `rola_write_align` export
/// is the whole `rola align` workflow, which takes a request document instead.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and the failures
/// [`align_entry`] names.
#[lazyffi(export = rola_write_align_entry)]
pub fn align_entry_at(
    directory: &Path,
    path: &str,
    version: &str,
    owner: &str,
    description: &str,
    preference: &str,
) -> Result<WriteRestore, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let aligned = align_entry(
        &workspace,
        directory,
        path,
        version,
        (!owner.is_empty()).then_some(owner),
        description,
        (!preference.is_empty()).then_some(preference),
    )?;

    Ok(WriteRestore::of(aligned.id, &aligned.version))
}

/// Puts a path under a Vault on one version and writes what the record says about it.
///
/// # FFI
///
/// A `RolaWriteRestore *` the caller releases with `free_rola_write_restore`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `owner` and `preference`
/// are empty when the entry has none.
///
/// # Errors
///
/// Returns [`WriteError::NoVault`] when no Vault holds `directory`, and the failures
/// [`align_vault_entry`] names.
#[lazyffi(export = rola_write_align_vault)]
pub fn align_vault_at(
    directory: &Path,
    path: &str,
    version: &str,
    owner: &str,
    description: &str,
    preference: &str,
) -> Result<WriteRestore, WriteError> {
    let vault = Vault::locate(directory).ok_or(WriteError::NoVault)?;
    let aligned = align_vault_entry(
        &vault,
        directory,
        path,
        version,
        (!owner.is_empty()).then_some(owner),
        description,
        (!preference.is_empty()).then_some(preference),
    )?;

    Ok(WriteRestore::of(aligned.id, &aligned.version))
}

/// How alike two text files have to be to count as the same file moved, when nothing is said.
///
/// It is the same default `rola layout tree-diff` reads the tree with, since a move this acts on is
/// one that reading found.
const DEFAULT_ALIKE: f32 = 0.6;

/// What an alignment is to do with the one path a run named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Confirm that a path the Layout names but the tree does not hold is gone.
    Delete,
    /// Confirm the move the path is a side of.
    Rename,
    /// Take back the move the path is a side of, leaving a loss and a gain.
    Break,
    /// Assert that the path moved to the path named here.
    Move(String),
    /// Put a moved file back where the Layout names it.
    RestoreMove,
    /// Put a changed file back to the version the Layout names.
    RestoreModify,
    /// Put a file inside a tree back to what the tree has staged for it.
    RestoreStaged,
    /// Put a deleted file back, taking the version the Layout names out of the store.
    RestoreDelete,
    /// Do whichever of the three a path put back needs.
    Restore,
}

/// What an alignment is to do with the one path a run named, as a request document names it.
///
/// It is [`Mode`] with a wire spelling, so a C caller can name the same choice a command line does.
/// The document carries the choice in `kind`, and `move_to` also carries where the path went.
///
/// # FFI
///
/// A `RolaWriteAlignMode` the caller fills: `tag` selects the variant and the payload companion
/// it names holds `move_to`'s path. The path is borrowed for the call and released by the caller.
#[lazyffi(export = RolaWriteAlignMode)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlignMode {
    /// Confirm that a path the Layout names but the tree does not hold is gone.
    Delete,
    /// Confirm the move the path is a side of.
    Rename,
    /// Take back the move the path is a side of, leaving a loss and a gain.
    Break,
    /// Assert that the path moved to the path named here.
    MoveTo {
        /// Where the path moved to, read against the Workspace root.
        path: String,
    },
    /// Put a moved file back where the Layout names it.
    RestoreMove,
    /// Put a changed file back to the version the Layout names.
    RestoreModify,
    /// Put a file inside a tree back to what the tree has staged for it.
    RestoreStaged,
    /// Put a deleted file back, taking the version the Layout names out of the store.
    RestoreDelete,
    /// Do whichever of the three a path put back needs.
    Restore,
}

impl From<&AlignMode> for Mode {
    fn from(mode: &AlignMode) -> Self {
        match mode {
            AlignMode::Delete => Self::Delete,
            AlignMode::Rename => Self::Rename,
            AlignMode::Break => Self::Break,
            AlignMode::MoveTo { path } => Self::Move(path.clone()),
            AlignMode::RestoreMove => Self::RestoreMove,
            AlignMode::RestoreModify => Self::RestoreModify,
            AlignMode::RestoreStaged => Self::RestoreStaged,
            AlignMode::RestoreDelete => Self::RestoreDelete,
            AlignMode::Restore => Self::Restore,
        }
    }
}

/// What a run may do beside what its mode says.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Put a move back in content as well as in place, for the modes it means something for.
    pub completely: bool,
    /// Select an entry the ignore rules govern anyway.
    pub include_ignored: bool,
}

/// What an alignment did to one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    /// A lost path was confirmed gone.
    Deleted,
    /// A move was confirmed.
    Moved,
    /// A move was taken back.
    Broke,
    /// A move was asserted for the next reading.
    Asserted,
    /// A moved file was put back where the Layout names it.
    RestoredMove,
    /// A moved file was put back where and as the Layout names it.
    RestoredCompletely,
    /// A changed file was put back to the version the Layout names.
    RestoredModify,
    /// A deleted file was put back, taken out of the store.
    RestoredDelete,
    /// A variant file was put back, ending the wait to be joined.
    RestoredMerge,
    /// A merge waiting on a variant file was ended, and its record taken away.
    Unmerged,
}

/// One path an alignment acted on.
#[derive(Debug, Clone)]
pub struct Item {
    /// What was done with it.
    pub did: Did,
    /// What it was done to.
    pub what: String,
}

/// Why a run will not do what it was asked.
///
/// A refusal is a decision rather than a failure: the command turns one into its own words and exit
/// code, while [`WriteError`] is what the library could not do at all.
#[derive(Debug, Clone)]
pub enum Refusal {
    /// The path names nothing the run's mode could act on.
    Argument,
    /// The path is one the ignore rules govern, so it cannot be selected.
    Ignored {
        /// What was named.
        path: String,
    },
    /// The path is an ordinary file inside a tree, which alignment does not settle.
    NotAnEntry {
        /// What was named.
        path: String,
    },
    /// The path is not one the Layout names and the tree does not hold.
    NotLost {
        /// What was named.
        path: String,
    },
    /// The path is not a change against a version the Layout names.
    NotModified {
        /// What was named.
        path: String,
    },
    /// A tree has nothing staged for the path named.
    NotStaged {
        /// What was named.
        path: String,
    },
    /// The path is neither a move, a change, nor a deletion, so there is nothing to put back.
    NotRestorable {
        /// What was named.
        path: String,
    },
    /// Putting a file back would land on one already there.
    RestoreExists {
        /// Where it would land.
        path: String,
    },
    /// The path is not a side of a move the reading found.
    NoRename {
        /// What was named.
        path: String,
    },
    /// A run was asked to take back a move of two files that hold the same bytes.
    RealMove {
        /// Where the Layout named it.
        from: String,
        /// Where the tree holds it.
        to: String,
    },
    /// What a move names cannot be moved onto.
    Move {
        /// What was named.
        path: String,
        /// What is wrong with it.
        kind: MoveKind,
    },
    /// A per-file mode was asked of a tree.
    TreeUnsupported,
    /// A Layout change names a path that is already there.
    LayoutExists,
    /// A Layout change names a path that is not there.
    LayoutMissing,
    /// The Layout failed for another reason.
    LayoutFailed {
        /// What the Layout said.
        cause: String,
    },
    /// The run stopped for a reason the caller has the words for.
    Failed {
        /// What the caller says about it.
        cause: String,
    },
}

/// The ways what a move names cannot be moved onto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    /// It is not a file inside the Workspace.
    Missing,
    /// It is not a tree inside the Workspace.
    NotATree,
    /// The Layout already names it.
    Tracked,
}

/// What an alignment came to.
#[derive(Debug)]
pub enum Outcome {
    /// What was done to the paths named, in the order it was done.
    Paths(Vec<Item>),
    /// One tree's work was put back, named as the Layout names it.
    Tree {
        /// The tree's path in the Layout.
        path: String,
    },
    /// One file inside a tree was put back.
    TreeFile {
        /// The file as a person knows it.
        path: String,
        /// Whether it came from what the tree has staged rather than the version it records.
        staged: bool,
    },
    /// The run refused to act, and names why.
    Refused(Refusal),
}

/// One file an alignment wrote, removed or renamed, as it stood before and after.
///
/// A run records a path only where it actually wrote, removed or renamed a file, so an unchanged
/// restore records nothing and pays nothing for reading the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEffect {
    /// The path of the file, as the journal records it.
    pub path: String,
    /// The content key before, or nothing when there was no file.
    pub before: Option<String>,
    /// The content key after, or nothing when the file is gone.
    pub after: Option<String>,
}

/// The files a run touched, gathered so a path touched twice is one effect.
#[derive(Debug, Default)]
struct FileEffects {
    /// By path, so the effects come out in path order and a path touched twice keeps the reading
    /// before the first touch and the reading after the last.
    files: BTreeMap<String, FileEffect>,
}

impl FileEffects {
    /// Records `path` with what it held before and after one operation.
    fn record(&mut self, path: &Path, before: Option<String>, after: Option<String>) {
        let path = path.display().to_string();
        match self.files.entry(path.clone()) {
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().after = after;
            }
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(FileEffect {
                    path,
                    before,
                    after,
                });
            }
        }
    }

    /// Records the two readings of the paths one operation touched.
    fn record_around(
        &mut self,
        before: &BTreeMap<PathBuf, Option<String>>,
        after: &BTreeMap<PathBuf, Option<String>>,
    ) {
        let mut paths: BTreeSet<PathBuf> = before.keys().cloned().collect();
        paths.extend(after.keys().cloned());

        for path in paths {
            let before = before.get(&path).cloned().flatten();
            let after = after.get(&path).cloned().flatten();
            self.record(&path, before, after);
        }
    }

    /// The recorded effects, in path order.
    fn into_files(self) -> Vec<FileEffect> {
        self.files.into_values().collect()
    }
}

/// What one alignment came to, and what it had to bring to come to it.
///
/// The two are one value because a run that stops still says what it brought: a restore that asked
/// for content and then failed has fetched that content all the same, and a caller that dropped the
/// count would leave the reader thinking nothing crossed.
#[derive(Debug)]
pub struct Settled {
    /// What the run did, or the write that stopped it.
    pub outcome: Result<Outcome, WriteError>,
    /// What each Vault handed over while the run worked, in the order they were asked.
    pub took: Vec<(String, usize)>,
    /// The files the run wrote, removed or renamed, in path order.
    pub files: Vec<FileEffect>,
}

impl Settled {
    /// A run that came to `outcome` without bringing anything or touching a file.
    const fn of(outcome: Result<Outcome, WriteError>) -> Self {
        Self {
            outcome,
            took: Vec::new(),
            files: Vec::new(),
        }
    }
}

/// The words an alignment says a failure in.
///
/// A word the library could print itself would be the one place a command could not translate, so
/// the words that have no category of their own come from the caller.
#[derive(Debug, Clone)]
pub struct Messages {
    /// The Layout records no version for what is being put back.
    pub not_recorded: String,
    /// The tree holds a path this build cannot write back.
    pub unsupported: String,
}

impl Default for Messages {
    fn default() -> Self {
        Self {
            not_recorded: "the tree records no version yet".to_owned(),
            unsupported: "the tree holds a path this build cannot write back".to_owned(),
        }
    }
}

/// What one alignment works over: the Workspace, the parts a restore reads, and the Vaults it may ask.
pub struct Carry<'a> {
    /// The Workspace being worked in.
    pub workspace: &'a Workspace,
    /// The Layout being worked in.
    pub layout: &'a Layout,
    /// The directory the run was made in, which a name is read from.
    pub cwd: &'a Path,
    /// The rules the run selects with, the empty set when the run includes the ignored.
    pub rules: &'a IgnoreRuleSet,
    /// The store content is read out of, when the run has one.
    pub storage: Option<&'a StorageSet>,
    /// The index that says which version names which object, when the run has one.
    pub index: Option<&'a VCSIndex>,
    /// The account a variant file is brought in as, when the run knows one.
    pub account: Option<&'a Account>,
    /// The Vaults content may be brought from, the one the run named first.
    pub candidates: &'a [(String, VaultAddress)],
    /// Whether the run may reach a Vault at all.
    pub offline: bool,
    /// How many reads a transfer keeps in flight, which is never less than one.
    pub concurrency: usize,
    /// What a fetch says while it runs. Nothing else in a run has a bar of its own.
    pub progress: &'a Progress,
    /// The words a failure with no category of its own is said in.
    pub messages: &'a Messages,
    /// The runtime the run's reads and writes are waited on.
    ///
    /// One runtime serves the whole run: making one per restored file would cost more than the
    /// reads it waits on, and a restore of many files would pay that cost for every one of them.
    pub runtime: &'a tokio::runtime::Runtime,
}

/// One `rola align` run, as a request document names it.
///
/// The fields are the run's: the [`Common`] every write shares, the path it acts on, the one
/// [`AlignMode`] it acts with, and the two flags the command line spells `--completely` and
/// `--include-ignored`. The document is one object, and `common`'s fields sit beside `path`
/// because they are flattened:
///
/// ```json
/// {"workspace":"D:/work","path":"a.txt","mode":{"kind":"delete"}}
/// ```
///
/// A relative `path`, and a relative `path` in a `move_to` mode, is read against the Workspace root:
/// a C or C# caller has no process directory the run could mean, so the root the request names is
/// the whole of where a name is read from.
///
/// [`align_at`] reads one from the C caller's fields; a Rust caller makes a [`AlignRequest`] and
/// calls [`run`](AlignRequest::run).
#[derive(Debug, Deserialize)]
pub struct AlignRequest {
    /// The Workspace, the account, the target and the rest of what every write shares.
    #[serde(flatten)]
    common: Common,
    /// The path the run acts on, read against the Workspace root.
    path: String,
    /// What the run does with the path.
    mode: AlignMode,
    /// Whether a move is put back in content as well as in place.
    #[serde(default)]
    completely: bool,
    /// Whether an entry the ignore rules govern may be selected anyway.
    #[serde(default)]
    include_ignored: bool,
}

/// An alignment a C caller asks for.
///
/// # FFI
///
/// A `RolaWriteAlignRequest` the caller fills. Every `const char *` is borrowed for the call and
/// released by the caller, so nothing here is freed when the call returns. A relative `path`, and a
/// relative path in a `move_to` mode, is read against the Workspace root.
#[lazyffi(export = RolaWriteAlignRequest, input)]
#[derive(Debug, Clone)]
pub struct AlignInput {
    /// The Workspace, the account, the target and the rest of what every write shares.
    pub common: WriteCommon,
    /// The path the run acts on, read against the Workspace root.
    pub path: String,
    /// What the run does with the path.
    pub mode: AlignMode,
    /// Whether a move is put back in content as well as in place.
    pub completely: bool,
    /// Whether an entry the ignore rules govern may be selected anyway.
    pub include_ignored: bool,
}

impl From<AlignInput> for AlignRequest {
    fn from(input: AlignInput) -> Self {
        Self {
            common: input.common.into(),
            path: input.path,
            mode: input.mode,
            completely: input.completely,
            include_ignored: input.include_ignored,
        }
    }
}

/// Settles the tree against the Layout for the one path a run named.
///
/// The mode is the command's choice; what it means for the path is read here. A path inside a tree
/// is settled as the tree's own entry, or as one file of its structure, before anything is fetched;
/// every other path is read against a fresh reading of the tree, and the reading's verdict is what
/// the mode acts on. Content a restore writes is brought from the Vaults [`Carry`] names only when
/// the store does not hold it.
///
/// `cancellation` is checked before the run touches anything and between the items of every loop
/// that acts on many paths, so a run asked to stop stops between two paths and leaves the ones
/// already written.
///
/// # Errors
///
/// The outcome is [`WriteError::Cancelled`] when `cancellation` was set before the run or between
/// the steps of a long one, [`WriteError::NoStore`] or [`WriteError::NoIndex`] when a mode needs
/// content that cannot be reached, and whatever the write itself failed with. A decision the run
/// makes rather than a failure is [`Outcome::Refused`], which is an outcome and not an error.
pub fn settle(
    carry: &Carry<'_>,
    given: &str,
    mode: &Mode,
    options: Options,
    cancellation: &Cancellation,
) -> Settled {
    let settled = settle_outcome(carry, given, mode, options, cancellation);

    log_outcome(&settled.outcome);

    settled
}

/// What [`settle`] does, before it says what it did.
fn settle_outcome(
    carry: &Carry<'_>,
    given: &str,
    mode: &Mode,
    options: Options,
    cancellation: &Cancellation,
) -> Settled {
    if cancellation.is_cancelled() {
        return Settled::of(Err(WriteError::Cancelled));
    }

    let root = normalize(carry.workspace.get_root());
    let target = match target_of(carry, &root, given, options, mode) {
        Ok(target) => target,
        Err(Stop::Refused(refusal)) => return Settled::of(Ok(Outcome::Refused(refusal))),
        Err(Stop::Failed(error)) => return Settled::of(Err(error)),
    };

    let tree_path = match &target {
        Target::Entry(entry) => {
            let sources = match sources_of(carry) {
                Ok(sources) => sources,
                Err(error) => return Settled::of(Err(error)),
            };
            let content = Content::new(carry, sources.as_ref());
            let outcome = settle_entry(carry, &root, entry, mode, options, &content, cancellation);
            let took = sources.as_ref().map_or_else(Vec::new, Sources::took);

            return finish_settled(carry, content, outcome, took, &root);
        }
        Target::Layout { tree } => tree.clone(),
    };

    // A tree root is one unit of work: `--restore` and `--restore-delete` put the whole of it back
    // to what the Layout records, rather than a file's content at a path. A move and a deletion
    // are settled as the one Layout entry the tree is.
    //
    // Which paths are trees is read from the Layout rather than from the mark on disk: a tree whose
    // directory was deleted has no mark to find, and what a restore writes then is the whole tree
    // again, mark and baseline included, rather than the structure's bytes in a file at its path.
    if let Some(tree_path) = &tree_path {
        if matches!(mode, Mode::Restore | Mode::RestoreDelete) {
            let content = Content::new(carry, None);
            let outcome = restore_tracked_tree(
                carry,
                &root,
                tree_path,
                options.completely,
                cancellation,
                &content,
            );

            return finish_settled(carry, content, outcome, Vec::new(), &root);
        }

        // A per-file content mode has nothing to settle for a tree, and a move the reading found is
        // a move of the entry rather than of a file inside it.
        if matches!(mode, Mode::RestoreModify | Mode::RestoreStaged)
            || !matches!(
                mode,
                Mode::Rename | Mode::Delete | Mode::Move(_) | Mode::RestoreMove
            )
        {
            return Settled::of(Ok(Outcome::Refused(Refusal::TreeUnsupported)));
        }
    }

    // Content a restore writes comes out of the store, and the store may not hold it: what is
    // missing is asked of the Vaults the run was handed. A run that cannot say which account it
    // acts as has none to ask, and then restores only what is here.
    let sources = match sources_of(carry) {
        Ok(sources) => sources,
        Err(error) => return Settled::of(Err(error)),
    };
    let content = Content::new(carry, sources.as_ref());
    let outcome = after_tree(carry, &root, given, mode, options, &content, cancellation);
    let took = sources.as_ref().map_or_else(Vec::new, Sources::took);

    finish_settled(carry, content, outcome, took, &root)
}

/// What a run came to, with the cache of what it put back and the files it touched.
///
/// A run that wrote nothing puts no cache entry back: reading and writing the cache for an unchanged
/// restore would cost more than the restore did and would leave a cache where none was asked for.
fn finish_settled(
    carry: &Carry<'_>,
    content: Content<'_, '_>,
    outcome: Result<Outcome, WriteError>,
    took: Vec<(String, usize)>,
    root: &Path,
) -> Settled {
    let outcome = match outcome {
        Ok(outcome) => flush_restored(carry, &content, root).map(|()| outcome),
        Err(error) => {
            let _ = flush_restored(carry, &content, root);
            Err(error)
        }
    };
    let files = content.into_files();

    Settled {
        outcome,
        took,
        files,
    }
}

impl AlignRequest {
    /// Runs the alignment the request names.
    ///
    /// It reads what the run works over in the order a command does: the Workspace, the Layout it
    /// works in, the Workspace root a relative name is read against, and then the parts a restore may
    /// need. The account and the Vault are read tolerantly, since a plain restore reads only what
    /// the store already holds: a run that has neither still puts content back, while a Vault the
    /// request names is asked first when content is missing.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::NoWorkspace`] when no Workspace holds the request's directory,
    /// [`WriteError::NoLayout`] or [`WriteError::Layout`] when the Layout cannot be read, and
    /// whatever [`settle`] names. A decision the run makes rather than a failure is
    /// [`Outcome::Refused`], which is an outcome and not an error.
    pub fn run(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Outcome, WriteError> {
        let common = &self.common;
        let workspace = common.workspace()?;
        let layout = common.layout(&workspace)?;
        let cwd = normalize(workspace.get_root());
        let account = common.account(&workspace).ok();
        let storage = common.store(&workspace).ok();
        let index = common.index(&workspace).ok();
        let candidates = candidates_of(common, &workspace);
        let rules = request_rules(&workspace, self.include_ignored);
        let messages = Messages::default();
        let runtime = tokio::runtime::Runtime::new().map_err(internal)?;

        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            cwd: &cwd,
            rules: &rules,
            storage: storage.as_ref(),
            index: index.as_ref(),
            account: account.as_ref(),
            candidates: &candidates,
            offline: common.offline,
            concurrency: common.concurrency.max(1),
            progress,
            messages: &messages,
            runtime: &runtime,
        };

        settle(
            &carry,
            &self.path,
            &Mode::from(&self.mode),
            Options {
                completely: self.completely,
                include_ignored: self.include_ignored,
            },
            cancellation,
        )
        .outcome
    }
}

/// Says what an alignment did, for the side the run was made on.
fn log_outcome(outcome: &Result<Outcome, WriteError>) {
    let Ok(outcome) = outcome else {
        return;
    };

    match outcome {
        Outcome::Paths(items) => {
            for item in items {
                info!(target: "rola::align", "{} `{}`.", did_word(item.did), item.what);
            }
        }
        Outcome::Tree { path } => {
            info!(target: "rola::align", "restored tree `{path}`.");
        }
        Outcome::TreeFile { path, staged } => {
            let what = if *staged { "staged file" } else { "file" };

            info!(target: "rola::align", "restored {what} `{path}`.");
        }
        Outcome::Refused(_) => {}
    }
}

/// The Vaults a request may bring content from, the one it reaches for first.
///
/// [`Common::candidates`] lists the Vaults the Workspace bound, and puts the one a named target
/// reaches for first. An address target is one the Workspace never bound, so it is not in that list
/// at all and is put ahead of it here: it is still the Vault the request says to ask.
fn candidates_of(common: &Common, workspace: &Workspace) -> Vec<(String, VaultAddress)> {
    let mut candidates = common.candidates(workspace).unwrap_or_default();
    if let Ok(reached) = common.vault(workspace)
        && reached.name.is_empty()
    {
        candidates.insert(0, (reached.name, reached.address));
    }

    candidates
}

/// What an alignment came to, as the C ABI hands it over.
///
/// `kind` says which of the four shapes it is: `paths`, `tree`, `tree_file` or `refused`. The other
/// fields say nothing for a kind that does not use them, so a caller reads the ones its kind names.
/// The refusal, which only the `refused` kind carries, is reached through [`WriteAlign::refusal`]
/// and crosses as a handle of its own.
///
/// # FFI
///
/// A `RolaWriteAlign *` the caller releases with `free_rola_write_align`. `_kind` says which shape
/// it is; `_paths_count` and `_paths_at` answer the `paths` kind, each a `RolaWriteAlignEntry *`
/// released with `free_rola_write_align_entry`; `_path` and `_staged` answer the `tree` and
/// `tree_file` kinds; and `_refusal` answers the `refused` kind with a `RolaWriteAlignRefusal *`
/// released with `free_rola_write_align_refusal`, or null for the other kinds. Every `char *` is
/// released with `free_string`.
#[lazyffi(export = RolaWriteAlign)]
#[derive(Debug, Clone, Default)]
pub struct WriteAlign {
    /// Which of the four shapes the run answered with.
    kind: String,
    /// What was done to each path, for the `paths` kind.
    paths: Vec<WriteAlignEntry>,
    /// The tree or tree file the run put back, for the `tree` and `tree_file` kinds.
    path: String,
    /// Whether a tree file came from what the tree has staged, for the `tree_file` kind.
    staged: bool,
    /// Why the run refused to act, for the `refused` kind.
    refusal: Option<WriteAlignRefusal>,
}

impl WriteAlign {
    /// The answer an alignment's outcome is handed over as.
    fn of(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Paths(items) => Self {
                kind: "paths".to_owned(),
                paths: items.iter().map(WriteAlignEntry::of).collect(),
                ..Self::default()
            },
            Outcome::Tree { path } => Self {
                kind: "tree".to_owned(),
                path: path.clone(),
                ..Self::default()
            },
            Outcome::TreeFile { path, staged } => Self {
                kind: "tree_file".to_owned(),
                path: path.clone(),
                staged: *staged,
                ..Self::default()
            },
            Outcome::Refused(refusal) => Self {
                kind: "refused".to_owned(),
                refusal: Some(WriteAlignRefusal::of(refusal)),
                ..Self::default()
            },
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteAlign {
    /// Which of the four shapes the run answered with.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// How many paths the run acted on, which is zero for the kinds that acted on none.
    #[must_use]
    pub const fn paths_count(&self) -> usize {
        self.paths.len()
    }

    /// One path the run acted on, or null past the end.
    #[must_use]
    pub fn paths_at(&self, index: usize) -> Option<WriteAlignEntry> {
        self.paths.get(index).cloned()
    }

    /// The tree or tree file the run put back, or an empty string for the kinds that put none back.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// Whether a tree file came from what the tree has staged, which is false for every other kind.
    #[must_use]
    pub const fn staged(&self) -> bool {
        self.staged
    }

    /// Why the run refused to act, or null for a run that acted.
    #[must_use]
    pub fn refusal(&self) -> Option<WriteAlignRefusal> {
        self.refusal.clone()
    }
}

/// One path an alignment acted on.
///
/// # FFI
///
/// A `RolaWriteAlignEntry *` the caller releases with `free_rola_write_align_entry`. `_did` and
/// `_what` each return a `char *` the caller releases with `free_string`.
#[lazyffi(export = RolaWriteAlignEntry)]
#[derive(Debug, Clone, Default)]
pub struct WriteAlignEntry {
    /// What was done with the path.
    did: String,
    /// What it was done to.
    what: String,
}

impl WriteAlignEntry {
    /// The answer one settled path is handed over as.
    fn of(item: &Item) -> Self {
        Self {
            did: did_word(item.did).to_owned(),
            what: item.what.clone(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteAlignEntry {
    /// What was done with the path.
    #[must_use]
    pub fn did(&self) -> String {
        self.did.clone()
    }

    /// What it was done to.
    #[must_use]
    pub fn what(&self) -> String {
        self.what.clone()
    }
}

/// Why an alignment refused to act, as the C ABI hands it over.
///
/// `kind` names the refusal, and the other fields say what the refusal that kind carries is about.
/// A field a kind does not use is empty: `path` for `argument`, `tree_unsupported`,
/// `layout_exists` and `layout_missing`; `from` and `to` for everything but `real_move`;
/// `move_kind` for everything but `move`; `cause` for everything but `layout_failed` and `failed`.
///
/// # FFI
///
/// A `RolaWriteAlignRefusal *` the caller releases with `free_rola_write_align_refusal`. `_kind`,
/// `_path`, `_from`, `_to`, `_move_kind` and `_cause` each return a `char *` the caller releases
/// with `free_string`.
#[lazyffi(export = RolaWriteAlignRefusal)]
#[derive(Debug, Clone, Default)]
pub struct WriteAlignRefusal {
    /// What the refusal is, as `snake_case`.
    kind: String,
    /// What was named.
    path: String,
    /// Where the Layout named the move, for a move between two entries.
    from: String,
    /// Where the tree holds the move, for a move between two entries.
    to: String,
    /// What is wrong with a move's destination, for a `move` refusal.
    move_kind: String,
    /// What the Layout or the run said, for a refusal that carries words.
    cause: String,
}

impl WriteAlignRefusal {
    /// The answer one refusal is handed over as.
    fn of(refusal: &Refusal) -> Self {
        let mut answer = Self {
            kind: refusal_word(refusal).to_owned(),
            ..Self::default()
        };

        match refusal {
            Refusal::Ignored { path }
            | Refusal::NotLost { path }
            | Refusal::NotAnEntry { path }
            | Refusal::NotModified { path }
            | Refusal::NotStaged { path }
            | Refusal::NotRestorable { path }
            | Refusal::RestoreExists { path }
            | Refusal::NoRename { path } => answer.path.clone_from(path),
            Refusal::RealMove { from, to } => {
                answer.from.clone_from(from);
                answer.to.clone_from(to);
            }
            Refusal::Move { path, kind } => {
                answer.path.clone_from(path);
                move_kind_word(*kind).clone_into(&mut answer.move_kind);
            }
            Refusal::LayoutFailed { cause } | Refusal::Failed { cause } => {
                answer.cause.clone_from(cause);
            }
            Refusal::Argument
            | Refusal::TreeUnsupported
            | Refusal::LayoutExists
            | Refusal::LayoutMissing => {}
        }

        answer
    }
}

#[lazyffi(export = rola_)]
impl WriteAlignRefusal {
    /// What the refusal is, as `snake_case`.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// What was named, or an empty string for a refusal that names nothing.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// Where the Layout named the move, or an empty string for every other refusal.
    #[must_use]
    pub fn from(&self) -> String {
        self.from.clone()
    }

    /// Where the tree holds the move, or an empty string for every other refusal.
    #[must_use]
    pub fn to(&self) -> String {
        self.to.clone()
    }

    /// What is wrong with a move's destination, or an empty string for every other refusal.
    #[must_use]
    pub fn move_kind(&self) -> String {
        self.move_kind.clone()
    }

    /// What the Layout or the run said, or an empty string for a refusal that carries no words.
    #[must_use]
    pub fn cause(&self) -> String {
        self.cause.clone()
    }
}

/// The word an alignment reports one action by.
const fn did_word(did: Did) -> &'static str {
    match did {
        Did::Deleted => "deleted",
        Did::Moved => "moved",
        Did::Broke => "broke",
        Did::Asserted => "asserted",
        Did::RestoredMove => "restored_move",
        Did::RestoredCompletely => "restored_completely",
        Did::RestoredModify => "restored_modify",
        Did::RestoredDelete => "restored_delete",
        Did::RestoredMerge => "restored_merge",
        Did::Unmerged => "unmerged",
    }
}

/// The word an alignment reports one refusal by.
const fn refusal_word(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::Argument => "argument",
        Refusal::Ignored { .. } => "ignored",
        Refusal::NotAnEntry { .. } => "not_an_entry",
        Refusal::NotLost { .. } => "not_lost",
        Refusal::NotModified { .. } => "not_modified",
        Refusal::NotStaged { .. } => "not_staged",
        Refusal::NotRestorable { .. } => "not_restorable",
        Refusal::RestoreExists { .. } => "restore_exists",
        Refusal::NoRename { .. } => "no_rename",
        Refusal::RealMove { .. } => "real_move",
        Refusal::Move { .. } => "move",
        Refusal::TreeUnsupported => "tree_unsupported",
        Refusal::LayoutExists => "layout_exists",
        Refusal::LayoutMissing => "layout_missing",
        Refusal::LayoutFailed { .. } => "layout_failed",
        Refusal::Failed { .. } => "failed",
    }
}

/// The word an alignment reports one move's fault by.
const fn move_kind_word(kind: MoveKind) -> &'static str {
    match kind {
        MoveKind::Missing => "missing",
        MoveKind::NotATree => "not_a_tree",
        MoveKind::Tracked => "tracked",
    }
}

/// Runs the whole `rola align` workflow for a request a C caller fills and answers what it came
/// to.
///
/// # FFI
///
/// `request` is a `RolaWriteAlignRequest` the caller fills and keeps; every `const char *` in it is
/// borrowed for the call and released by the caller. `progress` is the `RolaProgress *` the run
/// says its events to, and `cancellation` is the `RolaCancellation *` it checks. The outcome is a
/// `RolaWriteAlign *` the caller releases with `free_rola_write_align`, whose `_kind` says which of
/// the four answers it is. A failure is a `RolaWriteError *` the caller releases with
/// `free_rola_write_error`.
///
/// # Errors
///
/// Returns whatever [`AlignRequest::run`] names.
#[lazyffi(export = rola_write_align)]
pub fn align_at(
    request: &AlignInput,
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteAlign, WriteError> {
    let request: AlignRequest = request.clone().into();
    let watching = crate::write::progress::watching(progress);
    let outcome = request.run(&watching, cancellation)?;

    Ok(WriteAlign::of(&outcome))
}

/// The Vaults a run may bring content from, or nothing when it has no account to speak as.
///
/// The progress the caller handed in is what the exchanges report to, and the concurrency is what a
/// transfer of many keys is spread over.
///
/// # Errors
///
/// Returns [`WriteError::Internal`] when the runtime the exchanges are waited on could not be made.
fn sources_of<'a>(carry: &Carry<'a>) -> Result<Option<Sources<'a>>, WriteError> {
    let Some(account) = carry.account else {
        return Ok(None);
    };
    let sources = Sources::new(
        carry.workspace,
        account,
        carry.candidates.to_vec(),
        carry.offline,
    )
    .map_err(internal)?
    .reporting(carry.progress.clone())
    .with_concurrency(carry.concurrency);

    Ok(Some(sources))
}

/// The steps of a run that has a Layout path to settle, once anything a tree needed is done.
///
/// The reading is taken before the selection is read from it, and the selection is what the ignore
/// rules are asked about: a path the rules govern is refused before any of it is written.
#[allow(
    clippy::too_many_lines,
    reason = "it is one reading of the tree followed by the one thing the mode says about it, and a split would pass the same seven values through a second signature"
)]
fn after_tree(
    carry: &Carry<'_>,
    root: &Path,
    given: &str,
    mode: &Mode,
    options: Options,
    content: &Content<'_, '_>,
    cancellation: &Cancellation,
) -> Result<Outcome, WriteError> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    let layout = carry.layout;

    // The reading is taken unfiltered: a variant file the tree holds somewhere unexpected is found
    // among the untagged, and the ignore rules filtering them would hide exactly the files a merge
    // is waiting for. The rules' say over the run is made at the selection instead, below.
    let diff = tree_diff(
        layout,
        carry.workspace,
        DEFAULT_ALIKE,
        &IgnoreRuleSet::empty(),
    )
    .map_err(internal)?;

    let selected = match select(root, carry.cwd, given, &diff) {
        Ok(selected) => selected,
        Err(refusal) => return Ok(Outcome::Refused(refusal)),
    };

    // What the ignore rules govern cannot be selected for settling: an entry the rules cover is
    // refused, unless the Layout already names it, since the rules have no jurisdiction over what
    // is tracked, or the reading found it to be where a tracked file moved, which is the work's own
    // and no rule's. `--include-ignored` is the run saying it means it.
    if !options.include_ignored {
        let governed = match &selected {
            Selector::One(path) => {
                layout.id_of(path).is_none() && !selectable(carry.rules, path, &diff.renamed)
            }
            Selector::Under(prefix) => {
                !prefix.is_empty() && carry.rules.is_ignore(Path::new(prefix), true)
            }
        };

        if governed {
            let path = match &selected {
                Selector::One(path) => path.as_str().to_owned(),
                Selector::Under(prefix) => prefix.clone(),
            };

            return Ok(Outcome::Refused(Refusal::Ignored { path }));
        }
    }

    // A variant file is not a path the Layout names, so the ways a Layout path is settled do not
    // apply to it. It may be where the record says or somewhere a move put it, and what settles it
    // is ending the merge, putting its file back, or writing down where it moved to.
    let mut merging = Merging::read(root);
    let moves = moved_variants(carry, &merging, root, content, &diff);

    if let Selector::One(path) = &selected {
        let at = merging.variant_of(layout, path);
        let found = moves
            .iter()
            .find(|pair| &pair.from == path || &pair.to == path);

        if let Some(target) = at
            .map(Pending::target)
            .or_else(|| found.map(|pair| pair.target))
        {
            let variant = at
                .map(|pending| *pending.variant())
                .or_else(|| found.map(|pair| pair.variant));

            return match mode {
                Mode::Delete => single(unmerge(&mut merging, root, target, path)),
                Mode::Rename => found.map_or(Ok(Outcome::Refused(Refusal::Argument)), |pair| {
                    single(relocate_variant(
                        carry,
                        &mut merging,
                        root,
                        target,
                        &pair.from,
                        &pair.to,
                    ))
                }),
                Mode::Move(to) => single(assert_variant_move(
                    carry,
                    &mut merging,
                    root,
                    target,
                    path,
                    to,
                )),
                Mode::Restore | Mode::RestoreModify | Mode::RestoreDelete => variant
                    .map_or(Ok(Outcome::Refused(Refusal::Argument)), |variant| {
                        single(restore_variant(path, root, content, variant))
                    }),
                _ => Ok(Outcome::Refused(Refusal::Argument)),
            };
        }
    }

    match (mode, &selected) {
        (Mode::Delete, Selector::One(path)) => {
            single(delete(carry, &diff, &mut merging, root, path))
        }
        (Mode::Rename, Selector::One(path)) => single(rename(carry, &diff, &merging, path, root)),
        (Mode::Break, Selector::One(path)) => single(take_back(carry, &diff, path, root)),
        (Mode::Move(target), Selector::One(path)) => {
            single(assert_move(carry, &diff, path, root, target))
        }
        (Mode::RestoreMove, Selector::One(path)) => single(restore_move(
            carry,
            &diff,
            path,
            root,
            content,
            options.completely,
            cancellation,
        )),
        (Mode::RestoreModify, Selector::One(path)) => {
            single(restore_modify(carry, &diff, path, root, content))
        }
        (Mode::RestoreStaged, Selector::One(path)) => Ok(Outcome::Refused(Refusal::NotStaged {
            path: path.as_str().to_owned(),
        })),
        (Mode::RestoreDelete, Selector::One(path)) => {
            single(restore_delete(carry, &diff, path, root, content))
        }
        (Mode::Restore, Selector::One(path)) => single(restore_whichever(
            carry,
            &diff,
            path,
            root,
            content,
            options.completely,
            cancellation,
        )),
        (Mode::Restore, Selector::Under(prefix)) => paths(restore_all(
            carry,
            &diff,
            prefix,
            root,
            content,
            options.completely,
            cancellation,
        )),
        // A directory or `.` names many files, and only putting them back acts on many at once.
        (_, Selector::Under(_)) => Ok(Outcome::Refused(Refusal::Argument)),
    }
}

/// What a mode acts on: the one path named, or every path under a directory the run was made in.
enum Selector {
    /// One path, named by what was written.
    One(LayoutPath),
    /// Every path under the directory whose prefix this is, `""` naming the whole tree.
    Under(String),
}

/// Where content a restore writes comes from, and where an object the store lacks may be asked of.
///
/// Two lifetimes because the store and the index are borrowed from the run while the sources own
/// their own borrows of the Workspace and the account: the sources outlive the content that reads
/// them and cannot be made to share its lifetime.
struct Content<'s, 'b> {
    /// The store the content is read out of, when the run has one.
    storage: Option<&'s StorageSet>,
    /// The index that says which version names which object, when the run has one.
    index: Option<&'s VCSIndex>,
    /// Where an object the store does not hold may be brought from.
    sources: Option<&'s Sources<'b>>,
    /// The runtime the run's reads and writes are waited on.
    runtime: &'s tokio::runtime::Runtime,
    /// The paths the run put back to the version the Layout names, whose cache entries are written
    /// once for the whole run.
    restored: RefCell<BTreeSet<LayoutPath>>,
    /// The files the run wrote, removed or renamed.
    effects: RefCell<FileEffects>,
}

impl<'s, 'b> Content<'s, 'b> {
    /// The content a run writes with, reading the store, index, sources and runtime the run holds.
    fn new(carry: &'s Carry<'s>, sources: Option<&'s Sources<'b>>) -> Self {
        Self {
            storage: carry.storage,
            index: carry.index,
            sources,
            runtime: carry.runtime,
            restored: RefCell::new(BTreeSet::new()),
            effects: RefCell::new(FileEffects::default()),
        }
    }

    /// The files the run touched, in path order.
    fn into_files(self) -> Vec<FileEffect> {
        self.effects.into_inner().into_files()
    }
}

/// Why one step of an alignment stopped: a refusal the command words, or a write that failed.
enum Stop {
    /// The run cannot be done as asked, for a reason the command words.
    Refused(Refusal),
    /// The run stopped for a reason the library reports.
    Failed(WriteError),
}

impl From<Refusal> for Stop {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<WriteError> for Stop {
    fn from(error: WriteError) -> Self {
        Self::Failed(error)
    }
}

/// One path's item as the outcome of a run.
fn single(item: Result<Item, Stop>) -> Result<Outcome, WriteError> {
    paths(item.map(|item| vec![item]))
}

/// Every path's items as the outcome of a run, a refusal staying a refusal.
fn paths(items: Result<Vec<Item>, Stop>) -> Result<Outcome, WriteError> {
    match items {
        Ok(items) => Ok(Outcome::Paths(items)),
        Err(Stop::Refused(refusal)) => Ok(Outcome::Refused(refusal)),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// A step that answered only done or stopped, as the outcome of a run.
fn step(step: Result<(), Stop>, outcome: Outcome) -> Result<Outcome, WriteError> {
    match step {
        Ok(()) => Ok(outcome),
        Err(Stop::Refused(refusal)) => Ok(Outcome::Refused(refusal)),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// The failure a step the library has no category for is answered with, in its own words.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a call site hands over the error it already holds and drops, and a borrowed one would make every step write an `&` for a value nothing else needs"
)]
fn internal(error: impl ToString) -> WriteError {
    WriteError::Internal {
        reason: error.to_string(),
    }
}

/// The refusal a change to the Layout did not apply as, told apart the way a Layout command tells it.
fn layout_refusal(error: &LayoutError) -> Refusal {
    match error {
        LayoutError::AlreadyExists => Refusal::LayoutExists,
        LayoutError::NotFound => Refusal::LayoutMissing,
        other => Refusal::LayoutFailed {
            cause: other.to_string(),
        },
    }
}

/// Reads what was written into what the run is to act on.
///
/// What is written is a path where the run was made, as a shell would read it: `.` is the directory
/// the run is in and everything under it, and `..` climbs from there. A name that lands on a
/// directory selects everything under it, except a directory the reading found to be a side of a
/// move: a tree is a directory, and a move of one is settled as the one entry it is, not as every
/// path under it.
///
/// # Errors
///
/// Answers with [`Refusal::Argument`] when the path reaches out of the Workspace, or names nothing
/// a Layout could.
fn select(root: &Path, cwd: &Path, given: &str, diff: &TreeDiff) -> Result<Selector, Refusal> {
    let absolute = normalize(&resolve(cwd, given));

    let Ok(relative) = absolute.strip_prefix(root) else {
        return Err(Refusal::Argument);
    };

    if absolute.is_dir() {
        if let Ok(path) = LayoutPath::from_relative(relative)
            && diff
                .renamed
                .iter()
                .any(|pair| pair.from == path || pair.to == path)
        {
            return Ok(Selector::One(path));
        }

        return Ok(Selector::Under(prefix(relative)));
    }

    LayoutPath::from_relative(relative)
        .map(Selector::One)
        .map_err(|_| Refusal::Argument)
}

/// Whether `path` may be selected by a run reading with `rules`: not ignored, or a move's
/// destination, which a rule is not written against.
///
/// The destinations are the tree reading's own: a file that turned out to be where a tracked path
/// went is already the work's, however the rules read its new place.
fn selectable(rules: &IgnoreRuleSet, path: &LayoutPath, renames: &[PathRename]) -> bool {
    if renames.iter().any(|rename| rename.to == *path) {
        return true;
    }

    !rules.is_ignore(Path::new(path.as_str()), false)
}

/// The rules a tree's own work is read by, loaded without a word.
///
/// The command warns when a rules file cannot be read; the library has no words of its own, and a
/// tree put back is the work being asked for, so a rules file that does not read is read as none.
/// The rules are the Workspace's whatever the run said about the ignored: what a tree never
/// recorded is what `--completely` takes out, and that is not the ignore rules' question.
fn tree_rules(workspace: &Workspace) -> IgnoreRuleSet {
    IgnoreRuleSet::load(
        &workspace.get_root().join(WORKSPACE_IGNORE_RULES_DIR),
        workspace.get_root(),
    )
    .unwrap_or_else(|_| IgnoreRuleSet::empty())
}

/// The rules a request selects with, the empty set when it includes what they govern.
///
/// The command warns when a rules file cannot be read; the library has no words of its own, and a
/// request that includes the ignored is saying the rules do not select at all, so both end as the
/// empty set.
fn request_rules(workspace: &Workspace, include_ignored: bool) -> IgnoreRuleSet {
    if include_ignored {
        return IgnoreRuleSet::empty();
    }

    tree_rules(workspace)
}

/// The tree a Layout path sits in, when the Layout records one above it.
///
/// The path itself is looked at first, then its parents, the Workspace root last: a run that names
/// a file inside a tree is naming the tree, a file inside the root tree is naming the root tree, and
/// a run that names a tree whose directory is gone is still naming a tree. The Layout is the reading
/// because the mark on disk is what a deleted tree no longer has.
fn find_tracked_tree(layout: &Layout, relative: &Path) -> Option<LayoutPath> {
    let relative = normalize(relative);
    let mut components: Vec<&str> = relative
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;

    loop {
        let path = if components.is_empty() {
            LayoutPath::root()
        } else {
            LayoutPath::from_relative(Path::new(&components.join("/"))).ok()?
        };

        if let Some(id) = layout.id_of(&path)
            && layout
                .entry(id)
                .is_some_and(|data| data.kind() == EntryKind::Tree)
        {
            return Some(path);
        }

        if components.is_empty() {
            return None;
        }
        components.pop();
    }
}

/// Where a path a run named sits: a Layout path, or a position a tree holds.
enum Target {
    /// A path settled against the outer reading: outside any tree, or a tree's own root.
    Layout {
        /// The tree the path is the root of, when it is one.
        tree: Option<LayoutPath>,
    },
    /// A position a tree holds, settled as the entry it is.
    Entry(Box<EntryTarget>),
}

/// A position inside a tree, as a run reads it.
struct EntryTarget {
    /// The tree that holds it.
    tree: Tree,
    /// The tree's path in the Layout.
    tree_path: LayoutPath,
    /// The target's path, from the Workspace root.
    path: LayoutPath,
    /// The target's path, from the tree root, `/` separated.
    relative: String,
    /// Where the position is held in the tree's base structure, tree-root relative.
    ///
    /// It is `relative` when the structure holds the position there, and where the entry is when
    /// the target is the destination side of a move the reading found.
    held: String,
    /// What the position records.
    record: EntryRecord,
    /// The tree's reading of what it records, stages and holds in the work.
    status: TreeStatus,
    /// Whether the tree's own staging structure holds the position outright.
    direct: bool,
    /// Whether the position is in the recorded structure while the staging area has removed it.
    ///
    /// The restore modes still find it there, so a removal can be put back before it is committed.
    staged_deleted: bool,
}

/// Runs `read` with the four records a position resolution reads.
fn with_scope<T>(
    carry: &Carry<'_>,
    read: impl FnOnce(&entry::Scope<'_>) -> Result<T, WriteError>,
) -> Result<T, WriteError> {
    let Some(store) = carry.storage else {
        return Err(WriteError::NoStore);
    };
    let Some(index) = carry.index else {
        return Err(WriteError::NoIndex);
    };
    let scope = entry::Scope {
        workspace: carry.workspace,
        layout: carry.layout,
        index,
        store,
        runtime: carry.runtime,
    };

    read(&scope)
}

/// The path of `target` from `tree_root`, `/` separated, when it is strictly inside the tree.
fn relative_to(tree_root: &Path, target: &Path) -> Option<String> {
    let relative = target.strip_prefix(tree_root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }

    relative
        .components()
        .map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

/// The tree a destination path lands in, read from the directory holding it.
///
/// The directory itself is not asked, so a Layout tree moved into another tree is a place inside
/// the tree that now holds it rather than a tree of its own, mark and all.
fn target_tree(root: &Path, target: &LayoutPath) -> Option<entry::InsideTree> {
    let disk = normalize(&root.join(target.to_path_buf()));
    let parent = disk.parent()?;
    let tree = Tree::locate(root, parent).ok()?;
    let relative = disk.strip_prefix(tree.root()).ok()?;
    let parts = relative
        .components()
        .map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    let path = parts.join("/");

    (!path.is_empty()).then_some(entry::InsideTree { tree, path })
}

/// The Layout path of `relative` inside the tree at `tree_path`, or the relative path itself for a
/// root tree.
fn layout_in(tree_path: &LayoutPath, relative: &str) -> Option<LayoutPath> {
    if tree_path.is_root() {
        LayoutPath::from_relative(Path::new(relative)).ok()
    } else {
        LayoutPath::new(&format!("{}/{}", tree_path.as_str(), relative)).ok()
    }
}

/// The move the tree's reading found for `relative`, when it found one for a position.
fn rename_in<'a>(status: &'a TreeStatus, relative: &str) -> Option<&'a TreeChange> {
    status
        .unstaged
        .iter()
        .chain(status.staged.iter())
        .find(|change| {
            change.change == TreeChangeKind::Renamed
                && change.record.is_some()
                && (change.path == relative || change.old_path.as_deref() == Some(relative))
        })
}

/// The path `given` names, as a Layout path, a tree root, or a position inside a tree.
#[allow(
    clippy::too_many_lines,
    reason = "one classification reading the Layout, the tree's base and the restore fallback"
)]
fn target_of(
    carry: &Carry<'_>,
    root: &Path,
    given: &str,
    options: Options,
    mode: &Mode,
) -> Result<Target, Stop> {
    let absolute = normalize(&resolve(carry.cwd, given));
    let relative = absolute
        .strip_prefix(root)
        .map_err(|_| Stop::Refused(Refusal::Argument))?;
    let path = if relative.as_os_str().is_empty() {
        LayoutPath::root()
    } else {
        LayoutPath::from_relative(relative).map_err(|_| Stop::Refused(Refusal::Argument))?
    };
    let tree_path = find_tracked_tree(carry.layout, relative);
    let tree_root = tree_path
        .as_ref()
        .map(|tree| normalize(&root.join(tree.to_path_buf())));
    let is_tree_root = tree_root.as_ref().is_some_and(|root| absolute == *root);

    if carry.layout.id_of(&path).is_some() {
        return Ok(Target::Layout {
            tree: is_tree_root.then_some(tree_path).flatten(),
        });
    }

    let Some(tree_path) = tree_path else {
        return Ok(Target::Layout { tree: None });
    };
    if is_tree_root {
        return Ok(Target::Layout {
            tree: Some(tree_path),
        });
    }

    let Some(tree_root) = tree_root else {
        return Ok(Target::Layout { tree: None });
    };
    let Some(inside) = relative_to(&tree_root, &absolute) else {
        return Ok(Target::Layout { tree: None });
    };

    let Ok(tree) = Tree::open(root, &tree_root) else {
        // A tree whose directory or mark is gone has no structure to read; a path inside it is
        // settled as the whole tree the Layout still names, the way a tree root is.
        return Ok(Target::Layout {
            tree: Some(tree_path),
        });
    };
    let ignored_rules = if options.include_ignored {
        None
    } else {
        Some(
            tree.rules(carry.rules.clone())
                .map_err(|error| Stop::Failed(internal(error)))?,
        )
    };

    let read = with_scope(carry, |scope| {
        let status = scope
            .runtime
            .block_on(tree.status(
                carry.layout,
                scope.index,
                scope.store,
                carry.rules.clone(),
                options.include_ignored,
            ))
            .map_err(internal)?;
        let base = entry::base_structure(scope, &tree)?;

        let (held, record, direct, staged_deleted) =
            if let Some(record) = entry::record_at(scope, &base, &inside)? {
                let direct = base
                    .entry(&inside)
                    .is_some_and(|entry| entry.kind() == TreeEntryKind::Entry);
                (inside.clone(), record, direct, false)
            } else if let Some(change) = rename_in(&status, &inside) {
                let Some(record) = change.record.clone() else {
                    return Ok(None);
                };
                let held = if change.path == inside {
                    change.old_path.clone().unwrap_or_else(|| inside.clone())
                } else {
                    change.path.clone()
                };
                let direct = base
                    .entry(&held)
                    .is_some_and(|entry| entry.kind() == TreeEntryKind::Entry);
                (held, record, direct, false)
            } else if matches!(
                mode,
                Mode::Restore
                    | Mode::RestoreDelete
                    | Mode::RestoreModify
                    | Mode::RestoreStaged
                    | Mode::RestoreMove
            ) {
                // A removal already staged leaves the position in the recorded structure: the
                // restore modes still find it there, so the removal can be put back before the
                // tree version that would commit it is recorded.
                let recorded = scope
                    .runtime
                    .block_on(tree.recorded_structure(scope.layout, scope.index, scope.store))
                    .map_err(internal)?;
                let Some(record) = entry::record_at(scope, &recorded, &inside)? else {
                    return Ok(None);
                };
                let direct = recorded
                    .entry(&inside)
                    .is_some_and(|entry| entry.kind() == TreeEntryKind::Entry);
                (inside.clone(), record, direct, true)
            } else {
                return Ok(None);
            };

        Ok(Some(EntryTarget {
            tree: tree.clone(),
            tree_path: tree_path.clone(),
            path: path.clone(),
            relative: inside,
            held,
            record,
            status,
            direct,
            staged_deleted,
        }))
    });

    match read {
        Ok(Some(entry)) => {
            if ignored_rules
                .is_some_and(|rules| rules.ignored(&entry.relative, entry.record.is_tree()))
            {
                return Err(Stop::Refused(Refusal::Ignored {
                    path: entry.path.as_str().to_owned(),
                }));
            }

            Ok(Target::Entry(Box::new(entry)))
        }
        Ok(None) => Err(Stop::Refused(Refusal::NotAnEntry {
            path: path.as_str().to_owned(),
        })),
        Err(error) => Err(Stop::Failed(error)),
    }
}

/// The prefix the paths under `relative` share, or `""` for the Workspace root itself, which is the
/// one directory with no name of its own.
fn prefix(relative: &Path) -> String {
    LayoutPath::from_relative(relative)
        .map_or_else(|_| String::new(), |path| path.as_str().to_owned())
}

/// The path `given` names, made absolute against the directory the run was made in.
///
/// It mirrors `rola track`'s reading of a name, since a name is written the same way wherever it is
/// written, and the two commands act on the same paths.
fn resolve(cwd: &Path, given: &str) -> PathBuf {
    if Path::new(given).is_absolute() {
        PathBuf::from(given)
    } else {
        cwd.join(given)
    }
}

/// Whether `path` is `prefix`'s directory or under it, with `""` naming the whole tree.
fn under(prefix: &str, path: &LayoutPath) -> bool {
    if prefix.is_empty() {
        return true;
    }

    path.as_str()
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The move `path` is a side of, when the reading found one.
fn rename_of<'a>(diff: &'a TreeDiff, path: &LayoutPath) -> Option<&'a PathRename> {
    diff.renamed
        .iter()
        .find(|pair| &pair.from == path || &pair.to == path)
}

/// The path of `entry` in the work.
fn entry_disk(root: &Path, entry: &EntryTarget) -> PathBuf {
    root.join(entry.path.to_path_buf())
}

/// The creator and message a version made for a position inside a pinned tree is recorded with.
fn nested_author(carry: &Carry<'_>) -> Result<(String, &'static str), Stop> {
    let Some(account) = carry.account else {
        return Err(WriteError::NoAccount.into());
    };

    Ok((account.name(), "align entry"))
}

/// Whether the work no longer holds the entry where the tree's structure does.
fn entry_lost(entry: &EntryTarget, root: &Path) -> bool {
    let disk = entry_disk(root, entry);

    !disk.exists() && rename_in(&entry.status, &entry.relative).is_none()
}

/// Whether the work at `entry` differs from what the position pins.
fn entry_modified(carry: &Carry<'_>, entry: &EntryTarget, root: &Path) -> Result<bool, Stop> {
    let disk = entry_disk(root, entry);
    if fs::symlink_metadata(&disk).is_err() {
        return Ok(false);
    }

    if entry.direct {
        return Ok(entry.status.unstaged.iter().any(|change| {
            change.path == entry.relative
                && change.change == TreeChangeKind::Modified
                && change.record.is_some()
        }));
    }

    Ok(!work_matches(carry, &entry.record, &disk)?)
}

/// Whether the work at `disk` is what `record` pins.
fn work_matches(carry: &Carry<'_>, record: &EntryRecord, disk: &Path) -> Result<bool, Stop> {
    if !record.is_tree() {
        return Ok(fingerprint::read(disk)
            .is_ok_and(|found| found.digest() == *record.projection().digest()));
    }
    if !disk.is_dir() {
        return Ok(false);
    }

    let read = with_scope(carry, |scope| {
        let inner = scope
            .runtime
            .block_on(TreeReader::new(scope.store, *record.projection()).structure())
            .map_err(internal)?;
        let positions = scope
            .runtime
            .block_on(rorolala_tree::pinned_positions(scope.store, &inner));
        let rules = rorolala_tree::TreeRules::empty(IgnoreRuleSet::empty());
        let scanned =
            rorolala_tree::scan_positions(disk, &rules, &Cache::empty(), &positions, true)
                .map_err(internal)?;
        let structure = scanned
            .structure
            .with_description(record.pinned_description().copied());
        let Ok(nodes) = rorolala_tree::TreeNodes::from_structure(&structure) else {
            return Ok(false);
        };

        Ok(nodes.root() == *record.projection())
    });

    match read {
        Ok(matches) => Ok(matches),
        Err(error) => Err(Stop::Failed(error)),
    }
}

/// Whether the tree's base structure holds a position directly at `path`.
fn staged_holds(carry: &Carry<'_>, entry: &EntryTarget, path: &str) -> Result<bool, Stop> {
    with_scope(carry, |scope| {
        let base = entry::base_structure(scope, &entry.tree)?;

        Ok(base
            .entry(path)
            .is_some_and(|held| held.kind() == TreeEntryKind::Entry))
    })
    .map_err(Stop::Failed)
}

/// Takes the position at `path` out of the tree's staging area, as a version when it is held
/// inside a pinned tree and as the tree's own structure when it is held outright.
fn remove_staged(carry: &Carry<'_>, entry: &EntryTarget, path: &str) -> Result<(), Stop> {
    if staged_holds(carry, entry, path)? {
        return with_scope(carry, |scope| {
            entry::remove(
                scope,
                &entry::Located {
                    id: entry.record.id(),
                    data: entry.record.data(),
                    position: Position::Entry {
                        tree: entry.tree.clone(),
                        path: path.to_owned(),
                    },
                },
            )
        })
        .map_err(Stop::Failed);
    }

    let (creator, message) = nested_author(carry)?;
    with_scope(carry, |scope| {
        entry::remove_position(scope, &entry.tree, path, &creator, message)
    })
    .map_err(Stop::Failed)
}

/// Places `record` at `path` in `tree`'s staging area, refusing a path the tree already holds.
fn place_staged(
    carry: &Carry<'_>,
    tree: &Tree,
    path: &str,
    record: &EntryRecord,
    label: &str,
) -> Result<(), Stop> {
    let place =
        with_scope(carry, |scope| entry::place_free(scope, tree, path)).map_err(Stop::Failed)?;
    let Some(place) = place else {
        return Err(Refusal::Move {
            path: label.to_owned(),
            kind: MoveKind::Tracked,
        }
        .into());
    };

    if place == PlaceKind::Direct {
        return with_scope(carry, |scope| {
            entry::place(scope, tree, path, record.clone())
        })
        .map_err(Stop::Failed);
    }

    let (creator, message) = nested_author(carry)?;
    with_scope(carry, |scope| {
        entry::write_inside(scope, tree, path, record, &creator, message)
    })
    .map_err(Stop::Failed)
}

/// Reads every work file `paths` name, with a directory standing for the files under it.
fn touched_contents(paths: &[&Path]) -> BTreeMap<PathBuf, Option<String>> {
    let mut contents = BTreeMap::new();

    for path in paths {
        for file in files_under(path) {
            let content = content_of(&file);
            contents.insert(file, content);
        }
    }

    contents
}

/// Runs `change`, recording every work file it wrote, removed or renamed under `paths`.
///
/// The reading before and the reading after are the two sides a journal records, and taking both
/// only around the change is what keeps a run from reading the work for paths it never touches. A
/// directory stands for every work file under it, so a directory moved records both ends of every
/// file it held.
fn record_files<T, E>(
    content: &Content<'_, '_>,
    paths: &[&Path],
    change: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let before = touched_contents(paths);
    let result = change();
    let after = touched_contents(paths);
    content.effects.borrow_mut().record_around(&before, &after);

    result
}

/// The files `structure` writes under `root`, including the ones inside the trees it pins.
fn worktree_files(
    root: &Path,
    structure: &TreeStructure,
    store: &StorageSet,
    runtime: &tokio::runtime::Runtime,
) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    collect_worktree_files(root, structure, store, runtime, &mut files)?;

    Ok(files)
}

/// Collects the files `structure` writes under `root` into `files`.
fn collect_worktree_files(
    root: &Path,
    structure: &TreeStructure,
    store: &StorageSet,
    runtime: &tokio::runtime::Runtime,
    files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for entry in structure.entries() {
        let at = root.join(entry.path());

        match entry.kind() {
            TreeEntryKind::Directory => {}
            // A link replacing a regular file (or the other way round) changes what is at the path,
            // and the effect is found by looking at what is there before and after. A link on both
            // sides leaves nothing to record, since a link is not a work file the journal holds.
            TreeEntryKind::Symlink => {
                if entry.target().is_some() {
                    files.push(at);
                }
            }
            TreeEntryKind::Entry if entry.record().is_some_and(EntryRecord::is_tree) => {
                let Some(record) = entry.record() else {
                    continue;
                };
                let inside = runtime
                    .block_on(TreeReader::new(store, *record.projection()).structure())
                    .map_err(|error| error.to_string())?;
                collect_worktree_files(&at, &inside, store, runtime, files)?;
            }
            TreeEntryKind::Entry | TreeEntryKind::File => {
                if entry.content().is_some() {
                    files.push(at);
                }
            }
        }
    }

    Ok(())
}

/// Writes the work `structure` names under `root`, recording each file it put there.
fn write_worktree_effects(
    content: &Content<'_, '_>,
    root: &Path,
    structure: &TreeStructure,
    store: &StorageSet,
) -> Result<(), Stop> {
    let files = worktree_files(root, structure, store, content.runtime)
        .map_err(|reason| WriteError::Tree { reason })?;
    let paths: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();

    record_files(content, &paths, || {
        write_worktree(root, structure, store, content.runtime)
            .map_err(|reason| WriteError::Tree { reason })
    })?;

    Ok(())
}

/// Writes the content `record` pins at `disk`, bringing it from the Vaults when the store lacks it.
fn write_entry_work(
    carry: &Carry<'_>,
    content: &Content<'_, '_>,
    record: &EntryRecord,
    disk: &Path,
) -> Result<(), Stop> {
    let Some(store) = content.storage else {
        return Err(WriteError::NoStore.into());
    };

    if record.is_tree() {
        if disk.is_file() {
            return Err(Refusal::Failed {
                cause: carry.messages.unsupported.clone(),
            }
            .into());
        }

        let projection = *record.projection();
        let structure = if let Some(sources) = content.sources {
            match sources.bring_tree(store, projection) {
                Ok(Some(structure)) => structure,
                Ok(None) => {
                    return Err(Refusal::Failed {
                        cause: carry.messages.unsupported.clone(),
                    }
                    .into());
                }
                Err(_) => {
                    return Err(WriteError::Tree {
                        reason: "the tree a position pins could not be brought".to_owned(),
                    }
                    .into());
                }
            }
        } else {
            content
                .runtime
                .block_on(TreeReader::new(store, projection).structure())
                .map_err(|error| WriteError::Tree {
                    reason: error.to_string(),
                })?
        };
        if let Some(sources) = content.sources {
            sources.bring_structure(store, &structure);
        }

        return write_worktree_effects(content, disk, &structure, store);
    }

    if disk.is_dir() {
        return Err(Refusal::Failed {
            cause: carry.messages.unsupported.clone(),
        }
        .into());
    }

    let key = *record.projection().digest();
    write_stored(content, key, disk)
}

/// Writes the tree `record` pins over `disk`.
fn write_pinned_tree(
    content: &Content<'_, '_>,
    disk: &Path,
    record: &EntryRecord,
    store: &StorageSet,
) -> Result<(), Stop> {
    let structure = content
        .runtime
        .block_on(TreeReader::new(store, *record.projection()).structure())
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

    write_worktree_effects(content, disk, &structure, store)
}

/// Confirms a loss the tree's reading found for an entry.
fn entry_delete(carry: &Carry<'_>, root: &Path, entry: &EntryTarget) -> Result<Item, Stop> {
    if !entry_lost(entry, root) {
        return Err(Refusal::NotLost {
            path: entry.path.as_str().to_owned(),
        }
        .into());
    }

    remove_staged(carry, entry, &entry.held)?;

    Ok(Item {
        did: Did::Deleted,
        what: entry.path.as_str().to_owned(),
    })
}

/// Confirms the move the tree's reading found for an entry.
fn entry_rename_confirm(carry: &Carry<'_>, entry: &EntryTarget) -> Result<Item, Stop> {
    let no_rename = || Refusal::NoRename {
        path: entry.path.as_str().to_owned(),
    };
    let Some(pair) = rename_in(&entry.status, &entry.relative) else {
        return Err(no_rename().into());
    };
    let Some(old) = pair.old_path.clone() else {
        return Err(no_rename().into());
    };
    let new = pair.path.clone();
    let Some(old_layout) = layout_in(&entry.tree_path, &old) else {
        return Err(WriteError::Internal {
            reason: "the move names no path the Layout reads".to_owned(),
        }
        .into());
    };
    let Some(new_layout) = layout_in(&entry.tree_path, &new) else {
        return Err(WriteError::Internal {
            reason: "the move names no path the Layout reads".to_owned(),
        }
        .into());
    };

    if !staged_holds(carry, entry, &old)? && !staged_holds(carry, entry, &new)? {
        return Err(no_rename().into());
    }

    if !staged_holds(carry, entry, &new)? {
        remove_staged(carry, entry, &old)?;
        place_staged(carry, &entry.tree, &new, &entry.record, new_layout.as_str())?;
    }

    Ok(Item {
        did: Did::Moved,
        what: format!("{old_layout} -> {new_layout}"),
    })
}

/// Takes back a move the tree's reading paired, leaving the entry out of staging and its work
/// untracked where it was moved to.
fn entry_break(carry: &Carry<'_>, entry: &EntryTarget) -> Result<Item, Stop> {
    let no_rename = || Refusal::NoRename {
        path: entry.path.as_str().to_owned(),
    };
    let Some(pair) = rename_in(&entry.status, &entry.relative) else {
        return Err(no_rename().into());
    };
    let Some(old) = pair.old_path.clone() else {
        return Err(no_rename().into());
    };
    let new = pair.path.clone();
    let Some(old_layout) = layout_in(&entry.tree_path, &old) else {
        return Err(no_rename().into());
    };
    let Some(new_layout) = layout_in(&entry.tree_path, &new) else {
        return Err(no_rename().into());
    };

    let held = if staged_holds(carry, entry, &new)? {
        new
    } else if staged_holds(carry, entry, &old)? {
        old
    } else {
        return Err(no_rename().into());
    };
    remove_staged(carry, entry, &held)?;

    Ok(Item {
        did: Did::Broke,
        what: format!("{old_layout} / {new_layout}"),
    })
}

/// Puts a deleted entry's content back in the work, without touching the tree's staging area.
fn entry_restore_delete(
    carry: &Carry<'_>,
    root: &Path,
    entry: &EntryTarget,
    content: &Content<'_, '_>,
) -> Result<Item, Stop> {
    if !entry_lost(entry, root) {
        return Err(Refusal::NotLost {
            path: entry.path.as_str().to_owned(),
        }
        .into());
    }

    write_entry_work(carry, content, &entry.record, &entry_disk(root, entry))?;
    if entry.staged_deleted {
        place_staged(
            carry,
            &entry.tree,
            &entry.held,
            &entry.record,
            entry.path.as_str(),
        )?;
    }

    Ok(Item {
        did: Did::RestoredDelete,
        what: entry.path.as_str().to_owned(),
    })
}

/// Puts a moved entry back where the tree's structure holds it, in the work and in staging.
fn entry_restore_move(
    carry: &Carry<'_>,
    root: &Path,
    entry: &EntryTarget,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Item, Stop> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled.into());
    }

    let no_rename = || Refusal::NoRename {
        path: entry.path.as_str().to_owned(),
    };
    let Some(pair) = rename_in(&entry.status, &entry.relative) else {
        return Err(no_rename().into());
    };
    let Some(old) = pair.old_path.clone() else {
        return Err(no_rename().into());
    };
    let new = pair.path.clone();
    let Some(old_layout) = layout_in(&entry.tree_path, &old) else {
        return Err(no_rename().into());
    };
    let Some(new_layout) = layout_in(&entry.tree_path, &new) else {
        return Err(no_rename().into());
    };
    let old_disk = root.join(old_layout.to_path_buf());
    let new_disk = root.join(new_layout.to_path_buf());

    // The work is checked before anything is staged, so a refusal leaves the staging area as the
    // run found it and the journal has nothing to undo.
    if old_disk.exists() {
        return Err(Refusal::RestoreExists {
            path: old_layout.to_string(),
        }
        .into());
    }
    if !new_disk.exists() {
        return Err(Refusal::Move {
            path: new_layout.to_string(),
            kind: MoveKind::Missing,
        }
        .into());
    }
    if staged_holds(carry, entry, &new)? && !staged_holds(carry, entry, &old)? {
        remove_staged(carry, entry, &new)?;
        place_staged(carry, &entry.tree, &old, &entry.record, old_layout.as_str())?;
    }

    if let Some(parent) = old_disk.parent() {
        fs::create_dir_all(parent).map_err(internal)?;
    }
    record_files(content, &[old_disk.as_path(), new_disk.as_path()], || {
        fs::rename(&new_disk, &old_disk).map_err(internal)
    })?;

    let what = format!("{old_layout} <- {new_layout}");
    if completely {
        if entry.record.is_tree() && old_disk.is_dir() {
            record_files(content, &[old_disk.as_path()], || {
                fs::remove_dir_all(&old_disk).map_err(internal)
            })?;
        }
        write_entry_work(carry, content, &entry.record, &old_disk)?;

        return Ok(Item {
            did: Did::RestoredCompletely,
            what,
        });
    }

    Ok(Item {
        did: Did::RestoredMove,
        what,
    })
}

/// Puts one entry back to what the tree records or what it has staged, as `--restore-modify` and
/// `--restore-staged` ask.
fn entry_restore_file(
    carry: &Carry<'_>,
    root: &Path,
    entry: &EntryTarget,
    content: &Content<'_, '_>,
    staged: bool,
    cancellation: &Cancellation,
) -> Result<Outcome, WriteError> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    let found: Result<EntryRecord, Refusal> = with_scope(carry, |scope| {
        let structure = if staged {
            match entry.tree.staging().structure().map_err(internal)? {
                Some(structure) => structure,
                None => {
                    return Ok(Err(Refusal::NotStaged {
                        path: entry.path.as_str().to_owned(),
                    }));
                }
            }
        } else {
            let recorded = scope
                .runtime
                .block_on(entry.tree.recorded(carry.layout, scope.index, scope.store))
                .map_err(internal)?;
            let Some(recorded) = recorded else {
                return Ok(Err(Refusal::Failed {
                    cause: carry.messages.not_recorded.clone(),
                }));
            };
            recorded.structure
        };

        match entry::record_at(scope, &structure, &entry.relative)? {
            Some(record) => Ok(Ok(record)),
            None if staged => Ok(Err(Refusal::NotStaged {
                path: entry.path.as_str().to_owned(),
            })),
            None => Ok(Err(Refusal::NotModified {
                path: entry.path.as_str().to_owned(),
            })),
        }
    })?;
    let record = match found {
        Ok(record) => record,
        Err(refusal) => return Ok(Outcome::Refused(refusal)),
    };

    let disk = entry_disk(root, entry);
    if entry.direct {
        let mode = if staged {
            Mode::RestoreStaged
        } else {
            Mode::RestoreModify
        };

        return match restore_tracked_file(
            carry,
            content,
            root,
            &entry.tree_path,
            &disk,
            &mode,
            cancellation,
        ) {
            Ok(Outcome::TreeFile { staged, .. }) => Ok(Outcome::TreeFile {
                path: entry.path.as_str().to_owned(),
                staged,
            }),
            Ok(other) => Ok(other),
            Err(error) => Err(error),
        };
    }

    match write_entry_work(carry, content, &record, &disk) {
        Ok(()) => Ok(Outcome::TreeFile {
            path: entry.path.as_str().to_owned(),
            staged,
        }),
        Err(Stop::Refused(refusal)) => Ok(Outcome::Refused(refusal)),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Puts one entry back to what it should be, choosing the operation the tree's reading found.
fn entry_restore_auto(
    carry: &Carry<'_>,
    root: &Path,
    entry: &EntryTarget,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Item, Stop> {
    if rename_in(&entry.status, &entry.relative).is_some() {
        return entry_restore_move(carry, root, entry, content, completely, cancellation);
    }
    if entry_lost(entry, root) {
        return entry_restore_delete(carry, root, entry, content);
    }
    if entry_modified(carry, entry, root)? {
        write_entry_work(carry, content, &entry.record, &entry_disk(root, entry))?;

        return Ok(Item {
            did: Did::RestoredModify,
            what: entry.path.as_str().to_owned(),
        });
    }

    Err(Refusal::NotRestorable {
        path: entry.path.as_str().to_owned(),
    }
    .into())
}

/// Moves a position a tree holds to a place inside a tree.
fn move_entry_into_tree(
    carry: &Carry<'_>,
    entry: &EntryTarget,
    inside: &entry::InsideTree,
    target: &LayoutPath,
) -> Result<(), Stop> {
    let same_tree = inside.tree.root() == entry.tree.root();
    let target_path = inside.path.as_str();
    if same_tree
        && (target_path == entry.held || target_path.starts_with(&format!("{}/", entry.held)))
    {
        return Err(Refusal::Move {
            path: target.to_string(),
            kind: MoveKind::Tracked,
        }
        .into());
    }

    let place = with_scope(carry, |scope| {
        entry::place_free(scope, &inside.tree, target_path)
    })
    .map_err(Stop::Failed)?;
    if place.is_none() {
        return Err(Refusal::Move {
            path: target.to_string(),
            kind: MoveKind::Tracked,
        }
        .into());
    }

    remove_staged(carry, entry, &entry.held)?;
    place_staged(
        carry,
        &inside.tree,
        target_path,
        &entry.record,
        target.as_str(),
    )
}

/// Moves the position a tree holds to the Layout path `to` names, as a staging change, as a Layout
/// entry, or as both.
fn entry_move(carry: &Carry<'_>, root: &Path, entry: &EntryTarget, to: &str) -> Result<Item, Stop> {
    // Work still at the position the run named was not moved; a move asserted for it would leave
    // the source untracked beside the destination, which the reading has not found to be one move.
    if entry_disk(root, entry).exists() {
        return Err(Refusal::NotLost {
            path: entry.path.as_str().to_owned(),
        }
        .into());
    }
    let Ok(target) = LayoutPath::new(to) else {
        return Err(Refusal::Move {
            path: to.to_owned(),
            kind: MoveKind::Missing,
        }
        .into());
    };
    let disk = root.join(target.to_path_buf());
    let missing = if entry.record.is_tree() {
        !disk.is_dir()
    } else {
        !disk.is_file()
    };
    if missing {
        return Err(Refusal::Move {
            path: target.to_string(),
            kind: MoveKind::Missing,
        }
        .into());
    }

    let what = format!("{} -> {}", entry.path, target);
    if let Some(inside) = target_tree(root, &target) {
        move_entry_into_tree(carry, entry, &inside, &target)?;

        return Ok(Item {
            did: Did::Asserted,
            what,
        });
    }

    if carry.layout.id_of(&target).is_some() {
        return Err(Refusal::Move {
            path: target.as_str().to_owned(),
            kind: MoveKind::Tracked,
        }
        .into());
    }
    if carry.layout.entry(entry.record.id()).is_some() {
        let existing = carry
            .layout
            .path_of(entry.record.id())
            .unwrap_or_else(|| target.clone());
        return Err(Refusal::Move {
            path: existing.to_string(),
            kind: MoveKind::Tracked,
        }
        .into());
    }

    remove_staged(carry, entry, &entry.held)?;

    let data = entry.record.data();
    let mut batch = carry.layout.batch();
    batch
        .create_file(entry.record.id(), data.clone(), &target)
        .map_err(|error| layout_refusal(&error))?;
    batch.commit().map_err(|error| layout_refusal(&error))?;

    if entry.record.is_tree() {
        with_scope(carry, |scope| {
            entry::mark_tree(scope, &disk, entry.record.id(), &data)
        })
        .map_err(Stop::Failed)?;
    }

    Ok(Item {
        did: Did::Asserted,
        what,
    })
}

/// Moves a Layout entry into a tree, taking the Layout entry out and writing the tree's position.
fn layout_into_tree(
    carry: &Carry<'_>,
    root: &Path,
    path: &LayoutPath,
    id: Uuid,
    data: &MutableData,
    inside: &entry::InsideTree,
    target: &LayoutPath,
) -> Result<Item, Stop> {
    let disk = root.join(target.to_path_buf());
    let missing = if data.kind() == EntryKind::Tree {
        !disk.is_dir()
    } else {
        !disk.is_file()
    };
    if missing {
        return Err(Refusal::Move {
            path: target.to_string(),
            kind: MoveKind::Missing,
        }
        .into());
    }

    let place = with_scope(carry, |scope| {
        entry::place_free(scope, &inside.tree, &inside.path)
    })
    .map_err(Stop::Failed)?;
    let Some(place) = place else {
        return Err(Refusal::Move {
            path: target.to_string(),
            kind: MoveKind::Tracked,
        }
        .into());
    };

    if data.kind() == EntryKind::Tree && disk.join(".rola-tree").is_dir() {
        let tree = Tree::open(root, &disk).map_err(internal)?;
        if tree.pending().map_err(internal)? {
            return Err(Refusal::Failed {
                cause: carry.messages.unsupported.clone(),
            }
            .into());
        }
    }

    if place == PlaceKind::Direct {
        let positioned = entry::Located {
            id,
            data: data.clone(),
            position: Position::Entry {
                tree: inside.tree.clone(),
                path: inside.path.clone(),
            },
        };
        with_scope(carry, |scope| entry::write_back(scope, &positioned, data))
            .map_err(Stop::Failed)?;
    } else {
        let (creator, message) = nested_author(carry)?;
        with_scope(carry, |scope| {
            let projection = entry::projection_of(scope, data.version())?;
            let record = entry::record_for(scope, id, data, projection)?;
            entry::write_inside(
                scope,
                &inside.tree,
                &inside.path,
                &record,
                &creator,
                message,
            )
        })
        .map_err(Stop::Failed)?;
    }

    carry
        .layout
        .remove_entry(id)
        .map_err(|error| layout_refusal(&error))?;
    if data.kind() == EntryKind::Tree {
        entry::unmark_tree(&disk).map_err(Stop::Failed)?;
    }

    Ok(Item {
        did: Did::Asserted,
        what: format!("{path} -> {target}"),
    })
}

/// Settles one path a tree holds as the entry it is.
fn settle_entry(
    carry: &Carry<'_>,
    root: &Path,
    entry: &EntryTarget,
    mode: &Mode,
    options: Options,
    content: &Content<'_, '_>,
    cancellation: &Cancellation,
) -> Result<Outcome, WriteError> {
    match mode {
        Mode::Delete => single(entry_delete(carry, root, entry)),
        Mode::Rename => single(entry_rename_confirm(carry, entry)),
        Mode::Break => single(entry_break(carry, entry)),
        Mode::Move(target) => single(entry_move(carry, root, entry, target)),
        Mode::RestoreMove => single(entry_restore_move(
            carry,
            root,
            entry,
            content,
            options.completely,
            cancellation,
        )),
        Mode::RestoreDelete => single(entry_restore_delete(carry, root, entry, content)),
        Mode::RestoreModify => {
            match entry_modified(carry, entry, root) {
                Ok(false) => {
                    return Ok(Outcome::Refused(Refusal::NotModified {
                        path: entry.path.as_str().to_owned(),
                    }));
                }
                Ok(true) => {}
                Err(Stop::Refused(refusal)) => return Ok(Outcome::Refused(refusal)),
                Err(Stop::Failed(error)) => return Err(error),
            }
            entry_restore_file(carry, root, entry, content, false, cancellation)
        }
        Mode::RestoreStaged => entry_restore_file(carry, root, entry, content, true, cancellation),
        Mode::Restore => single(entry_restore_auto(
            carry,
            root,
            entry,
            content,
            options.completely,
            cancellation,
        )),
    }
}
/// Puts the tree a run named back to what the Layout records, making it where nothing is.
///
/// # Errors
///
/// Returns [`WriteError::NoStore`] when there is no store to read the structure from,
/// [`WriteError::NoIndex`] when there is no index to resolve it through, and the failures
/// [`restore_tree`] names.
fn restore_tracked_tree(
    carry: &Carry<'_>,
    root: &Path,
    tree_path: &LayoutPath,
    completely: bool,
    cancellation: &Cancellation,
    content: &Content<'_, '_>,
) -> Result<Outcome, WriteError> {
    let at = root.join(tree_path.to_path_buf());
    let tree = match Tree::locate(root, &at) {
        Ok(tree) if at.is_dir() => tree,
        _ => prepare_tree(content, root, tree_path)?,
    };

    step(
        restore_tree(carry, &tree, content, completely, cancellation),
        Outcome::Tree {
            path: tree_path.to_string(),
        },
    )
}

/// Puts one file inside the tree a run named back to what the tree records or what it has staged.
///
/// # Errors
///
/// Returns [`Refusal::TreeUnsupported`] when the path is the tree itself, the mark is not there, or
/// a per-file mode was asked of one, and the failures [`restore_tree_file`] names.
fn restore_tracked_file(
    carry: &Carry<'_>,
    content: &Content<'_, '_>,
    root: &Path,
    tree_path: &LayoutPath,
    target: &Path,
    mode: &Mode,
    cancellation: &Cancellation,
) -> Result<Outcome, WriteError> {
    let tree_root = root.join(tree_path.to_path_buf());

    if target == tree_root.as_path() {
        return Ok(Outcome::Refused(Refusal::TreeUnsupported));
    }

    let tree = match Tree::locate(root, &tree_root) {
        Ok(tree) if tree_root.is_dir() => tree,
        _ => return Ok(Outcome::Refused(Refusal::TreeUnsupported)),
    };

    match restore_tree_file(
        carry,
        &tree,
        &tree_root,
        target,
        mode,
        content,
        cancellation,
    ) {
        Ok(()) => Ok(Outcome::TreeFile {
            path: target.display().to_string(),
            staged: matches!(mode, Mode::RestoreStaged),
        }),
        Err(Stop::Refused(refusal)) => Ok(Outcome::Refused(refusal)),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Makes a tree's directory and its skeleton where nothing is, so a deleted tree can be put back.
///
/// A path where a file sits and a tree now belongs is taken out of the way: the restore is written
/// over the work, and what the Layout records is a directory there.
fn prepare_tree(
    content: &Content<'_, '_>,
    root: &Path,
    path: &LayoutPath,
) -> Result<Tree, WriteError> {
    let tree_root = root.join(path.to_path_buf());

    if tree_root.exists() && !tree_root.is_dir() {
        record_files(content, &[tree_root.as_path()], || {
            fs::remove_file(&tree_root).map_err(internal)
        })?;
    }
    fs::create_dir_all(&tree_root).map_err(internal)?;

    Staging::new(&tree_root).ensure_store().map_err(internal)?;

    Tree::open(root, &tree_root).map_err(internal)
}

/// Puts one file inside a tree back to what the tree records or what it has staged.
///
/// A tree is one Layout entry, but a file inside it has two structures of its own to come from: the
/// version the Layout names, and the staging area that version is being changed into. `--restore`
/// names the whole tree, so this is the per-file answer, and a path the chosen structure does not
/// name is taken out of the work rather than left as a change against it.
fn restore_tree_file(
    carry: &Carry<'_>,
    tree: &Tree,
    tree_root: &Path,
    target: &Path,
    mode: &Mode,
    content: &Content<'_, '_>,
    cancellation: &Cancellation,
) -> Result<(), Stop> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled.into());
    }

    let Some(store) = content.storage else {
        return Err(WriteError::NoStore.into());
    };
    let Some(index) = content.index else {
        return Err(WriteError::NoIndex.into());
    };

    match mode {
        Mode::RestoreModify => {
            let Some(recorded) = content
                .runtime
                .block_on(tree.recorded(carry.layout, index, store))
                .map_err(internal)?
            else {
                return Err(Refusal::Failed {
                    cause: carry.messages.not_recorded.clone(),
                }
                .into());
            };

            write_tree_entry(
                content,
                tree_root,
                target,
                &recorded.structure,
                store,
                carry.messages,
            )?;
        }
        Mode::RestoreStaged => {
            let staging = tree.staging();
            let Some(structure) = staging.structure().map_err(internal)? else {
                return Err(Refusal::NotStaged {
                    path: target.display().to_string(),
                }
                .into());
            };
            let Some(staged) = staging.store() else {
                return Err(Refusal::NotStaged {
                    path: target.display().to_string(),
                }
                .into());
            };

            // What a run staged as a position lives in the Workspace's store, while plain files
            // staged through `tree add` live in the staging area's own; read the area first and
            // fall back to the Workspace for what it does not hold.
            let mut read = StorageSet::sole(staged);
            for extra in store.stores() {
                read = read.with_read_fallback(extra.clone());
            }

            write_tree_entry(
                content,
                tree_root,
                target,
                &structure,
                &read,
                carry.messages,
            )?;
        }
        _ => return Err(Refusal::TreeUnsupported.into()),
    }

    Ok(())
}

/// Writes the entry `structure` holds for `target`, or takes `target` away when it holds none.
fn write_tree_entry(
    content: &Content<'_, '_>,
    tree_root: &Path,
    target: &Path,
    structure: &TreeStructure,
    store: &StorageSet,
    messages: &Messages,
) -> Result<(), Stop> {
    let unsupported = || Refusal::Failed {
        cause: messages.unsupported.clone(),
    };
    let relative = target
        .strip_prefix(tree_root)
        .ok()
        .and_then(Path::to_str)
        .map(|path| path.replace('\\', "/"))
        .ok_or_else(unsupported)?;

    let Some(entry) = structure.entry(&relative) else {
        if target.is_file() || target.is_symlink() {
            record_files(content, &[target], || {
                fs::remove_file(target).map_err(internal)
            })?;
        }

        return Ok(());
    };

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(internal)?;
    }

    match entry.kind() {
        TreeEntryKind::Entry => {
            let Some(record) = entry.record() else {
                return Err(unsupported().into());
            };
            if record.is_tree() {
                if target.is_file() {
                    return Err(unsupported().into());
                }
                let inside = content
                    .runtime
                    .block_on(TreeReader::new(store, *record.projection()).structure())
                    .map_err(internal)?;
                write_worktree_effects(content, target, &inside, store)?;
            } else {
                let Some(key) = entry.content() else {
                    return Err(Refusal::TreeUnsupported.into());
                };
                if target.is_dir() {
                    return Err(unsupported().into());
                }
                record_files(content, &[target], || -> Result<(), Stop> {
                    content.runtime.block_on(extract_file(store, key, target))?;
                    Ok(())
                })?;
            }
        }
        TreeEntryKind::File => {
            let Some(key) = entry.content() else {
                return Err(Refusal::TreeUnsupported.into());
            };
            if target.is_dir() {
                return Err(unsupported().into());
            }
            record_files(content, &[target], || -> Result<(), Stop> {
                content.runtime.block_on(extract_file(store, key, target))?;
                Ok(())
            })?;
        }
        TreeEntryKind::Symlink => {
            let Some(link) = entry.target() else {
                return Err(unsupported().into());
            };
            record_files(content, &[target], || {
                if target.exists() {
                    let _ = fs::remove_file(target);
                }

                symlink(link, target).map_err(internal)
            })?;
        }
        TreeEntryKind::Directory => {
            return Err(Refusal::TreeUnsupported.into());
        }
    }

    Ok(())
}

/// Puts the work of a tree back to the structure the Layout records.
///
/// What the version holds is written over the paths it names; `--completely` also takes out what the
/// tree never recorded.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the recorded structure, writing each path and then taking out what is stale"
)]
fn restore_tree(
    carry: &Carry<'_>,
    tree: &Tree,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<(), Stop> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled.into());
    }

    let Some(store) = content.storage else {
        return Err(WriteError::NoStore.into());
    };
    let Some(index) = content.index else {
        return Err(WriteError::NoIndex.into());
    };
    let layout = carry.layout;
    let not_recorded = || Refusal::Failed {
        cause: carry.messages.not_recorded.clone(),
    };

    let Ok(path) = tree.layout_path() else {
        return Err(not_recorded().into());
    };
    let Some(id) = layout.id_of(&path) else {
        return Err(not_recorded().into());
    };

    // The baseline record answers when it holds the version the Layout names, so a restore after a
    // restore does not read the structure out of the store again.
    let recorded = content
        .runtime
        .block_on(tree.recorded_of(layout, id, index, store))
        .map_err(internal)?
        .ok_or_else(not_recorded)?;
    let version = recorded.version;
    let target = recorded.structure;

    let root = tree.root();
    fs::create_dir_all(root).map_err(internal)?;

    // What the last reading saw, so a file that already holds the version is not written again:
    // rewriting it would change its stamp and make the reading below hash it a second time.
    let previous = tree.baseline().entries();

    for entry in target.entries() {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }

        let disk = root.join(entry.path());

        match entry.kind() {
            TreeEntryKind::Directory => {
                fs::create_dir_all(&disk).map_err(internal)?;
            }
            TreeEntryKind::Entry => {
                let Some(record) = entry.record() else {
                    continue;
                };
                if record.is_tree() {
                    write_pinned_tree(content, &disk, record, store)?;
                    continue;
                }
                let Some(storage_key) = entry.content() else {
                    continue;
                };
                if let Some(parent) = disk.parent() {
                    fs::create_dir_all(parent).map_err(internal)?;
                }
                if holds(&disk, storage_key, &previous, entry.path()) {
                    continue;
                }
                record_files(content, &[disk.as_path()], || -> Result<(), Stop> {
                    content
                        .runtime
                        .block_on(extract_file(store, storage_key, &disk))?;
                    Ok(())
                })?;
            }
            TreeEntryKind::File => {
                let Some(storage_key) = entry.content() else {
                    continue;
                };
                if let Some(parent) = disk.parent() {
                    fs::create_dir_all(parent).map_err(internal)?;
                }
                if holds(&disk, storage_key, &previous, entry.path()) {
                    continue;
                }
                record_files(content, &[disk.as_path()], || -> Result<(), Stop> {
                    content
                        .runtime
                        .block_on(extract_file(store, storage_key, &disk))?;
                    Ok(())
                })?;
            }
            TreeEntryKind::Symlink => {
                let Some(link) = entry.target() else {
                    continue;
                };
                record_files(content, &[disk.as_path()], || -> Result<(), Stop> {
                    if disk.exists() {
                        let _ = fs::remove_file(&disk);
                    }
                    if let Some(parent) = disk.parent() {
                        fs::create_dir_all(parent).map_err(internal)?;
                    }

                    symlink(link, &disk).map_err(internal)?;
                    Ok(())
                })?;
            }
        }
    }

    let rules = tree.rules(tree_rules(carry.workspace)).map_err(internal)?;
    let positions = content
        .runtime
        .block_on(rorolala_tree::pinned_positions(store, &target));
    let scanned = tree
        .scan_positions(&positions, &rules, false)
        .map_err(internal)?;

    if completely {
        for entry in scanned.structure.entries() {
            if target.entry(entry.path()).is_some() {
                continue;
            }

            let disk = root.join(entry.path());
            match entry.kind() {
                TreeEntryKind::Directory => {
                    let _ = fs::remove_dir(&disk);
                }
                // A position pinning a file stands where a file stood; one pinning a tree stands
                // where a directory stood, and only an empty one goes, as a directory does here.
                TreeEntryKind::Entry
                    if entry
                        .record()
                        .is_some_and(rorolala_tree::EntryRecord::is_tree) =>
                {
                    let _ = fs::remove_dir(&disk);
                }
                TreeEntryKind::File | TreeEntryKind::Symlink | TreeEntryKind::Entry => {
                    record_files(content, &[disk.as_path()], || -> Result<(), Stop> {
                        let _ = fs::remove_file(&disk);
                        Ok(())
                    })?;
                }
            }
        }
    }

    // The work is the version again, so the baseline says the version is what the tree records. A
    // tree put back from a deleted directory has no baseline left otherwise, and the next reading
    // would have to rebuild one before it could tell that the work agrees.
    let baseline = tree.baseline();
    baseline
        .write_structure(&target, &version)
        .map_err(internal)?;
    baseline.write_entries(&scanned.cache).map_err(internal)?;
    // A tree put back is one the Layout still names, so the id it keeps locally is the entry's.
    tree.write_local_id(id).map_err(internal)?;

    Ok(())
}

/// Whether the file at `disk` already holds the content stored under `key`.
///
/// The last reading's digest answers when its stamp still describes the file, so a restore of one
/// changed file does not read the rest, and the reading that follows can use the same stamps. A
/// file the cache cannot answer for is read once and compared, so a stamp the filesystem cannot
/// be trusted with still costs a read rather than the wrong content.
fn holds(disk: &Path, key: &Key, previous: &Cache, path: &str) -> bool {
    let Ok(meta) = fs::symlink_metadata(disk) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }

    let stamp = Stamp::of(disk, &meta);
    if let Ok(layout_path) = LayoutPath::new(path)
        && previous.reusable(&layout_path, &stamp)
        && previous
            .get(&layout_path)
            .is_some_and(|entry| entry.digest() == *key.digest())
    {
        return true;
    }

    fingerprint::read(disk).is_ok_and(|found| found.digest() == *key.digest())
}

/// Confirms that a path the Layout names and the tree does not hold is gone.
fn delete(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    merging: &mut Merging,
    root: &Path,
    path: &LayoutPath,
) -> Result<Item, Stop> {
    let named = || Refusal::NotLost {
        path: path.as_str().to_owned(),
    };

    if !diff.lost.contains(path) {
        return Err(named().into());
    }

    let Some(id) = carry.layout.id_of(path) else {
        return Err(named().into());
    };

    carry
        .layout
        .remove_entry(id)
        .map_err(|error| layout_refusal(&error))?;

    // A file the Layout no longer names has no merge waiting for it: its variant file, if there is
    // one, is left where it lies as a file of its own.
    if merging.remove(id)
        && let Err(error) = merging.write(root)
    {
        return Err(internal(error).into());
    }

    Ok(Item {
        did: Did::Deleted,
        what: path.as_str().to_owned(),
    })
}

/// Ends the merge a variant file was brought in for, taking its record away.
///
/// The variant file itself is not touched: the run that ends a merge has already taken it away, and
/// one that is still there is a file the reading will report in its own words.
fn unmerge(
    merging: &mut Merging,
    root: &Path,
    target: Uuid,
    path: &LayoutPath,
) -> Result<Item, Stop> {
    // The file being gone is what ends the merge, as a path being gone is what confirms a loss: one
    // still there is a merge still waiting, and a run that wants it gone takes it away first.
    if root.join(path.to_path_buf()).is_file() {
        return Err(Refusal::NotLost {
            path: path.as_str().to_owned(),
        }
        .into());
    }

    merging.remove(target);

    if let Err(error) = merging.write(root) {
        return Err(internal(error).into());
    }

    Ok(Item {
        did: Did::Unmerged,
        what: path.as_str().to_owned(),
    })
}

/// The variant files the tree holds somewhere other than where the merge records put them.
///
/// It is the finding `rola status` makes, so what a reading reports and what an alignment settles
/// are one move seen twice: an untagged file whose content is the variant's own is the file that
/// moved, and nothing else can be.
fn moved_variants(
    carry: &Carry<'_>,
    merging: &Merging,
    root: &Path,
    content: &Content<'_, '_>,
    diff: &TreeDiff,
) -> Vec<VariantMove> {
    variant_moves(
        merging,
        carry.layout,
        root,
        content.index,
        carry.runtime,
        &diff.untagged,
    )
}

/// Writes down that the variant file waiting for `target` now lies at `to`.
fn relocate_variant(
    carry: &Carry<'_>,
    merging: &mut Merging,
    root: &Path,
    target: Uuid,
    from: &LayoutPath,
    to: &LayoutPath,
) -> Result<Item, Stop> {
    let not_lost = || Refusal::NotLost {
        path: from.as_str().to_owned(),
    };

    let Some(target_path) = carry.layout.path_of(target) else {
        return Err(not_lost().into());
    };

    let place = Merging::place_of(&target_path, to);

    if !merging.relocate(target, Some(place)) {
        return Err(not_lost().into());
    }

    if let Err(error) = merging.write(root) {
        return Err(internal(error).into());
    }

    Ok(Item {
        did: Did::Moved,
        what: format!("{} -> {}", from.as_str(), to.as_str()),
    })
}

/// Asserts that the variant file waiting for `target` moved to `to`, for a reading that found no
/// move of its own.
fn assert_variant_move(
    carry: &Carry<'_>,
    merging: &mut Merging,
    root: &Path,
    target: Uuid,
    from: &LayoutPath,
    to: &str,
) -> Result<Item, Stop> {
    let Ok(to) = LayoutPath::new(to) else {
        return Err(Refusal::Move {
            path: to.to_owned(),
            kind: MoveKind::Missing,
        }
        .into());
    };

    // A move asserted to somewhere nothing is, is a move to nowhere: the file has to be where the
    // run says, as a path asserted for a Layout entry does.
    if !root.join(to.to_path_buf()).is_file() {
        return Err(Refusal::Move {
            path: to.as_str().to_owned(),
            kind: MoveKind::Missing,
        }
        .into());
    }

    relocate_variant(carry, merging, root, target, from, &to)
}

/// Puts a variant file back, taking the content the variant was brought in with out of the store.
///
/// It is the other half of ending a merge: a variant file taken away can be brought back as long as
/// the record waits, and the content it is written from is the variant's own rather than a version's.
fn restore_variant(
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
    variant: Blake3Hash,
) -> Result<Item, Stop> {
    let disk = root.join(path.to_path_buf());

    if disk.exists() {
        return Err(Refusal::RestoreExists {
            path: path.as_str().to_owned(),
        }
        .into());
    }

    let Some(vcs) = content.index else {
        return Err(WriteError::NoIndex.into());
    };
    let stored = variant_storage(vcs, content.runtime, variant).map_err(internal)?;

    write_stored(content, stored, &disk)?;

    Ok(Item {
        did: Did::RestoredMerge,
        what: path.as_str().to_owned(),
    })
}

/// Confirms a move the reading found.
///
/// The path the file is now at is one the Layout names, and what the Layout names there is the
/// version the file held before it moved. A move that was edited is therefore left changed, and
/// what the reading wrote down says the two agree, so the disagreement is written down here rather
/// than left for a reading that would never find it.
fn rename(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    merging: &Merging,
    path: &LayoutPath,
    root: &Path,
) -> Result<Item, Stop> {
    let layout = carry.layout;
    let Some(pair) = rename_of(diff, path) else {
        return Err(Refusal::NoRename {
            path: path.as_str().to_owned(),
        }
        .into());
    };

    layout
        .move_path(&pair.from, &pair.to)
        .map_err(|error| layout_refusal(&error))?;

    // A file a variant is waiting for takes that variant file with it.
    if let Some(target) = layout.id_of(&pair.to)
        && let Err(error) = merging.follow(root, target, &pair.from, &pair.to)
    {
        return Err(internal(error).into());
    }

    remember_renamed(carry, root, &pair.to, diff.modified.contains(&pair.to))?;

    Ok(Item {
        did: Did::Moved,
        what: format!("{} -> {}", pair.from.as_str(), pair.to.as_str()),
    })
}

/// Writes down where a confirmed move left the file: what the Layout now names, and whether the
/// tree still holds it.
fn remember_renamed(
    carry: &Carry<'_>,
    root: &Path,
    to: &LayoutPath,
    modified: bool,
) -> Result<(), Stop> {
    let disk = root.join(to.to_path_buf());
    if !disk.is_file() {
        return Ok(());
    }

    let path = cache_path(root, carry.layout);
    let mut cache = Cache::read(&path);

    // What the file holds now is read here rather than taken from the cache: the reading this run
    // made writes nothing, so an entry at the destination can describe an earlier occupant of the
    // path, and carrying its stamp or spans on would mislead the next reading.
    let entry = entry_of(&disk).map_err(internal)?;

    cache.insert(to.clone(), if modified { entry.disagreed() } else { entry });
    cache.write(&path).map_err(internal)?;

    Ok(())
}

/// Takes back a move the reading guessed at, leaving the two paths a loss and a gain.
///
/// The reading pairs two text files by how alike they are, and keeps that likeness in what it
/// wrote down about the lost path; forgetting it leaves the digest, which is what the path is
/// remembered by, and stops the two being paired. A move of two files that hold the same bytes is
/// one the reading found by digest, not by likeness, and is a fact rather than a guess.
fn take_back(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
) -> Result<Item, Stop> {
    let Some(pair) = rename_of(diff, path) else {
        return Err(Refusal::NoRename {
            path: path.as_str().to_owned(),
        }
        .into());
    };

    // A strong move is one the two being the same bytes makes: taking it back would be denying what
    // is there, so it is refused. Only a move the likeness only suggests is a guess to be undone.
    if pair.strong {
        return Err(Refusal::RealMove {
            from: pair.from.as_str().to_owned(),
            to: pair.to.as_str().to_owned(),
        }
        .into());
    }

    let cache_file = cache_path(root, carry.layout);
    let mut cache = Cache::read(&cache_file);

    let Some(was) = cache.get(&pair.from).cloned() else {
        return Err(Refusal::NoRename {
            path: path.as_str().to_owned(),
        }
        .into());
    };

    cache.insert(pair.from.clone(), was.without_spans());
    cache.write(&cache_file).map_err(internal)?;

    Ok(Item {
        did: Did::Broke,
        what: format!("{} / {}", pair.from.as_str(), pair.to.as_str()),
    })
}

/// Asserts that a lost path moved to `target`, so the next reading pairs them.
///
/// The reading knows a path moved by what it wrote down about the path that is gone; what is
/// written down here is what `target` holds now, so the two are the same to the next reading. What
/// changes is the memory, not the Layout: `--rename` is still what moves the path. A tree has no
/// content to write down, so what is written is the id of the lost entry taken into the tree's
/// mark, which is the whole of what a tree moving takes with it.
fn assert_move(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
    target: &str,
) -> Result<Item, Stop> {
    let layout = carry.layout;
    let not_lost = || Refusal::NotLost {
        path: path.as_str().to_owned(),
    };

    // A path the reading has already paired with the target is one it found moved, and asserting
    // that move is still what the run was asked to do. It is no longer in `lost`, since a move is
    // not also a loss, but the Layout still names it and the tree still does not hold it.
    let found = diff.renamed.iter().any(|pair| pair.from == *path);
    if !diff.lost.contains(path) && !found {
        return Err(not_lost().into());
    }

    let Some(id) = layout.id_of(path) else {
        return Err(not_lost().into());
    };

    let Ok(target) = LayoutPath::new(target) else {
        return Err(Refusal::Move {
            path: target.to_owned(),
            kind: MoveKind::Missing,
        }
        .into());
    };

    if layout.id_of(&target).is_some() {
        return Err(Refusal::Move {
            path: target.as_str().to_owned(),
            kind: MoveKind::Tracked,
        }
        .into());
    }

    if let Some(inside) = target_tree(root, &target) {
        let Some(data) = layout.entry(id) else {
            return Err(not_lost().into());
        };

        return layout_into_tree(carry, root, path, id, &data, &inside, &target);
    }

    let disk = root.join(target.to_path_buf());

    // A tree is a directory, and what it moved with is the id in its mark: writing the lost entry's
    // id there is what makes the next reading pair the two. A file is instead what it holds, which
    // is what the reading remembers until it can pair the paths itself.
    if layout
        .entry(id)
        .is_some_and(|data| data.kind() == EntryKind::Tree)
    {
        let Ok(tree) = Tree::open(root, &disk) else {
            return Err(Refusal::Move {
                path: target.as_str().to_owned(),
                kind: MoveKind::NotATree,
            }
            .into());
        };

        tree.write_local_id(id).map_err(internal)?;

        return Ok(Item {
            did: Did::Asserted,
            what: format!("{} -> {}", path.as_str(), target.as_str()),
        });
    }

    if !disk.is_file() {
        return Err(Refusal::Move {
            path: target.as_str().to_owned(),
            kind: MoveKind::Missing,
        }
        .into());
    }

    // The content written down is what the target holds now, which is what pairs the two paths
    // next time. What the Layout agrees with is still the version it names at the lost path: an
    // asserted move of a file that was edited as well has to leave that change to be reported,
    // and a target written down as agreeing with itself would be a move that changed nothing.
    let agreed = layout.entry(id).map(|data| data.version());
    let entry = entry_of(&disk).map_err(internal)?.with_agreed(agreed);

    let cache_file = cache_path(root, layout);
    let mut cache = Cache::read(&cache_file);
    cache.insert(path.clone(), entry);
    cache.write(&cache_file).map_err(internal)?;

    Ok(Item {
        did: Did::Asserted,
        what: format!("{} -> {}", path.as_str(), target.as_str()),
    })
}

/// Puts a moved file back where the Layout names it.
///
/// The Layout still names the path the file was at, since the move was never confirmed, so putting
/// the file back there undoes the move on disk. What the file holds is not touched, one that was
/// edited as well as moved is left changed at its old path, which is then `--restore-modify`'s to
/// settle, unless `completely`, which puts the version the Layout names back over it too, so the
/// move is undone in content as well as in place.
fn restore_move(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Item, Stop> {
    let Some(pair) = rename_of(diff, path) else {
        return Err(Refusal::NoRename {
            path: path.as_str().to_owned(),
        }
        .into());
    };

    let from_disk = root.join(pair.from.to_path_buf());
    let to_disk = root.join(pair.to.to_path_buf());

    // What the Layout names is where the file goes; a file already there is one the restore would
    // have to take away, and a restore does not take anything away.
    if from_disk.exists() {
        return Err(Refusal::RestoreExists {
            path: pair.from.as_str().to_owned(),
        }
        .into());
    }

    if let Some(parent) = from_disk.parent() {
        fs::create_dir_all(parent).map_err(internal)?;
    }

    record_files(content, &[from_disk.as_path(), to_disk.as_path()], || {
        fs::rename(&to_disk, &from_disk).map_err(internal)
    })?;

    let what = format!("{} <- {}", pair.from.as_str(), pair.to.as_str());

    if completely {
        // A tree moved whole, so what is at the old path is the tree again. Putting the version
        // back over it is the tree's own restore, rather than a file's bytes at the path.
        let tree = carry
            .layout
            .id_of(&pair.from)
            .and_then(|id| carry.layout.entry(id))
            .is_some_and(|data| data.kind() == EntryKind::Tree);
        if tree {
            let tree = Tree::open(root, &from_disk).map_err(internal)?;
            restore_tree(carry, &tree, content, true, cancellation)?;
        } else {
            put_version(carry, &pair.from, root, content)?;
        }

        return Ok(Item {
            did: Did::RestoredCompletely,
            what,
        });
    }

    Ok(Item {
        did: Did::RestoredMove,
        what,
    })
}

/// Puts a changed file back to the version the Layout names, writing over what it holds.
fn restore_modify(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
) -> Result<Item, Stop> {
    // A path the Layout does not name has no version to go back to: a move's destination is one of
    // these, which is why a move is put back first and only then has its content settled.
    if !diff.modified.contains(path) || carry.layout.id_of(path).is_none() {
        return Err(Refusal::NotModified {
            path: path.as_str().to_owned(),
        }
        .into());
    }

    put_version(carry, path, root, content)?;

    Ok(Item {
        did: Did::RestoredModify,
        what: path.as_str().to_owned(),
    })
}

/// Puts a deleted file back, taking the version the Layout names out of the store.
fn restore_delete(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
) -> Result<Item, Stop> {
    if !diff.lost.contains(path) || carry.layout.id_of(path).is_none() {
        return Err(Refusal::NotLost {
            path: path.as_str().to_owned(),
        }
        .into());
    }

    // A lost path is one the tree does not hold, so putting it back has nothing to land on: a file
    // already there is something to be told about rather than written over.
    if root.join(path.to_path_buf()).exists() {
        return Err(Refusal::RestoreExists {
            path: path.as_str().to_owned(),
        }
        .into());
    }

    put_version(carry, path, root, content)?;

    Ok(Item {
        did: Did::RestoredDelete,
        what: path.as_str().to_owned(),
    })
}

/// Puts a lost tree back whole, whether its directory is still there or was deleted.
///
/// It is the same work naming the tree does: the directory and its mark are made where nothing is,
/// and the structure the Layout records is written over the paths it names.
fn restore_lost_tree(
    carry: &Carry<'_>,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Item, Stop> {
    let at = root.join(path.to_path_buf());
    let tree = match Tree::locate(root, &at) {
        Ok(tree) if at.is_dir() => tree,
        _ => prepare_tree(content, root, path)?,
    };

    restore_tree(carry, &tree, content, completely, cancellation)?;

    Ok(Item {
        did: Did::RestoredDelete,
        what: path.as_str().to_owned(),
    })
}

/// Writes the version stored under `version` out to `disk`, making the way to it.
///
/// It is what putting a file back is made of, whether the file is one that changed or one that is
/// gone: the Layout names a version, the store holds the content it was made of, and the two are put
/// back together at the path. Content the store does not hold is brought from a Vault first, when
/// the run has one to ask.
fn write_recorded(content: &Content<'_, '_>, version: [u8; 32], disk: &Path) -> Result<(), Stop> {
    let Some(vcs) = content.index else {
        return Err(WriteError::NoIndex.into());
    };

    let recorded = recorded_hash(vcs, content.runtime, version).map_err(internal)?;

    write_stored(content, recorded, disk)
}

/// Writes the content stored under `stored` out to `disk`, making the way to it.
///
/// A version names its content through the variant it points at, while a variant file is written
/// from what the variant holds directly; both end here, where the content is brought when the store
/// does not have it and then put at the path.
fn write_stored(content: &Content<'_, '_>, stored: [u8; 32], disk: &Path) -> Result<(), Stop> {
    let Some(store) = content.storage else {
        return Err(WriteError::NoStore.into());
    };

    if let Some(parent) = disk.parent() {
        fs::create_dir_all(parent).map_err(internal)?;
    }

    if let Some(sources) = content.sources {
        sources.bring(store, &[Key::new(stored)]);
    }

    record_files(content, &[disk], || -> Result<(), Stop> {
        content
            .runtime
            .block_on(extract_file(store, &Key::new(stored), disk))?;
        Ok(())
    })
}

/// The content the variant `hash` was brought in with.
fn variant_storage(
    vcs: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
    hash: Blake3Hash,
) -> Result<Blake3Hash, String> {
    let variant = runtime
        .block_on(vcs.read(Key::new(hash)))
        .map_err(|error| error.reason())?
        .expect_variant()
        .map_err(|error| error.to_string())?;

    Ok(*variant.storage_hash())
}

/// Collects `path` as one the run put back to the version the Layout names.
///
/// Putting a file back is what makes the two agree, so what the reading remembers of the path has to
/// say so: a path left marked as disagreed, by a move that was edited and confirmed, would go on
/// being reported as changed after its content was put back. The cache is written once for all of
/// them when the run ends: reading and writing the whole cache once per file made restoring many
/// files cost the square of their count.
fn remember_restored(content: &Content<'_, '_>, path: &LayoutPath) {
    content.restored.borrow_mut().insert(path.clone());
}

/// Writes down that every path put back holds what the Layout names again, once for the run.
fn flush_restored(
    carry: &Carry<'_>,
    content: &Content<'_, '_>,
    root: &Path,
) -> Result<(), WriteError> {
    let restored: Vec<LayoutPath> = content.restored.borrow().iter().cloned().collect();
    if restored.is_empty() {
        return Ok(());
    }

    let cache_file = cache_path(root, carry.layout);
    let mut cache = Cache::read(&cache_file);
    for path in restored {
        let disk = root.join(path.to_path_buf());
        if !disk.is_file() {
            continue;
        }
        let entry = entry_of(&disk).map_err(internal)?;
        cache.insert(path, entry);
    }

    cache.write(&cache_file).map_err(internal)
}

/// Writes the version the Layout names for `path` over what is there, and remembers that it does.
///
/// A file's content is put back by naming what the Layout holds for it and letting the store hand
/// that version out at the path, whether the file is one that changed or one that is gone, since
/// both want the same thing written, and remembering it is what stops the path being reported as
/// changed once it agrees again.
fn put_version(
    carry: &Carry<'_>,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
) -> Result<(), Stop> {
    let not_restorable = || Refusal::NotRestorable {
        path: path.as_str().to_owned(),
    };

    let Some(id) = carry.layout.id_of(path) else {
        return Err(not_restorable().into());
    };
    let Some(data) = carry.layout.entry(id) else {
        return Err(not_restorable().into());
    };

    write_recorded(content, data.version(), &root.join(path.to_path_buf()))?;

    remember_restored(content, path);

    Ok(())
}

/// Puts the path back to what the Layout names, whichever of the three it needs.
fn restore_whichever(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    path: &LayoutPath,
    root: &Path,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Item, Stop> {
    if rename_of(diff, path).is_some() {
        return restore_move(carry, diff, path, root, content, completely, cancellation);
    }

    if diff.lost.contains(path) && carry.layout.id_of(path).is_some() {
        return restore_delete(carry, diff, path, root, content);
    }

    if diff.modified.contains(path) && carry.layout.id_of(path).is_some() {
        return restore_modify(carry, diff, path, root, content);
    }

    Err(Refusal::NotRestorable {
        path: path.as_str().to_owned(),
    }
    .into())
}

/// Puts every path under a directory back to what the Layout names, each by what it needs.
///
/// A move is settled first: its destination is not a path the Layout names, so content can only be
/// put back once the file is where the Layout names it. What is left, a path the tree no longer
/// holds, and one that changed where it is, is put back after. A path the tree holds and no Layout
/// names (`untagged`) is left where it lies, since there is nothing it is to be put back to.
fn restore_all(
    carry: &Carry<'_>,
    diff: &TreeDiff,
    prefix: &str,
    root: &Path,
    content: &Content<'_, '_>,
    completely: bool,
    cancellation: &Cancellation,
) -> Result<Vec<Item>, Stop> {
    let mut items = Vec::new();

    for pair in &diff.renamed {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }
        if !(under(prefix, &pair.from) || under(prefix, &pair.to)) {
            continue;
        }

        items.push(restore_move(
            carry,
            diff,
            &pair.from,
            root,
            content,
            completely,
            cancellation,
        )?);
    }

    for path in &diff.lost {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }
        let Some(id) = carry.layout.id_of(path) else {
            continue;
        };
        if !under(prefix, path) {
            continue;
        }

        // A lost tree is put back whole, as it is when the tree itself is named: what the version
        // holds is a structure rather than a file's bytes, and writing it at the path would leave a
        // structure object where a directory belongs.
        if carry
            .layout
            .entry(id)
            .is_some_and(|data| data.kind() == EntryKind::Tree)
        {
            items.push(restore_lost_tree(
                carry,
                path,
                root,
                content,
                completely,
                cancellation,
            )?);

            continue;
        }

        items.push(restore_delete(carry, diff, path, root, content)?);
    }

    for path in &diff.modified {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }
        if !under(prefix, path) || carry.layout.id_of(path).is_none() {
            continue;
        }

        items.push(restore_modify(carry, diff, path, root, content)?);
    }

    Ok(items)
}

/// The stored hash the version `hash` names, as the Layout records it.
fn recorded_hash(
    vcs: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
    hash: [u8; 32],
) -> Result<[u8; 32], String> {
    let version = runtime
        .block_on(vcs.read(Key::new(hash)))
        .map_err(|error| error.reason())?
        .expect_version()
        .map_err(|error| error.to_string())?;

    let variant = runtime
        .block_on(vcs.read(Key::new(*version.variant())))
        .map_err(|error| error.reason())?
        .expect_variant()
        .map_err(|error| error.to_string())?;

    Ok(*variant.storage_hash())
}

/// Points `link` at `target`, on either platform a tree may be on.
#[cfg(unix)]
fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Points `link` at `target`, on either platform a tree may be on.
#[cfg(windows)]
fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{EntryKind, LayoutPath, MutableData};
    use rorolala_storage::{Codec, Key, key_of_file};
    use rorolala_tree::{
        EntryKind as TreeEntryKind, EntryRecord, FileMode, Tree, TreeEntry, TreeNodes,
        TreeStructure,
    };
    use rorolala_utils_location::{Locate as _, normalize};
    use rorolala_utils_progress::Progress;
    use rorolala_vault::Vault;
    use rorolala_vcs::VCSIndex;
    use rorolala_workspace::Workspace;
    use rorolala_workspace_analyze::{Cache, cache_path, tree_diff};
    use uuid::Uuid;

    use super::{
        AlignMode, AlignRequest, Carry, Did, FileEffect, Item, Messages, Mode, MoveKind, Options,
        Outcome, Refusal, Settled, WriteAlign, align_entry, align_entry_at, align_vault_at,
        align_vault_entry, settle,
    };
    use crate::write::entry;
    use crate::write::request::Common;
    use crate::write::track::batch::{TrackAgreed, TrackInput, TrackMessage};
    use crate::write::track::{
        TrackOptions, track_apply_at, track_file, track_plan_at, track_vault_file,
    };
    use crate::write::{Cancellation, Effect, Journal, WriteError, WriteProgress};

    #[test]
    fn a_path_is_aligned_to_a_version_and_a_description() {
        let dir = std::env::temp_dir().join(format!("rola-write-align-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        let first = track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        fs::write(dir.join("a.txt"), b"two").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();

        let aligned = align_entry(
            &workspace,
            &dir,
            "a.txt",
            &first.version.to_string(),
            Some("alice"),
            "aligned",
            Some("share"),
        )
        .unwrap();

        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");
        let layout = workspace.layout().unwrap();
        let entry = layout.entry(aligned.id).unwrap();
        assert_eq!(entry.version(), *first.version.digest());
        assert_eq!(entry.description(), "aligned");
        assert_eq!(entry.owner(), Some("alice"));
        assert_eq!(entry.preference(), Some("share"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vault_path_is_aligned_to_a_version() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-align-vault-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Vault::create(&dir).unwrap();
        let vault = Vault::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        let first = track_vault_file(
            &vault,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        fs::write(dir.join("a.txt"), b"two").unwrap();
        track_vault_file(
            &vault,
            &dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();

        let aligned = align_vault_entry(
            &vault,
            &dir,
            "a.txt",
            &first.version.to_string(),
            Some("alice"),
            "aligned",
            Some("share"),
        )
        .unwrap();

        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");
        let layout = vault.layout().unwrap();
        let entry = layout.entry(aligned.id).unwrap();
        assert_eq!(entry.version(), *first.version.digest());
        assert_eq!(entry.description(), "aligned");
        assert_eq!(entry.owner(), Some("alice"));
        assert_eq!(entry.preference(), Some("share"));

        let _ = fs::remove_dir_all(&dir);
    }

    /// Settles one path over `dir`, with nothing to fetch from.
    fn settled(dir: &std::path::Path, path: &str, mode: &Mode, options: Options) -> Settled {
        let workspace = Workspace::locate(dir).unwrap();
        let layout = workspace.layout().unwrap();
        let rules = IgnoreRuleSet::empty();
        let messages = Messages::default();
        let progress = Progress::silent();
        let index = VCSIndex::locate(dir);
        let storage = workspace.storage_set().ok();
        let account = crate::keys::account_named("alice", Some(&workspace), None);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            cwd: dir,
            rules: &rules,
            storage: storage.as_ref(),
            index: index.as_ref(),
            account: account.as_ref(),
            candidates: &[],
            offline: true,
            concurrency: 1,
            progress: &progress,
            messages: &messages,
            runtime: &runtime,
        };

        settle(&carry, path, mode, options, &Cancellation::new())
    }

    /// A run that confirms a loss takes the entry out of the Layout and says so.
    #[test]
    fn a_lost_path_is_confirmed_gone() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-align-gone-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();

        let settled = settled(&dir, "a.txt", &Mode::Delete, Options::default());

        match settled.outcome.expect("the run settles") {
            Outcome::Paths(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].did, Did::Deleted);
                assert_eq!(items[0].what, "a.txt");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            workspace
                .layout()
                .unwrap()
                .id_of(&LayoutPath::new("a.txt").unwrap())
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A run that puts a deleted file back writes the version the Layout names over it.
    #[test]
    fn a_deleted_file_is_put_back_out_of_the_store() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-align-restore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();

        let settled = settled(&dir, "a.txt", &Mode::RestoreDelete, Options::default());

        match settled.outcome.expect("the run settles") {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::RestoredDelete),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A request document names its mode, and leaves the two flags out when they are not said.
    #[test]
    fn an_alignment_request_names_its_mode() {
        let request: AlignRequest = serde_json::from_str(
            r#"{"workspace":"/work","path":"a.txt","mode":{"kind":"move_to","path":"b.txt"}}"#,
        )
        .expect("the request reads");

        assert_eq!(
            request.mode,
            AlignMode::MoveTo {
                path: "b.txt".to_owned()
            }
        );
        assert!(!request.completely);
        assert!(!request.include_ignored);
    }

    /// A request runs the alignment it names out of the Workspace it names.
    #[test]
    fn an_alignment_request_runs_out_of_its_workspace() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-align-request-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();

        let request = AlignRequest {
            common: Common {
                workspace: dir.clone(),
                ..Common::default()
            },
            // Relative, to prove it is read against the Workspace root rather than the process
            // directory the test binary happens to run in.
            path: "a.txt".to_owned(),
            mode: AlignMode::Delete,
            completely: false,
            include_ignored: false,
        };

        match request
            .run(&Progress::silent(), &Cancellation::new())
            .expect("the run settles")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::Deleted),
            other => panic!("{other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// Asserting a move of a file that was edited as well leaves the change to be reported.
    ///
    /// What an assertion writes down is what the target holds now, so the next reading pairs the two
    /// paths. What the lost path was known to agree with is the version the Layout names, and it has to
    /// be carried over: a path written down as agreeing with what it holds now is a move that changed
    /// nothing, and a move the likeness found is one that changed something by definition.
    #[test]
    fn an_asserted_move_of_an_edited_file_is_still_modified() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-align-assert-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        let prose = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
        fs::write(dir.join("a.txt"), prose.as_bytes()).unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        // Moved, and edited as well: alike enough to be the same file, not the same bytes.
        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        fs::write(dir.join("b.txt"), format!("{prose}nine\n").as_bytes()).unwrap();

        let request = AlignRequest {
            common: Common {
                workspace: dir.clone(),
                ..Common::default()
            },
            path: "a.txt".to_owned(),
            mode: AlignMode::MoveTo {
                path: "b.txt".to_owned(),
            },
            completely: false,
            include_ignored: false,
        };

        match request
            .run(&Progress::silent(), &Cancellation::new())
            .expect("the move is asserted")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::Asserted),
            other => panic!("{other:?}"),
        }

        let layout = workspace.layout().unwrap();
        let diff =
            tree_diff(&layout, &workspace, 0.6, &IgnoreRuleSet::empty()).expect("the tree reads");

        assert_eq!(diff.renamed.len(), 1, "{diff:?}");
        assert_eq!(diff.renamed[0].from.as_str(), "a.txt");
        assert_eq!(diff.renamed[0].to.as_str(), "b.txt");
        assert!(
            diff.modified.iter().any(|path| path.as_str() == "b.txt"),
            "{diff:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// An outcome says which of the four it is, and carries what it came to.
    #[test]
    fn an_alignment_outcome_says_which_one_it_is() {
        let paths = Outcome::Paths(vec![Item {
            did: Did::Deleted,
            what: "a.txt".to_owned(),
        }]);
        let answer = WriteAlign::of(&paths);
        assert_eq!(answer.kind(), "paths");
        assert_eq!(answer.paths_count(), 1);
        let item = answer.paths_at(0).expect("the item is there");
        assert_eq!(item.did(), "deleted");
        assert_eq!(item.what(), "a.txt");

        let refused = Outcome::Refused(Refusal::Move {
            path: "a.txt".to_owned(),
            kind: MoveKind::Tracked,
        });
        let answer = WriteAlign::of(&refused);
        assert_eq!(answer.kind(), "refused");
        let refusal = answer.refusal().expect("the refusal is there");
        assert_eq!(refusal.kind(), "move");
        assert_eq!(refusal.move_kind(), "tracked");
    }

    /// A Workspace holding one tree at `tree`, with `one` in `a.txt`, and a key file that lets a
    /// recording act as `alice` without signing anything.
    fn tree_workspace(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rola-cov-align-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/a.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        fs::create_dir_all(dir.join(".rola/auth")).unwrap();
        fs::write(
            dir.join(".rola/auth/alice.pem"),
            b"a key this test never signs with",
        )
        .unwrap();

        dir
    }

    /// A Workspace whose root is the tree, with `one` in `a.txt`, and the key file a recording acts
    /// as `alice` with.
    fn root_tree_workspace(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rola-cov-align-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".rola-tree")).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        fs::create_dir_all(dir.join(".rola/auth")).unwrap();
        fs::write(
            dir.join(".rola/auth/alice.pem"),
            b"a key this test never signs with",
        )
        .unwrap();

        dir
    }

    /// Records the tree `name` as its work stands.
    fn record_tree(dir: &std::path::Path, name: &str) {
        let workspace = Workspace::locate(dir).expect("the Workspace is there");
        crate::write::tree::stage_paths(
            &workspace,
            &dir.join(name),
            "",
            &["a.txt".to_owned()],
            false,
        )
        .expect("the work stages");

        let request = TrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                ..Default::default()
            },
            files: vec![name.to_owned()].into(),
            replace: false,
            policy: String::new(),
            include_ignored: false,
        };
        let progress = WriteProgress::new();
        let cancellation = Cancellation::new();
        let planned = track_plan_at(&request, &progress, &cancellation).expect("the tree plans");
        let subject = planned.subject_at(0).expect("the tree is a subject");
        let agreed = vec![TrackAgreed {
            path: subject.path(),
            digest: subject.digest(),
        }];
        let messages = vec![TrackMessage {
            path: subject.path(),
            text: "recorded".to_owned(),
        }];
        track_apply_at(&request, &agreed, &messages, &progress, &cancellation)
            .expect("the tree records");
    }

    /// A changed file is put back to the version the Layout names, whichever way the run asked for
    /// it, and the path is written down as agreeing again.
    #[test]
    fn a_changed_file_is_put_back_to_its_version() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-modified-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::write(dir.join("a.txt"), b"two").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();
        fs::write(dir.join("a.txt"), b"three").unwrap();

        match settled(&dir, "a.txt", &Mode::Restore, Options::default())
            .outcome
            .expect("the run settles")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::RestoredModify),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"two");

        fs::write(dir.join("a.txt"), b"four").unwrap();
        match settled(&dir, "a.txt", &Mode::RestoreModify, Options::default())
            .outcome
            .expect("the run settles")
        {
            Outcome::Paths(items) => assert_eq!(items[0].what, "a.txt"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"two");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A file that did not change is not a change to put back, and a path outside the Workspace is
    /// not one a run may act on at all.
    #[test]
    fn a_path_with_nothing_to_put_back_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-refused-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        assert!(matches!(
            settled(&dir, "a.txt", &Mode::RestoreModify, Options::default()).outcome,
            Ok(Outcome::Refused(Refusal::NotModified { .. }))
        ));
        assert!(matches!(
            settled(&dir, "../outside.txt", &Mode::Restore, Options::default()).outcome,
            Ok(Outcome::Refused(Refusal::Argument))
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A deleted file is put back out of the store, and one that is there again is something to be
    /// told about rather than written over.
    #[test]
    fn a_deleted_file_is_not_written_over() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-deleted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();

        assert!(matches!(
            settled(&dir, "a.txt", &Mode::RestoreDelete, Options::default()).outcome,
            Ok(Outcome::Paths(_))
        ));
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A run the caller stopped before it began settles nothing at all.
    #[test]
    fn a_cancelled_run_settles_nothing() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-cancelled-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let rules = IgnoreRuleSet::empty();
        let messages = Messages::default();
        let progress = Progress::silent();
        let index = VCSIndex::locate(&dir);
        let storage = workspace.storage_set().ok();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            cwd: &dir,
            rules: &rules,
            storage: storage.as_ref(),
            index: index.as_ref(),
            account: None,
            candidates: &[],
            offline: true,
            concurrency: 1,
            progress: &progress,
            messages: &messages,
            runtime: &runtime,
        };
        let cancellation = Cancellation::new();
        cancellation.cancel();

        let settled = settle(
            &carry,
            "a.txt",
            &Mode::Restore,
            Options::default(),
            &cancellation,
        );
        assert!(matches!(settled.outcome, Err(WriteError::Cancelled)));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A move the reading found is confirmed by writing the Layout's path, and taken back only when
    /// the likeness is a guess rather than the two files holding the same bytes.
    #[test]
    fn a_move_is_confirmed_or_taken_back() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-rename-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();

        match settled(&dir, "a.txt", &Mode::Rename, Options::default())
            .outcome
            .expect("the move is confirmed")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Moved);
                assert_eq!(items[0].what, "a.txt -> b.txt");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            workspace
                .layout()
                .unwrap()
                .id_of(&LayoutPath::new("b.txt").unwrap())
                .is_some()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A move of two files that hold the same bytes is a fact, and a run that guessed at one is
    /// taken back leaving a loss and a gain.
    #[test]
    fn a_guessed_move_is_the_one_that_is_taken_back() {
        let dir = std::env::temp_dir().join(format!("rola-cov-align-break-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let prose = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
        fs::write(dir.join("a.txt"), prose.as_bytes()).unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        fs::write(dir.join("b.txt"), format!("{prose}nine\n").as_bytes()).unwrap();

        match settled(&dir, "a.txt", &Mode::Break, Options::default())
            .outcome
            .expect("the guess is taken back")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Broke);
                assert_eq!(items[0].what, "a.txt / b.txt");
            }
            other => panic!("{other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// A move the reading did not find is asserted for the next reading, which pairs the two paths
    /// by what the lost path is written down as holding.
    #[test]
    fn a_move_the_reading_missed_is_asserted() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-assert-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        fs::write(
            dir.join("b.txt"),
            b"a wholly different sentence about nothing at all",
        )
        .unwrap();

        match settled(
            &dir,
            "a.txt",
            &Mode::Move("b.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "a.txt -> b.txt");
            }
            other => panic!("{other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// A directory named by a restore is every path under it, each put back by what it needs.
    #[test]
    fn a_directory_is_put_back_one_path_at_a_time() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-restore-all-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(dir.join(name), format!("{name} one")).unwrap();
            track_file(
                &workspace,
                &dir,
                name,
                "alice",
                "first",
                TrackOptions::default(),
            )
            .unwrap();
        }
        // One changed, one gone, and one moved.
        fs::write(dir.join("a.txt"), b"changed").unwrap();
        fs::remove_file(dir.join("b.txt")).unwrap();
        fs::rename(dir.join("c.txt"), dir.join("d.txt")).unwrap();

        match settled(&dir, ".", &Mode::Restore, Options::default())
            .outcome
            .expect("the directory is put back")
        {
            Outcome::Paths(items) => assert_eq!(items.len(), 3),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"a.txt one");
        assert_eq!(fs::read(dir.join("b.txt")).unwrap(), b"b.txt one");
        assert_eq!(fs::read(dir.join("c.txt")).unwrap(), b"c.txt one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// The one-entry C call aligns a Workspace path and a Vault path to a version.
    #[test]
    fn a_one_entry_align_crosses_the_abi() {
        let dir = std::env::temp_dir().join(format!("rola-cov-align-abi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();
        let first = track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::write(dir.join("a.txt"), b"two").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();

        let aligned = align_entry_at(&dir, "a.txt", &first.version.hex(), "", "aligned", "")
            .expect("the path is aligned");
        assert_eq!(aligned.version(), first.version.to_string());
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let vault_dir =
            std::env::temp_dir().join(format!("rola-cov-align-abi-vault-{}", std::process::id()));
        let _ = fs::remove_dir_all(&vault_dir);
        fs::create_dir_all(&vault_dir).unwrap();
        Vault::create(&vault_dir).unwrap();
        let vault = Vault::locate(&vault_dir).unwrap();
        fs::write(vault_dir.join("a.txt"), b"one").unwrap();
        let first = track_vault_file(
            &vault,
            &vault_dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::write(vault_dir.join("a.txt"), b"two").unwrap();
        track_vault_file(
            &vault,
            &vault_dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();

        let aligned = align_vault_at(&vault_dir, "a.txt", &first.version.hex(), "", "aligned", "")
            .expect("the path is aligned");
        assert_eq!(aligned.version(), first.version.to_string());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&vault_dir);
    }

    /// A tree named by a restore is the whole of it: the version's structure over the work, and
    /// what the tree never recorded taken out when the run was told to go completely.
    #[test]
    fn a_tree_is_put_back_whole() {
        let dir = tree_workspace("tree-restore");
        record_tree(&dir, "tree");
        fs::write(dir.join("tree/a.txt"), b"two").unwrap();
        fs::write(dir.join("tree/extra.txt"), b"extra").unwrap();

        let settled = settled(
            &dir,
            "tree",
            &Mode::Restore,
            Options {
                completely: true,
                include_ignored: false,
            },
        );
        assert!(matches!(
            settled.outcome.expect("the tree is put back"),
            Outcome::Tree { path } if path == "tree"
        ));
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");
        assert!(!dir.join("tree/extra.txt").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    /// The Workspace root can be a tree, and a restore names it by `.` like any other tree.
    #[test]
    fn a_root_tree_is_put_back_whole() {
        let dir = root_tree_workspace("root-tree");
        record_tree(&dir, ".");
        fs::write(dir.join("a.txt"), b"two").unwrap();

        let settled = settled(&dir, ".", &Mode::Restore, Options::default());
        assert!(matches!(
            settled.outcome.expect("the root tree is put back"),
            Outcome::Tree { path } if path == "."
        ));
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree whose directory is gone is made again from the version the Layout records.
    #[test]
    fn a_deleted_tree_is_made_again() {
        let dir = tree_workspace("tree-gone");
        record_tree(&dir, "tree");
        fs::remove_dir_all(dir.join("tree")).unwrap();

        let settled = settled(&dir, "tree", &Mode::RestoreDelete, Options::default());
        assert!(matches!(
            settled.outcome.expect("the tree is made again"),
            Outcome::Tree { .. }
        ));
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A plain file inside a tree is not an entry, so alignment refuses it in every mode.
    #[test]
    fn a_plain_file_inside_a_tree_is_not_an_entry() {
        let dir = tree_workspace("tree-file");
        record_tree(&dir, "tree");
        fs::write(dir.join("tree/a.txt"), b"two").unwrap();

        for mode in [
            Mode::RestoreModify,
            Mode::RestoreStaged,
            Mode::Restore,
            Mode::RestoreDelete,
            Mode::Delete,
            Mode::Rename,
            Mode::Move("tree/moved.txt".to_owned()),
        ] {
            let answer = settled(&dir, "tree/a.txt", &mode, Options::default());
            assert!(
                matches!(
                    answer.outcome.expect("the run answers"),
                    Outcome::Refused(Refusal::NotAnEntry { path }) if path == "tree/a.txt"
                ),
                "{mode:?}"
            );
        }
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"two");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A plain file inside the root tree is not an entry either.
    #[test]
    fn a_plain_file_inside_a_root_tree_is_not_an_entry() {
        let dir = root_tree_workspace("root-tree-file");
        record_tree(&dir, ".");
        fs::write(dir.join("a.txt"), b"two").unwrap();

        let answer = settled(&dir, "a.txt", &Mode::RestoreModify, Options::default());
        assert!(matches!(
            answer.outcome.expect("the run answers"),
            Outcome::Refused(Refusal::NotAnEntry { path }) if path == "a.txt"
        ));
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"two");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A lost tree under a directory a restore names is made again whole rather than written as a
    /// structure object at its path.
    #[test]
    fn a_lost_tree_under_a_directory_is_made_again() {
        let dir = tree_workspace("tree-all");
        record_tree(&dir, "tree");
        fs::remove_dir_all(dir.join("tree")).unwrap();

        let settled = settled(&dir, ".", &Mode::Restore, Options::default());
        match settled.outcome.expect("the directory is put back") {
            Outcome::Paths(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].did, Did::RestoredDelete);
                assert_eq!(items[0].what, "tree");
            }
            other => panic!("{other:?}"),
        }
        assert!(dir.join("tree").is_dir());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// Records `path` as a position inside the tree `name`, and commits the tree so the position is
    /// in the version the Layout names.
    fn record_position(
        dir: &std::path::Path,
        name: &str,
        path: &str,
        bytes: &[u8],
    ) -> (Uuid, [u8; 32]) {
        let disk = dir.join(name).join(path);
        if let Some(parent) = disk.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&disk, bytes).unwrap();
        let named = if name == "." {
            path.to_owned()
        } else {
            format!("{name}/{path}")
        };
        let request = TrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                ..Default::default()
            },
            files: vec![named].into(),
            replace: false,
            policy: String::new(),
            include_ignored: false,
        };
        let progress = WriteProgress::new();
        let cancellation = Cancellation::new();
        let planned =
            track_plan_at(&request, &progress, &cancellation).expect("the position plans");
        let subject = planned.subject_at(0).expect("the position is a subject");
        let agreed = vec![TrackAgreed {
            path: subject.path(),
            digest: subject.digest(),
        }];
        let messages = vec![TrackMessage {
            path: subject.path(),
            text: "position".to_owned(),
        }];
        track_apply_at(&request, &agreed, &messages, &progress, &cancellation)
            .expect("the position records");

        let tree = Tree::open(dir, &dir.join(name)).expect("the tree opens");
        let staged = tree
            .staging()
            .structure()
            .expect("the tree reads")
            .expect("the position staged");
        let record = staged
            .entry(path)
            .and_then(|entry| entry.record())
            .cloned()
            .expect("the position staged its record");
        record_tree(dir, name);

        (record.id(), record.version())
    }

    /// A position lost from the work is confirmed gone in the tree's staging, and put back without
    /// restoring the whole tree.
    #[test]
    fn a_position_is_confirmed_gone_and_put_back_alone() {
        let dir = tree_workspace("entry-delete");
        record_tree(&dir, "tree");
        record_position(&dir, "tree", "pinned.txt", b"pinned");
        fs::write(dir.join("tree/extra.txt"), b"extra").unwrap();
        fs::remove_file(dir.join("tree/pinned.txt")).unwrap();

        match settled(
            &dir,
            "tree/pinned.txt",
            &Mode::RestoreDelete,
            Options::default(),
        )
        .outcome
        .expect("the run settles")
        {
            Outcome::Paths(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].did, Did::RestoredDelete);
                assert_eq!(items[0].what, "tree/pinned.txt");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("tree/pinned.txt")).unwrap(), b"pinned");
        assert_eq!(fs::read(dir.join("tree/extra.txt")).unwrap(), b"extra");

        fs::remove_file(dir.join("tree/pinned.txt")).unwrap();
        match settled(&dir, "tree/pinned.txt", &Mode::Delete, Options::default())
            .outcome
            .expect("the run settles")
        {
            Outcome::Paths(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].did, Did::Deleted);
                assert_eq!(items[0].what, "tree/pinned.txt");
            }
            other => panic!("{other:?}"),
        }
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        assert!(staged.entry("pinned.txt").is_none());
        assert_eq!(tree.staging().entry_updates().unwrap(), Vec::new());
        assert_eq!(fs::read(dir.join("tree/extra.txt")).unwrap(), b"extra");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A changed position is put back from the version it pins.
    #[test]
    fn a_changed_position_is_put_back_from_its_record() {
        let dir = tree_workspace("entry-modify");
        record_tree(&dir, "tree");
        record_position(&dir, "tree", "pinned.txt", b"pinned");

        fs::write(dir.join("tree/pinned.txt"), b"changed").unwrap();
        match settled(&dir, "tree/pinned.txt", &Mode::Restore, Options::default())
            .outcome
            .expect("the run settles")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::RestoredModify);
                assert_eq!(items[0].what, "tree/pinned.txt");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("tree/pinned.txt")).unwrap(), b"pinned");

        fs::write(dir.join("tree/pinned.txt"), b"again").unwrap();
        let answer = settled(
            &dir,
            "tree/pinned.txt",
            &Mode::RestoreModify,
            Options::default(),
        );
        assert!(matches!(
            answer.outcome.expect("the run settles"),
            Outcome::TreeFile { staged: false, .. }
        ));
        assert_eq!(fs::read(dir.join("tree/pinned.txt")).unwrap(), b"pinned");

        fs::write(dir.join("tree/pinned.txt"), b"third").unwrap();
        assert!(matches!(
            settled(
                &dir,
                "tree/pinned.txt",
                &Mode::RestoreStaged,
                Options::default()
            )
            .outcome,
            Ok(Outcome::Refused(Refusal::NotStaged { .. }))
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path inside a tree whose directory is gone names the whole tree, which a restore puts back.
    #[test]
    fn a_path_inside_a_lost_tree_restores_the_whole_tree() {
        let dir = tree_workspace("entry-lost-tree-path");
        record_tree(&dir, "tree");
        fs::remove_dir_all(dir.join("tree")).unwrap();

        let answer = settled(&dir, "tree/a.txt", &Mode::Restore, Options::default());
        match answer.outcome.expect("the tree is put back") {
            Outcome::Tree { path } => assert_eq!(path, "tree"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");
        assert!(dir.join("tree/.rola-tree").is_dir());

        // A content mode has nothing to settle for a lost tree either.
        fs::remove_dir_all(dir.join("tree")).unwrap();
        assert!(matches!(
            settled(&dir, "tree/a.txt", &Mode::RestoreModify, Options::default()).outcome,
            Ok(Outcome::Refused(Refusal::TreeUnsupported))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
    /// A moved position is written into the tree's staging or into the Layout as the destination
    /// asks, keeping its `Uuid` and version.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario covering the destinations a position may move to"
    )]
    fn a_position_moves_inside_its_tree_or_out_of_one() {
        let dir = tree_workspace("entry-move");
        record_tree(&dir, "tree");
        let (record_id, record_version) = record_position(&dir, "tree", "pinned.txt", b"pinned");
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();

        fs::rename(dir.join("tree/pinned.txt"), dir.join("tree/moved.txt")).unwrap();
        match settled(
            &dir,
            "tree/pinned.txt",
            &Mode::Move("tree/moved.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "tree/pinned.txt -> tree/moved.txt");
            }
            other => panic!("{other:?}"),
        }
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        let moved = staged.entry("moved.txt").expect("the position moved");
        assert_eq!(moved.kind(), TreeEntryKind::Entry);
        assert_eq!(moved.record().unwrap().id(), record_id);
        assert_eq!(moved.record().unwrap().version(), record_version);
        assert!(staged.entry("pinned.txt").is_none());
        let updates = fs::read_to_string(tree.staging().entry_updates_path()).unwrap();
        assert!(updates.contains(&format!("U\tmoved.txt\t-\t{record_id}")));

        let _ = fs::remove_dir_all(&dir);

        // Out of a tree and into the Layout: the Layout names the position it became.
        let dir = tree_workspace("entry-move-out");
        record_tree(&dir, "tree");
        let (outside_id, outside_version) = record_position(&dir, "tree", "pinned.txt", b"pinned");
        let workspace = Workspace::locate(&dir).unwrap();
        fs::rename(dir.join("tree/pinned.txt"), dir.join("outside.txt")).unwrap();
        match settled(
            &dir,
            "tree/pinned.txt",
            &Mode::Move("outside.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::Asserted),
            other => panic!("{other:?}"),
        }
        let layout = workspace.layout().unwrap();
        let outside = LayoutPath::new("outside.txt").unwrap();
        let id = layout
            .id_of(&outside)
            .expect("the Layout names the position");
        assert_eq!(id, outside_id);
        assert_eq!(layout.entry(id).unwrap().version(), outside_version);
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        assert!(staged.entry("pinned.txt").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    /// A position inside a tree moved in the work is confirmed or taken back by what the tree's
    /// reading found, and a lost one is put back in place.
    #[test]
    fn a_move_inside_a_tree_is_confirmed_taken_back_or_put_back() {
        let dir = tree_workspace("entry-rename");
        record_tree(&dir, "tree");
        record_position(&dir, "tree", "pinned.txt", b"pinned");
        fs::rename(dir.join("tree/pinned.txt"), dir.join("tree/moved.txt")).unwrap();

        match settled(&dir, "tree/pinned.txt", &Mode::Rename, Options::default())
            .outcome
            .expect("the move is confirmed")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Moved);
                assert_eq!(items[0].what, "tree/pinned.txt -> tree/moved.txt");
            }
            other => panic!("{other:?}"),
        }
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        assert!(staged.entry("moved.txt").is_some());
        assert!(staged.entry("pinned.txt").is_none());

        let _ = fs::remove_dir_all(&dir);

        let dir = tree_workspace("entry-break");
        record_tree(&dir, "tree");
        record_position(&dir, "tree", "pinned.txt", b"pinned");
        fs::rename(dir.join("tree/pinned.txt"), dir.join("tree/moved.txt")).unwrap();

        match settled(&dir, "tree/pinned.txt", &Mode::Break, Options::default())
            .outcome
            .expect("the move is taken back")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::Broke),
            other => panic!("{other:?}"),
        }
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        assert!(staged.entry("pinned.txt").is_none());
        assert!(staged.entry("moved.txt").is_none());
        assert!(dir.join("tree/moved.txt").exists());

        let _ = fs::remove_dir_all(&dir);

        let dir = tree_workspace("entry-restore-move");
        record_tree(&dir, "tree");
        record_position(&dir, "tree", "pinned.txt", b"pinned");
        fs::rename(dir.join("tree/pinned.txt"), dir.join("tree/moved.txt")).unwrap();

        match settled(
            &dir,
            "tree/pinned.txt",
            &Mode::RestoreMove,
            Options::default(),
        )
        .outcome
        .expect("the move is put back")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::RestoredMove);
                assert_eq!(items[0].what, "tree/pinned.txt <- tree/moved.txt");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(dir.join("tree/pinned.txt")).unwrap(), b"pinned");
        assert!(!dir.join("tree/moved.txt").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    /// Records a tree target position at `path` inside the tree `name`, pinning a version whose
    /// files are `files` (paths inside the pinned tree, with their content).
    fn record_pinned_tree(dir: &std::path::Path, name: &str, path: &str, files: &[(&str, &[u8])]) {
        let workspace = Workspace::locate(dir).expect("the Workspace is there");
        let layout = workspace.layout().expect("the Layout opens");
        let store = workspace.storage_set().expect("the store opens");
        let index = VCSIndex::locate(dir).expect("the index is there");
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let mut inner = Vec::new();
        for (file, bytes) in files {
            let content = runtime
                .block_on(store.write_object(bytes, Codec::Raw))
                .expect("the pinned content is stored");
            inner.push(TreeEntry::file(*file, FileMode::Regular, content));
        }
        let structure = TreeStructure::build(None, inner).expect("the pinned structure");
        let description = runtime
            .block_on(store.write_object(b"the pinned tree", Codec::Raw))
            .expect("the pinned description is stored");
        let rooted = structure.with_description(Some(description));
        let nodes = TreeNodes::from_structure(&rooted).expect("the pinned nodes");
        for (_, bytes) in nodes.encoded() {
            runtime
                .block_on(store.write_tree(&bytes))
                .expect("a pinned node is written");
        }
        let root = nodes.root();
        let written = crate::write::index::write_file_version(
            &index,
            &root,
            &[0; 32],
            0,
            None,
            "alice",
            "the pinned tree",
        )
        .expect("the pinned version is written");
        let version = *written.version.digest();
        let data = MutableData::new(
            Some("alice".to_owned()),
            version,
            "the pinned tree".to_owned(),
        )
        .with_kind(EntryKind::Tree);
        let tree = Tree::open(dir, &dir.join(name)).expect("the tree opens");
        let scope = entry::Scope {
            workspace: &workspace,
            layout: &layout,
            index: &index,
            store: &store,
            runtime: &runtime,
        };
        let located = entry::Located {
            id: Uuid::from_u128(77),
            data: data.clone(),
            position: entry::Position::Entry {
                tree,
                path: path.to_owned(),
            },
        };
        entry::write_back(&scope, &located, &data).expect("the pinned tree is placed");

        for (file, bytes) in files {
            let disk = dir.join(name).join(path).join(file);
            if let Some(parent) = disk.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(disk, bytes).unwrap();
        }
        record_tree(dir, name);
    }

    /// Records a tree at `name` whose version holds a position at `inner/<position>`, with the
    /// position pinning a file version whose content is `bytes`. The work holds the same bytes at
    /// that path.
    #[allow(
        clippy::too_many_lines,
        reason = "one fixture making the position version, the pinned tree and the outer tree"
    )]
    fn record_nested_entry(
        dir: &std::path::Path,
        name: &str,
        inner: &str,
        position: &str,
        bytes: &[u8],
    ) {
        let workspace = Workspace::locate(dir).expect("the Workspace is there");
        let layout = workspace.layout().expect("the Layout opens");
        let store = workspace.storage_set().expect("the store opens");
        let index = VCSIndex::locate(dir).expect("the index is there");
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let content = runtime
            .block_on(store.write_object(bytes, Codec::Raw))
            .expect("the position content is stored");
        let file_version = crate::write::index::write_file_version(
            &index,
            &content,
            &[0; 32],
            0,
            None,
            "alice",
            "nested file",
        )
        .expect("the position version is written");
        let file_data = MutableData::new(
            Some("alice".to_owned()),
            *file_version.version.digest(),
            "nested file".to_owned(),
        );
        let position_record =
            EntryRecord::of(Uuid::from_u128(91), &file_data, content).expect("the position record");
        let inner_structure =
            TreeStructure::build(None, [TreeEntry::entry(position, position_record)])
                .expect("the inner structure");
        let inner_description = runtime
            .block_on(store.write_object(b"the inner tree", Codec::Raw))
            .expect("the inner description is stored");
        let inner_rooted = inner_structure.with_description(Some(inner_description));
        let inner_nodes = TreeNodes::from_structure(&inner_rooted).expect("the inner nodes");
        for (_, encoded) in inner_nodes.encoded() {
            runtime
                .block_on(store.write_tree(&encoded))
                .expect("an inner node is written");
        }
        let inner_root = inner_nodes.root();
        let inner_version = *crate::write::index::write_file_version(
            &index,
            &inner_root,
            &[0; 32],
            0,
            None,
            "alice",
            "the inner tree",
        )
        .expect("the inner version is written")
        .version
        .digest();
        let inner_data = MutableData::new(
            Some("alice".to_owned()),
            inner_version,
            "the inner tree".to_owned(),
        )
        .with_kind(EntryKind::Tree);
        let pinned = EntryRecord::of(Uuid::from_u128(77), &inner_data, inner_root)
            .expect("the pinned record")
            .with_pinned_description(Some(inner_description));
        let outer = TreeStructure::build(None, [TreeEntry::entry(inner, pinned)])
            .expect("the outer structure");
        let outer_nodes = TreeNodes::from_structure(&outer).expect("the outer nodes");
        for (_, encoded) in outer_nodes.encoded() {
            runtime
                .block_on(store.write_tree(&encoded))
                .expect("an outer node is written");
        }
        let outer_root = outer_nodes.root();
        let outer_version = *crate::write::index::write_file_version(
            &index,
            &outer_root,
            &[0; 32],
            0,
            None,
            "alice",
            "the outer tree",
        )
        .expect("the outer version is written")
        .version
        .digest();
        let outer_data = MutableData::new(
            Some("alice".to_owned()),
            outer_version,
            "the outer tree".to_owned(),
        )
        .with_kind(EntryKind::Tree);
        let mut batch = layout.batch();
        batch
            .create_file(
                Uuid::from_u128(88),
                outer_data,
                &LayoutPath::new(name).expect("the tree path"),
            )
            .expect("the tree entry is made");
        batch.commit().expect("the tree entry is recorded");

        let disk = dir.join(name).join(inner).join(position);
        if let Some(parent) = disk.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(disk, bytes).unwrap();
    }
    /// A position inside a pinned tree is read and restored by the entry it is, and a pinned tree
    /// position is restored as a tree of its own.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one setup covering a position inside a pinned tree and the pinned tree itself"
    )]
    fn a_position_inside_a_pinned_tree_is_read_and_put_back() {
        let dir = tree_workspace("entry-nested");
        record_nested_entry(&dir, "tree", "inner", "inside.txt", b"inner one");

        // The pinned tree with its position reads clean before anything is lost.
        {
            let workspace = Workspace::locate(&dir).unwrap();
            let layout = workspace.layout().unwrap();
            let index = VCSIndex::locate(&dir).unwrap();
            let store = workspace.storage_set().unwrap();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
            let status = runtime
                .block_on(tree.status(&layout, &index, &store, IgnoreRuleSet::empty(), false))
                .unwrap();
            assert!(status.staged.is_empty(), "{status:?}");
            assert!(status.unstaged.is_empty(), "{status:?}");
        }

        fs::remove_file(dir.join("tree/inner/inside.txt")).unwrap();
        match settled(
            &dir,
            "tree/inner/inside.txt",
            &Mode::RestoreDelete,
            Options::default(),
        )
        .outcome
        .expect("the nested position is put back")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::RestoredDelete);
                assert_eq!(items[0].what, "tree/inner/inside.txt");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            fs::read(dir.join("tree/inner/inside.txt")).unwrap(),
            b"inner one"
        );

        // A changed file inside the pinned tree is put back from the version the pin records.
        fs::write(dir.join("tree/inner/inside.txt"), b"changed").unwrap();
        assert!(matches!(
            settled(
                &dir,
                "tree/inner/inside.txt",
                &Mode::RestoreModify,
                Options::default(),
            )
            .outcome
            .expect("the nested position is put back"),
            Outcome::TreeFile { staged: false, .. }
        ));
        assert_eq!(
            fs::read(dir.join("tree/inner/inside.txt")).unwrap(),
            b"inner one"
        );

        // The whole pinned directory is a position too: removing it and putting it back restores
        // the tree it pins.
        fs::remove_dir_all(dir.join("tree/inner")).unwrap();
        match settled(&dir, "tree/inner", &Mode::RestoreDelete, Options::default())
            .outcome
            .expect("the pinned tree is put back")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::RestoredDelete);
                assert_eq!(items[0].what, "tree/inner");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            fs::read(dir.join("tree/inner/inside.txt")).unwrap(),
            b"inner one"
        );

        // Taking a position out of the pinned tree makes a version of that tree and updates the
        // outer position's record.
        fs::remove_file(dir.join("tree/inner/inside.txt")).unwrap();
        match settled(
            &dir,
            "tree/inner/inside.txt",
            &Mode::Delete,
            Options::default(),
        )
        .outcome
        .expect("the nested position is confirmed gone")
        {
            Outcome::Paths(items) => assert_eq!(items[0].did, Did::Deleted),
            other => panic!("{other:?}"),
        }
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        let pinned = staged.entry("inner").expect("the pinned tree stays");
        assert_eq!(pinned.kind(), TreeEntryKind::Entry);
        assert!(pinned.record().is_some_and(EntryRecord::is_tree));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A position moves between two trees, from the Layout into a tree, and refuses to land on a
    /// `Uuid` the Layout already names.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario covering the cross-tree and cross-form moves"
    )]
    fn a_position_moves_between_trees_and_across_the_layout() {
        let dir = tree_workspace("entry-move-trees");
        record_tree(&dir, "tree");
        fs::create_dir_all(dir.join("two/.rola-tree")).unwrap();
        fs::write(dir.join("two/a.txt"), b"one").unwrap();
        record_tree(&dir, "two");
        let (id, version) = record_position(&dir, "tree", "pinned.txt", b"pinned");

        fs::rename(dir.join("tree/pinned.txt"), dir.join("two/moved.txt")).unwrap();
        match settled(
            &dir,
            "tree/pinned.txt",
            &Mode::Move("two/moved.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "tree/pinned.txt -> two/moved.txt");
            }
            other => panic!("{other:?}"),
        }
        let source = Tree::open(&dir, &dir.join("tree")).unwrap();
        assert!(
            source
                .staging()
                .structure()
                .unwrap()
                .is_none_or(|staged| staged.entry("pinned.txt").is_none())
        );
        let target = Tree::open(&dir, &dir.join("two")).unwrap();
        let staged = target
            .staging()
            .structure()
            .unwrap()
            .expect("the target stages");
        let moved = staged
            .entry("moved.txt")
            .expect("the target holds the position");
        assert_eq!(moved.record().unwrap().id(), id);
        assert_eq!(moved.record().unwrap().version(), version);

        // The Layout names a file; moving it into the tree takes the Layout entry out.
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("solo.txt"), b"solo").unwrap();
        let solo = track_file(
            &workspace,
            &dir,
            "solo.txt",
            "alice",
            "solo",
            TrackOptions::default(),
        )
        .unwrap();
        fs::rename(dir.join("solo.txt"), dir.join("two/incoming.txt")).unwrap();
        match settled(
            &dir,
            "solo.txt",
            &Mode::Move("two/incoming.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "solo.txt -> two/incoming.txt");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            workspace
                .layout()
                .unwrap()
                .id_of(&LayoutPath::new("solo.txt").unwrap())
                .is_none()
        );
        let staged = target
            .staging()
            .structure()
            .unwrap()
            .expect("the target stages");
        let incoming = staged.entry("incoming.txt").expect("the position arrived");
        assert_eq!(incoming.record().unwrap().id(), solo.id);
        assert_eq!(incoming.record().unwrap().version(), *solo.version.digest());

        // A `Uuid` the Layout already names cannot move out of a tree as a second Layout entry.
        let data = MutableData::new(Some("alice".to_owned()), version, "duplicate".to_owned());
        let layout = workspace.layout().unwrap();
        let mut batch = layout.batch();
        batch
            .create_file(id, data, &LayoutPath::new("elsewhere.txt").unwrap())
            .expect("the duplicate is named");
        batch.commit().expect("the duplicate records");
        fs::rename(dir.join("two/moved.txt"), dir.join("outside.txt")).unwrap();
        match settled(
            &dir,
            "two/moved.txt",
            &Mode::Move("outside.txt".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the run answers")
        {
            Outcome::Refused(Refusal::Move {
                path,
                kind: MoveKind::Tracked,
            }) => {
                assert_eq!(path, "elsewhere.txt");
            }
            other => panic!("{other:?}"),
        }
        let staged = target
            .staging()
            .structure()
            .unwrap()
            .expect("the target stages");
        assert!(staged.entry("moved.txt").is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree target position moved out of a tree becomes a Layout tree with its mark, and a Layout
    /// tree moved into a tree becomes a tree target position without one.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario covering both directions of a tree moving across the Layout"
    )]
    fn a_tree_position_moves_across_the_layout() {
        let dir = tree_workspace("entry-move-tree-target");
        record_tree(&dir, "tree");
        record_pinned_tree(&dir, "tree", "inner", &[("inside.txt", b"inner one")]);
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let inner_id = {
            let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let recorded = runtime
                .block_on(tree.recorded_structure(
                    &layout,
                    &VCSIndex::locate(&dir).unwrap(),
                    &workspace.storage_set().unwrap(),
                ))
                .unwrap();
            recorded
                .entry("inner")
                .and_then(|entry| entry.record())
                .unwrap()
                .id()
        };

        fs::rename(dir.join("tree/inner"), dir.join("outside")).unwrap();
        match settled(
            &dir,
            "tree/inner",
            &Mode::Move("outside".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "tree/inner -> outside");
            }
            other => panic!("{other:?}"),
        }
        let outside = LayoutPath::new("outside").unwrap();
        let layout = workspace.layout().unwrap();
        let id = layout.id_of(&outside).expect("the Layout names the tree");
        assert_eq!(id, inner_id);
        assert_eq!(layout.entry(id).unwrap().kind(), EntryKind::Tree);
        assert!(dir.join("outside/.rola-tree").is_dir());
        assert!(dir.join("outside/inside.txt").is_file());

        // A Layout tree moved into another tree becomes a position pinning it, and its own mark
        // is taken away.
        fs::create_dir_all(dir.join("standalone/.rola-tree")).unwrap();
        fs::write(dir.join("standalone/a.txt"), b"one").unwrap();
        record_tree(&dir, "standalone");
        fs::rename(dir.join("standalone"), dir.join("tree/standalone")).unwrap();
        match settled(
            &dir,
            "standalone",
            &Mode::Move("tree/standalone".to_owned()),
            Options::default(),
        )
        .outcome
        .expect("the move is asserted")
        {
            Outcome::Paths(items) => {
                assert_eq!(items[0].did, Did::Asserted);
                assert_eq!(items[0].what, "standalone -> tree/standalone");
            }
            other => panic!("{other:?}"),
        }
        assert!(
            layout
                .id_of(&LayoutPath::new("standalone").unwrap())
                .is_none()
        );
        assert!(!dir.join("tree/standalone/.rola-tree").exists());
        let tree = Tree::open(&dir, &dir.join("tree")).unwrap();
        let staged = tree
            .staging()
            .structure()
            .unwrap()
            .expect("the tree stages");
        let arrived = staged.entry("standalone").expect("the pinned tree arrived");
        assert_eq!(arrived.kind(), TreeEntryKind::Entry);
        assert!(arrived.record().is_some_and(EntryRecord::is_tree));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A whole-tree restore writes the tree a position pins, and a modified pinned tree is put back
    /// by restoring it as a version of its own.
    #[test]
    fn a_pinned_tree_is_put_back_alone_and_whole() {
        let dir = tree_workspace("entry-pinned-restore");
        record_tree(&dir, "tree");
        record_pinned_tree(&dir, "tree", "inner", &[("inside.txt", b"inner one")]);

        fs::write(dir.join("tree/inner/inside.txt"), b"changed").unwrap();
        assert!(matches!(
            settled(&dir, "tree/inner", &Mode::RestoreModify, Options::default())
                .outcome
                .expect("the pinned tree is put back"),
            Outcome::TreeFile { staged: false, .. }
        ));
        assert_eq!(
            fs::read(dir.join("tree/inner/inside.txt")).unwrap(),
            b"inner one"
        );

        fs::write(dir.join("tree/inner/inside.txt"), b"again").unwrap();
        assert!(matches!(
            settled(&dir, "tree", &Mode::Restore, Options::default())
                .outcome
                .expect("the tree is put back"),
            Outcome::Tree { path } if path == "tree"
        ));
        assert_eq!(
            fs::read(dir.join("tree/inner/inside.txt")).unwrap(),
            b"inner one"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// The effects of a run with the Workspace root taken off, so two directories compare equal.
    fn relative_files(
        files: &[FileEffect],
        root: &std::path::Path,
    ) -> Vec<(String, Option<String>, Option<String>)> {
        files
            .iter()
            .map(|file| {
                let path = std::path::Path::new(&file.path)
                    .strip_prefix(root)
                    .map_or_else(
                        |_| file.path.clone(),
                        |relative| relative.to_string_lossy().replace('\\', "/"),
                    );

                (path, file.before.clone(), file.after.clone())
            })
            .collect()
    }

    /// A cache entry's reading of `path`, without its stamp, for comparing two workspaces.
    fn cached(cache: &Cache, path: &str) -> Option<([u8; 32], Option<[u8; 32]>, u64)> {
        let path = LayoutPath::new(path).ok()?;

        cache
            .get(&path)
            .map(|entry| (entry.digest(), entry.agreed(), entry.size()))
    }

    /// A Workspace with two recorded files, both changed in the work.
    fn two_changed_files(tag: &str) -> (std::path::PathBuf, Workspace) {
        let dir = std::env::temp_dir().join(format!("rola-cov-align-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        for name in ["a.txt", "b.txt"] {
            fs::write(dir.join(name), b"one\n").unwrap();
            track_file(
                &workspace,
                &dir,
                name,
                "alice",
                "first",
                TrackOptions::default(),
            )
            .unwrap();
        }
        fs::write(dir.join("a.txt"), b"a changed\n").unwrap();
        fs::write(dir.join("b.txt"), b"b changed\n").unwrap();

        (dir, workspace)
    }

    /// A directory restore that finds nothing to put back writes neither a journal nor a cache.
    #[test]
    fn an_unchanged_directory_restore_writes_no_journal_and_no_cache() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-unchanged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        for name in ["a.txt", "b.txt"] {
            fs::write(dir.join(name), b"one\n").unwrap();
            track_file(
                &workspace,
                &dir,
                name,
                "alice",
                "first",
                TrackOptions::default(),
            )
            .unwrap();
        }

        let layout = workspace.layout().unwrap();
        let cache_file = cache_path(workspace.get_root(), &layout);
        assert!(cache_file.exists(), "the recordings write the cache");
        fs::remove_file(&cache_file).unwrap();

        let settled = settled(&dir, ".", &Mode::Restore, Options::default());
        match settled.outcome.expect("the run settles") {
            Outcome::Paths(items) => assert!(items.is_empty(), "{items:?}"),
            other => panic!("{other:?}"),
        }
        assert!(settled.files.is_empty(), "{:?}", settled.files);
        assert!(!cache_file.exists(), "an unchanged restore wrote the cache");

        let mut journal = Journal::open(&workspace, "align");
        for file in &settled.files {
            if file.before != file.after {
                journal.record(Effect::File {
                    path: file.path.clone(),
                    before: file.before.clone(),
                    after: file.after.clone(),
                });
            }
        }
        assert_eq!(
            journal.finish().unwrap(),
            None,
            "an unchanged restore wrote a journal"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// Putting two files back one at a time records the same effects and leaves the same cache as
    /// putting the directory back at once.
    #[test]
    fn single_and_directory_restores_record_the_same_files_and_cache() {
        let (single_dir, single_workspace) = two_changed_files("single-restore");
        let mut single_files = Vec::new();
        for name in ["a.txt", "b.txt"] {
            let settled = settled(&single_dir, name, &Mode::RestoreModify, Options::default());
            assert!(matches!(
                settled.outcome.expect("the path is put back"),
                Outcome::Paths(items) if items.len() == 1
            ));
            single_files.extend(settled.files);
        }
        let single_layout = single_workspace.layout().unwrap();
        let single_cache = Cache::read(&cache_path(single_workspace.get_root(), &single_layout));

        let (multi_dir, multi_workspace) = two_changed_files("multi-restore");
        let settled = settled(&multi_dir, ".", &Mode::Restore, Options::default());
        assert!(matches!(
            settled.outcome.expect("the directory is put back"),
            Outcome::Paths(items) if items.len() == 2
        ));
        let multi_files = settled.files;
        let multi_layout = multi_workspace.layout().unwrap();
        let multi_cache = Cache::read(&cache_path(multi_workspace.get_root(), &multi_layout));

        let single = relative_files(&single_files, &normalize(&single_dir));
        let multi = relative_files(&multi_files, &normalize(&multi_dir));
        let names: Vec<&str> = single.iter().map(|(path, ..)| path.as_str()).collect();
        assert_eq!(names, ["a.txt", "b.txt"]);
        assert_eq!(single, multi);

        for name in ["a.txt", "b.txt"] {
            assert_eq!(
                cached(&single_cache, name),
                cached(&multi_cache, name),
                "{name}"
            );
            let entry = single_cache
                .get(&LayoutPath::new(name).unwrap())
                .expect("the restored path is cached");
            assert_eq!(entry.agreed(), Some(entry.digest()), "{name}");
            assert_eq!(fs::read(single_dir.join(name)).unwrap(), b"one\n");
            assert_eq!(fs::read(multi_dir.join(name)).unwrap(), b"one\n");
        }

        let _ = fs::remove_dir_all(&single_dir);
        let _ = fs::remove_dir_all(&multi_dir);
    }

    /// Putting a moved file back records where it came from and where it went, both before and after.
    #[test]
    fn a_move_restore_records_both_ends() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-align-move-effect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one\n").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        let moved_key = key_of_file(dir.join("b.txt")).unwrap().hex();

        let settled = settled(&dir, "a.txt", &Mode::RestoreMove, Options::default());
        assert!(matches!(
            settled.outcome.expect("the move is put back"),
            Outcome::Paths(items) if items.len() == 1 && items[0].did == Did::RestoredMove
        ));
        let restored_key = key_of_file(dir.join("a.txt")).unwrap().hex();
        assert_eq!(restored_key, moved_key);
        assert!(!dir.join("b.txt").exists());
        assert_eq!(
            relative_files(&settled.files, &normalize(&dir)),
            vec![
                ("a.txt".to_owned(), None, Some(restored_key)),
                ("b.txt".to_owned(), Some(moved_key), None),
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// Putting a deleted file back records the file it wrote and the agreement it restored.
    #[test]
    fn a_delete_restore_records_the_file_it_put_back() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-align-delete-effect-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one\n").unwrap();
        track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();
        let key = key_of_file(dir.join("a.txt")).unwrap().hex();
        fs::remove_file(dir.join("a.txt")).unwrap();

        let settled = settled(&dir, "a.txt", &Mode::RestoreDelete, Options::default());
        assert!(matches!(
            settled.outcome.expect("the file is put back"),
            Outcome::Paths(items) if items.len() == 1 && items[0].did == Did::RestoredDelete
        ));
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one\n");
        assert_eq!(
            relative_files(&settled.files, &normalize(&dir)),
            vec![("a.txt".to_owned(), None, Some(key.clone()))]
        );

        let layout = workspace.layout().unwrap();
        let cache = Cache::read(&cache_path(workspace.get_root(), &layout));
        let entry = cache
            .get(&LayoutPath::new("a.txt").unwrap())
            .expect("the restored file is cached");
        assert_eq!(entry.agreed(), Some(entry.digest()));
        assert_eq!(Key::new(entry.digest()).hex(), key);

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cross_tests {
    use super::{
        AlignInput, AlignMode, AlignRequest, Did, Item, Messages, Mode, MoveKind, Outcome, Refusal,
        Settled, WriteAlign, WriteAlignEntry, WriteAlignRefusal, WriteError,
    };
    use crate::write::request::WriteCommon;

    #[test]
    fn every_did_word_is_written() {
        let cases = [
            (Did::Deleted, "deleted"),
            (Did::Moved, "moved"),
            (Did::Broke, "broke"),
            (Did::Asserted, "asserted"),
            (Did::RestoredMove, "restored_move"),
            (Did::RestoredCompletely, "restored_completely"),
            (Did::RestoredModify, "restored_modify"),
            (Did::RestoredDelete, "restored_delete"),
            (Did::RestoredMerge, "restored_merge"),
            (Did::Unmerged, "unmerged"),
        ];

        for (did, word) in cases {
            let entry = WriteAlignEntry::of(&Item {
                did,
                what: "a.txt".to_owned(),
            });

            assert_eq!(entry.did(), word);
            assert_eq!(entry.what(), "a.txt");
        }
    }

    #[test]
    fn every_refusal_word_is_written() {
        let cases = [
            (Refusal::Argument, "argument"),
            (
                Refusal::Ignored {
                    path: "a".to_owned(),
                },
                "ignored",
            ),
            (
                Refusal::NotLost {
                    path: "a".to_owned(),
                },
                "not_lost",
            ),
            (
                Refusal::NotModified {
                    path: "a".to_owned(),
                },
                "not_modified",
            ),
            (
                Refusal::NotStaged {
                    path: "a".to_owned(),
                },
                "not_staged",
            ),
            (
                Refusal::NotRestorable {
                    path: "a".to_owned(),
                },
                "not_restorable",
            ),
            (
                Refusal::RestoreExists {
                    path: "a".to_owned(),
                },
                "restore_exists",
            ),
            (
                Refusal::NoRename {
                    path: "a".to_owned(),
                },
                "no_rename",
            ),
            (
                Refusal::RealMove {
                    from: "a".to_owned(),
                    to: "b".to_owned(),
                },
                "real_move",
            ),
            (
                Refusal::Move {
                    path: "a".to_owned(),
                    kind: MoveKind::Missing,
                },
                "move",
            ),
            (Refusal::TreeUnsupported, "tree_unsupported"),
            (Refusal::LayoutExists, "layout_exists"),
            (Refusal::LayoutMissing, "layout_missing"),
            (
                Refusal::LayoutFailed {
                    cause: "bad".to_owned(),
                },
                "layout_failed",
            ),
            (
                Refusal::Failed {
                    cause: "bad".to_owned(),
                },
                "failed",
            ),
        ];

        for (refusal, word) in cases {
            let crossed = WriteAlignRefusal::of(&refusal);

            assert_eq!(crossed.kind(), word);
        }

        let moved = WriteAlignRefusal::of(&Refusal::RealMove {
            from: "a".to_owned(),
            to: "b".to_owned(),
        });
        assert_eq!(moved.from(), "a");
        assert_eq!(moved.to(), "b");

        for (kind, word) in [
            (MoveKind::Missing, "missing"),
            (MoveKind::NotATree, "not_a_tree"),
            (MoveKind::Tracked, "tracked"),
        ] {
            let crossed = WriteAlignRefusal::of(&Refusal::Move {
                path: "a".to_owned(),
                kind,
            });
            assert_eq!(crossed.path(), "a");
            assert_eq!(crossed.move_kind(), word);
        }

        let failed = WriteAlignRefusal::of(&Refusal::Failed {
            cause: "bad".to_owned(),
        });
        assert_eq!(failed.cause(), "bad");
    }

    #[test]
    fn every_align_mode_becomes_the_mode_it_runs() {
        let cases = [
            (AlignMode::Delete, Mode::Delete),
            (AlignMode::Rename, Mode::Rename),
            (AlignMode::Break, Mode::Break),
            (
                AlignMode::MoveTo {
                    path: "a".to_owned(),
                },
                Mode::Move("a".to_owned()),
            ),
            (AlignMode::RestoreMove, Mode::RestoreMove),
            (AlignMode::RestoreModify, Mode::RestoreModify),
            (AlignMode::RestoreStaged, Mode::RestoreStaged),
            (AlignMode::RestoreDelete, Mode::RestoreDelete),
            (AlignMode::Restore, Mode::Restore),
        ];

        for (mode, expected) in cases {
            assert_eq!(Mode::from(&mode), expected);
        }
    }

    #[test]
    fn a_request_input_becomes_the_request() {
        let input = AlignInput {
            common: WriteCommon::default(),
            path: "a.txt".to_owned(),
            mode: AlignMode::Delete,
            completely: true,
            include_ignored: true,
        };

        let request = AlignRequest::from(input);

        assert_eq!(request.path, "a.txt");
        assert_eq!(request.mode, AlignMode::Delete);
        assert!(request.completely);
        assert!(request.include_ignored);
    }

    #[test]
    fn every_outcome_shape_crosses() {
        let paths = WriteAlign::of(&Outcome::Paths(vec![Item {
            did: Did::Moved,
            what: "a.txt".to_owned(),
        }]));
        assert_eq!(paths.kind(), "paths");
        assert_eq!(paths.paths_count(), 1);
        assert!(paths.paths_at(1).is_none());
        assert_eq!(paths.path(), "");
        assert!(!paths.staged());
        assert!(paths.refusal().is_none());

        let tree = WriteAlign::of(&Outcome::Tree {
            path: "renders".to_owned(),
        });
        assert_eq!(tree.kind(), "tree");
        assert_eq!(tree.path(), "renders");
        assert!(!tree.staged());

        let file = WriteAlign::of(&Outcome::TreeFile {
            path: "renders/a.psd".to_owned(),
            staged: true,
        });
        assert_eq!(file.kind(), "tree_file");
        assert_eq!(file.path(), "renders/a.psd");
        assert!(file.staged());
    }

    #[test]
    fn a_settled_run_keeps_its_outcome_and_what_it_took() {
        let settled = Settled::of(Ok(Outcome::Tree {
            path: "renders".to_owned(),
        }));
        assert!(settled.outcome.is_ok());
        assert_eq!(settled.took, Vec::new());

        let failed = Settled::of(Err(WriteError::NoIndex));
        assert!(failed.outcome.is_err());
    }

    #[test]
    fn messages_start_empty() {
        let messages = Messages::default();

        assert_eq!(messages.not_recorded, "the tree records no version yet");
        assert_eq!(
            messages.unsupported,
            "the tree holds a path this build cannot write back"
        );
    }
}
