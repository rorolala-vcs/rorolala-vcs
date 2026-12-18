//! Writing a tree's description, which is the note the next version carries.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rorolala_ignore::IgnoreRuleSet;
use rorolala_storage::{Batch, Blake3Hash, Key, Lockable as _, RorolalaStorage, StorageSet};
use rorolala_tree::{
    EntryKind, Positions, Staging, Tree, TreeEntry, TreeRules, TreeStructure, conflict_copy,
};
use rorolala_utils_constants::WORKSPACE_IGNORE_RULES_DIR;
use rorolala_utils_lazyffi::{StrSpan, lazyffi};
use rorolala_utils_location::Locate as _;
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use uuid::Uuid;

use crate::write::{Cancellation, WriteError};

/// Writes the description of the next version of the tree at `target`.
///
/// An empty description clears it. The text is the caller's; this only puts it where the next
/// version reads it.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when no tree holds `target`, when its staging store cannot be made,
/// or when the description cannot be written.
pub fn write_description(
    workspace: &Workspace,
    target: &Path,
    text: &str,
) -> Result<usize, WriteError> {
    let tree = Tree::locate(workspace.get_root(), target).map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    let staging = Staging::new(tree.root());
    staging.ensure_store().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    staging
        .write_description(Some(text))
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

    Ok(text.len())
}

/// Writes the description of the tree a directory is in.
///
/// # FFI
///
/// A `RolaWriteTreeDescription *` the caller releases with `free_rola_write_tree_description`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `target` is the tree's
/// path, relative to `directory`, and empty for the directory itself.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and
/// [`WriteError::Tree`] when the tree or its staging store cannot be written.
#[lazyffi(export = rola_write_tree_description)]
pub fn write_description_at(
    directory: &Path,
    target: &str,
    text: &str,
) -> Result<WriteTreeDescription, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let target = if target.is_empty() {
        directory.to_path_buf()
    } else {
        let target = Path::new(target);
        if target.is_absolute() {
            target.to_path_buf()
        } else {
            directory.join(target)
        }
    };
    let bytes = write_description(&workspace, &target, text)?;

    Ok(WriteTreeDescription {
        bytes: u64::try_from(bytes).unwrap_or(u64::MAX),
    })
}

/// How many bytes the description a tree now waits to carry is.
///
/// # FFI
///
/// A `RolaWriteTreeDescription *` the caller releases with `free_rola_write_tree_description`.
/// `_bytes` is how many bytes the description is.
#[lazyffi(export = RolaWriteTreeDescription)]
#[derive(Debug, Clone, Copy, Default)]
pub struct WriteTreeDescription {
    /// How many bytes the description is.
    bytes: u64,
}

#[lazyffi(export = rola_)]
impl WriteTreeDescription {
    /// How many bytes the description is.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// What happened to one path when work was staged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddChangeKind {
    /// The path was not staged before.
    Added,
    /// The path was staged, and what it holds changed.
    Updated,
    /// The path is no longer in the work under a staged scope.
    Deleted,
}

/// One path a staging changed.
#[derive(Debug, Clone)]
pub struct AddChange {
    /// The path, as the tree writes it.
    pub path: String,
    /// What happened to it.
    pub kind: AddChangeKind,
}

/// One position a staging left as it stood.
///
/// A position is a `Uuid` standing inside a tree, and staging changed work there as a plain file
/// or directory would detach it from the `Uuid` it follows. [`stage_paths_with`] skips it unless
/// the run forces the detach, and names it here.
#[derive(Debug, Clone)]
pub struct SkippedPosition {
    /// The path the position stands at, as the tree writes it.
    pub path: String,
    /// The `Uuid` the position follows.
    pub id: Uuid,
    /// The version the position pins.
    pub version: Blake3Hash,
}

/// What staging work into a tree came to.
#[derive(Debug, Clone, Default)]
pub struct StageOutcome {
    /// One change per path the staging touched, in the order the tree writes them.
    pub changes: Vec<AddChange>,
    /// The positions left as they stood because the work there changed, in path order.
    pub skipped: Vec<SkippedPosition>,
}

/// Stages the work under `paths` into the tree at `target`.
///
/// A path whose work changed at an entry position is skipped and named in
/// [`StageOutcome::skipped`], and the position stays as it was: staging the work as a plain file or
/// directory would detach it from the `Uuid` it follows. [`stage_paths_with`] with `force` stages
/// it anyway and detaches the position.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when a path is outside the tree or names nothing, and
/// [`WriteError::Tree`] when the staging area or the store cannot be read or written.
pub fn stage_paths(
    workspace: &Workspace,
    cwd: &Path,
    target: &str,
    paths: &[String],
    include_ignored: bool,
) -> Result<Vec<AddChange>, WriteError> {
    Ok(stage_paths_with(workspace, cwd, target, paths, include_ignored, false)?.changes)
}

/// Stages the work under `paths` into the tree at `target`, naming the positions it skipped.
///
/// `force` stages a changed position as the plain file or directory the work now holds, detaching
/// it from the position it was. Without it such a path is left alone and named in
/// [`StageOutcome::skipped`].
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when a path is outside the tree or names nothing, and
/// [`WriteError::Tree`] when the staging area or the store cannot be read or written.
pub fn stage_paths_with(
    workspace: &Workspace,
    cwd: &Path,
    target: &str,
    paths: &[String],
    include_ignored: bool,
    force: bool,
) -> Result<StageOutcome, WriteError> {
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
    let set = workspace.storage_set()?;
    let index = VCSIndex::locate(cwd).ok_or(WriteError::NoIndex)?;
    let at = if target.is_empty() {
        cwd.to_path_buf()
    } else {
        let target = Path::new(target);
        if target.is_absolute() {
            target.to_path_buf()
        } else {
            cwd.join(target)
        }
    };
    let tree = Tree::locate(workspace.get_root(), &at).map_err(|error| match error {
        rorolala_tree::TreeError::NotATree(_) => WriteError::NotATree {
            path: at.display().to_string(),
        },
        other => WriteError::Tree {
            reason: other.to_string(),
        },
    })?;

    stage(
        &tree,
        &layout,
        &set,
        &index,
        cwd,
        paths,
        include_ignored,
        force,
    )
}

/// Stages the paths, and answers what the staged structure changed and what it skipped.
// The staging run is one sequence under one lock: it reads the base, scans the work, stages the
// named paths and writes the scan cache beside the newly staged structure.
#[allow(
    clippy::too_many_lines,
    reason = "one locked staging run reads the base, scans the work and writes the staged structure and its scan cache in one order"
)]
#[allow(
    clippy::too_many_arguments,
    reason = "one staging run reads the tree, the Layout, the store, the index and the caller's paths and flags together"
)]
fn stage(
    tree: &Tree,
    layout: &rorolala_layout::Layout,
    store: &StorageSet,
    index: &VCSIndex,
    cwd: &Path,
    paths: &[String],
    include_ignored: bool,
    force: bool,
) -> Result<StageOutcome, WriteError> {
    let staging = tree.staging();
    let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    let _guard = runtime
        .block_on(staging.lock())
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
    let staging_store = staging.ensure_store().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    let mut staging_batch = runtime.block_on(staging_store.begin_batch());

    let recorded = runtime
        .block_on(tree.recorded_structure(layout, index, store))
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
    let base = match staging.structure() {
        Ok(Some(staged)) => staged,
        Ok(None) => recorded.clone(),
        Err(error) => {
            return Err(WriteError::Tree {
                reason: error.to_string(),
            });
        }
    };

    let rules = if include_ignored {
        TreeRules::empty(IgnoreRuleSet::empty())
    } else {
        let rules = IgnoreRuleSet::load(&tree.root().join(WORKSPACE_IGNORE_RULES_DIR), tree.root())
            .unwrap_or_else(|_| IgnoreRuleSet::empty());
        TreeRules::workspace(tree.root(), rules)
    };
    let positions = runtime.block_on(rorolala_tree::pinned_positions(store, &base));
    let scanned = tree
        .scan_positions(&positions, &rules, include_ignored)
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

    let mut entries: BTreeMap<String, TreeEntry> = base
        .entries()
        .iter()
        .map(|entry| (entry.path().to_owned(), entry.clone()))
        .collect();
    let before = entries.clone();
    let mut conflicts = staging.conflicts().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    let tree_root = tree.root().to_path_buf();
    let mut skipped = BTreeMap::new();
    let scopes = stage_named(
        &staging,
        &staging_store,
        &mut staging_batch,
        &tree_root,
        &scanned,
        &mut entries,
        &mut conflicts,
        &positions,
        force,
        &mut skipped,
        cwd,
        paths,
        &runtime,
    )?;
    stage_scopes(
        &staging,
        &staging_store,
        &mut staging_batch,
        &tree_root,
        &scanned,
        &mut entries,
        &mut conflicts,
        &scopes,
        &positions,
        force,
        &mut skipped,
        &runtime,
    )?;

    runtime
        .block_on(staging_batch.publish())
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

    let structure = TreeStructure::build(None, entries.values().cloned()).map_err(|error| {
        WriteError::Tree {
            reason: error.to_string(),
        }
    })?;
    staging
        .write_staged(&recorded, &structure)
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
    staging
        .write_conflicts(&conflicts)
        .map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

    // The scan cache is kept only beside the structure this scan staged: writing it after the
    // staging files are down means a run that fails before they are leaves no cache for a later
    // commit to trust, and a run that staged nothing has nothing for the commit to reuse.
    if structure != recorded {
        staging
            .write_scan_cache(&scanned.cache)
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
    }

    Ok(StageOutcome {
        changes: changes(&before, &structure),
        skipped: skipped.into_values().collect(),
    })
}

/// Stages the paths named on the command line, and answers the scopes they opened.
#[allow(
    clippy::too_many_arguments,
    reason = "staging one path needs the staging store, the batch, the scanned structure and the positions the base stands at together"
)]
fn stage_named(
    staging: &Staging,
    staging_store: &RorolalaStorage,
    staging_batch: &mut Batch,
    tree_root: &Path,
    scanned: &rorolala_tree::Scanned,
    entries: &mut BTreeMap<String, TreeEntry>,
    conflicts: &mut Vec<String>,
    positions: &Positions,
    force: bool,
    skipped: &mut BTreeMap<String, SkippedPosition>,
    cwd: &Path,
    paths: &[String],
    runtime: &tokio::runtime::Runtime,
) -> Result<Vec<String>, WriteError> {
    let mut scopes: Vec<String> = Vec::new();

    for given in paths {
        let resolved = if Path::new(given).is_absolute() {
            PathBuf::from(given)
        } else {
            cwd.join(given)
        };
        let Some(relative) = relative_to(tree_root, &resolved) else {
            return Err(WriteError::InvalidPath {
                path: given.clone(),
                reason: "the path is outside the tree".to_owned(),
            });
        };

        if relative.is_empty() {
            scopes.push(String::new());
            continue;
        }

        if let Some(entry) = scanned.structure.entry(&relative).cloned() {
            if !force
                && let Some(guard) =
                    guarded_position(entries, positions, &scanned.structure, &relative)
            {
                skip_position(skipped, guard);
                continue;
            }
            let staged = stage_entry(
                staging,
                staging_store,
                staging_batch,
                tree_root,
                &entry,
                entries.get(&relative),
                runtime,
            )?;
            if entry.kind() == EntryKind::Directory {
                scopes.push(relative);
            } else {
                entries.insert(staged.path().to_owned(), staged);
                resolve_conflict(tree_root, conflicts, &relative);
            }
            continue;
        }

        if entries.contains_key(&relative) {
            if !force
                && let Some(guard) =
                    guarded_position(entries, positions, &scanned.structure, &relative)
            {
                skip_position(skipped, guard);
                continue;
            }
            entries.remove(&relative);
            scopes.push(relative);
            continue;
        }

        return Err(WriteError::InvalidPath {
            path: given.clone(),
            reason: "the tree holds no such path".to_owned(),
        });
    }

    Ok(scopes)
}

/// Brings every staged path under a scope up to what the work holds.
#[allow(
    clippy::too_many_arguments,
    reason = "bringing a scope up to date needs the staging store, the batch, the scanned structure and the positions the base stands at together"
)]
fn stage_scopes(
    staging: &Staging,
    staging_store: &RorolalaStorage,
    staging_batch: &mut Batch,
    tree_root: &Path,
    scanned: &rorolala_tree::Scanned,
    entries: &mut BTreeMap<String, TreeEntry>,
    conflicts: &mut Vec<String>,
    scopes: &[String],
    positions: &Positions,
    force: bool,
    skipped: &mut BTreeMap<String, SkippedPosition>,
    runtime: &tokio::runtime::Runtime,
) -> Result<(), WriteError> {
    if scopes.is_empty() {
        return Ok(());
    }

    for entry in scanned.structure.entries() {
        if scopes.iter().any(|scope| under(scope, entry.path())) {
            if !force
                && let Some(guard) =
                    guarded_position(entries, positions, &scanned.structure, entry.path())
            {
                skip_position(skipped, guard);
                continue;
            }
            let staged = stage_entry(
                staging,
                staging_store,
                staging_batch,
                tree_root,
                entry,
                entries.get(entry.path()),
                runtime,
            )?;
            entries.insert(staged.path().to_owned(), staged);
        }
    }

    let gone: Vec<String> = entries
        .keys()
        .filter(|path| {
            scopes.iter().any(|scope| under(scope, path)) && scanned.structure.entry(path).is_none()
        })
        .cloned()
        .collect();
    for path in &gone {
        if !force
            && let Some(guard) = guarded_position(entries, positions, &scanned.structure, path)
        {
            skip_position(skipped, guard);
            continue;
        }
        entries.remove(path);
        resolve_conflict(tree_root, conflicts, path);
    }

    Ok(())
}

/// The position `entries` holds at `path` or an ancestor that the work no longer matches.
///
/// A position whose work is still what it pins is no guard: the reading collapsed it to the same
/// entry, so staging it is a no-op. Anything else at that path or under it means staging would
/// replace or drop the position, which is what the caller leaves alone unless the run forces it.
fn guarded_position<'a>(
    entries: &'a BTreeMap<String, TreeEntry>,
    positions: &Positions,
    scanned: &TreeStructure,
    path: &str,
) -> Option<&'a TreeEntry> {
    let mut probe = path;
    loop {
        if positions.record(probe).is_some()
            && let Some(entry) = entries.get(probe)
            && entry.record().is_some()
            && scanned.entry(probe) != Some(entry)
        {
            return Some(entry);
        }
        let (parent, _) = probe.rsplit_once('/')?;
        probe = parent;
    }
}

/// Records one guarded position as skipped, once however many paths under it were reached.
fn skip_position(skipped: &mut BTreeMap<String, SkippedPosition>, entry: &TreeEntry) {
    let Some(record) = entry.record() else {
        return;
    };

    skipped
        .entry(entry.path().to_owned())
        .or_insert_with(|| SkippedPosition {
            path: entry.path().to_owned(),
            id: record.id(),
            version: record.version(),
        });
}

/// Hands one scanned entry into the staging store, unless what is already staged is the same work.
fn stage_entry(
    staging: &Staging,
    staging_store: &RorolalaStorage,
    staging_batch: &mut Batch,
    tree_root: &Path,
    entry: &TreeEntry,
    known: Option<&TreeEntry>,
    runtime: &tokio::runtime::Runtime,
) -> Result<TreeEntry, WriteError> {
    if known == Some(entry) {
        return Ok(entry.clone());
    }

    let disk = tree_root.join(entry.path());
    let result = match entry.kind() {
        // A position that was changed in the work is staged as the file the work now holds, which
        // is what detaches it: whoever wanted the position kept it as it was.
        EntryKind::File | EntryKind::Entry => runtime.block_on(staging.stage_file_batch(
            staging_store,
            staging_batch,
            &disk,
            entry.path(),
        )),
        EntryKind::Symlink => staging.stage_symlink(&disk, entry.path()),
        EntryKind::Directory => return Ok(entry.clone()),
    };

    result.map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })
}

/// Removes a path from the conflict list, and the copy a merge left beside it, when it was in it.
fn resolve_conflict(tree_root: &Path, conflicts: &mut Vec<String>, path: &str) {
    if let Some(at) = conflicts.iter().position(|held| held == path) {
        conflicts.remove(at);
        let _ = std::fs::remove_file(tree_root.join(conflict_copy(path)));
    }
}

/// The changes the staging made, from the structure before it to the one after.
fn changes(before: &BTreeMap<String, TreeEntry>, after: &TreeStructure) -> Vec<AddChange> {
    let mut changes = Vec::new();

    for entry in after.entries() {
        match before.get(entry.path()) {
            None => changes.push(AddChange {
                path: entry.path().to_owned(),
                kind: AddChangeKind::Added,
            }),
            Some(was) if was != entry => changes.push(AddChange {
                path: entry.path().to_owned(),
                kind: AddChangeKind::Updated,
            }),
            Some(_) => {}
        }
    }

    for path in before.keys() {
        if after.entry(path).is_none() {
            changes.push(AddChange {
                path: path.clone(),
                kind: AddChangeKind::Deleted,
            });
        }
    }

    changes
}

/// `path` inside `root`, or nothing when it is not.
pub(crate) fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    if relative.as_os_str().is_empty() {
        return Some(String::new());
    }

    relative
        .components()
        .map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

/// Whether `path` is `scope` itself or under it.
fn under(scope: &str, path: &str) -> bool {
    scope.is_empty()
        || path == scope
        || path
            .strip_prefix(scope)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Stages work into the tree a directory is in.
///
/// # FFI
///
/// A `RolaWriteTreeAdd *` the caller releases with `free_rola_write_tree_add`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `paths` is a
/// `RolaStrSpan` of the paths to stage, and `target` is the tree's path, empty for the directory
/// itself. `force` stages a path changed at an entry position as the plain file or directory the
/// work holds, detaching the position; without it such a path is skipped and named in the
/// answer's skipped list.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and the failures
/// [`stage_paths_with`] names.
#[lazyffi(export = rola_write_tree_add)]
pub fn stage_paths_at(
    directory: &Path,
    target: &str,
    paths: StrSpan,
    include_ignored: bool,
    force: bool,
) -> Result<WriteTreeAdd, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let paths = paths.into_vec();
    let tree_root = if target.is_empty() {
        directory.to_path_buf()
    } else {
        let target = Path::new(target);
        if target.is_absolute() {
            target.to_path_buf()
        } else {
            directory.join(target)
        }
    };
    let outcome = stage_paths_with(&workspace, &tree_root, "", &paths, include_ignored, force)?;

    Ok(WriteTreeAdd {
        changes: outcome.changes.iter().map(WriteTreeAddChange::of).collect(),
        skipped: outcome
            .skipped
            .iter()
            .map(WriteTreeAddSkipped::of)
            .collect(),
    })
}

/// What staging work into a tree changed and skipped.
///
/// # FFI
///
/// A `RolaWriteTreeAdd *` the caller releases with `free_rola_write_tree_add`. `_change_count` and
/// `_change_at` answer what changed, each a `RolaWriteTreeAddChange *` released with
/// `free_rola_write_tree_add_change`; `_skipped_count` and `_skipped_at` answer the positions
/// skipped, each a `RolaWriteTreeAddSkipped *` released with `free_rola_write_tree_add_skipped`.
#[lazyffi(export = RolaWriteTreeAdd)]
#[derive(Debug, Clone, Default)]
pub struct WriteTreeAdd {
    /// One change per path the staging touched, in the order the tree writes them.
    changes: Vec<WriteTreeAddChange>,
    /// One position per path the staging skipped, in path order.
    skipped: Vec<WriteTreeAddSkipped>,
}

#[lazyffi(export = rola_)]
impl WriteTreeAdd {
    /// How many paths the staging changed.
    #[must_use]
    pub const fn change_count(&self) -> usize {
        self.changes.len()
    }

    /// One path the staging changed, or null past the end.
    #[must_use]
    pub fn change_at(&self, index: usize) -> Option<WriteTreeAddChange> {
        self.changes.get(index).cloned()
    }

    /// How many positions the staging skipped.
    #[must_use]
    pub const fn skipped_count(&self) -> usize {
        self.skipped.len()
    }

    /// One position the staging skipped, or null past the end.
    #[must_use]
    pub fn skipped_at(&self, index: usize) -> Option<WriteTreeAddSkipped> {
        self.skipped.get(index).cloned()
    }
}

/// One position a staging skipped, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTreeAddSkipped *` the caller releases with `free_rola_write_tree_add_skipped`.
/// `_path`, `_uuid` and `_version` each return a `char *` the caller releases with `free_string`;
/// `_version` is the hex of the version the position pins.
#[lazyffi(export = RolaWriteTreeAddSkipped)]
#[derive(Debug, Clone, Default)]
pub struct WriteTreeAddSkipped {
    /// The path the position stands at, as the tree writes it.
    path: String,
    /// The `Uuid` the position follows.
    uuid: String,
    /// The version the position pins, as hex.
    version: String,
}

impl WriteTreeAddSkipped {
    /// The answer one skipped position is handed over as.
    fn of(skipped: &SkippedPosition) -> Self {
        Self {
            path: skipped.path.clone(),
            uuid: skipped.id.to_string(),
            version: Key::new(skipped.version).hex(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTreeAddSkipped {
    /// The path the position stands at, as the tree writes it.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The `Uuid` the position follows.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.uuid.clone()
    }

    /// The version the position pins, as hex.
    #[must_use]
    pub fn version(&self) -> String {
        self.version.clone()
    }
}

/// One path a staging changed, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTreeAddChange *` the caller releases with `free_rola_write_tree_add_change`.
/// `_path` and `_kind` each return a `char *` the caller releases with `free_string`; `_kind` is
/// `added`, `updated` or `deleted`.
#[lazyffi(export = RolaWriteTreeAddChange)]
#[derive(Debug, Clone, Default)]
pub struct WriteTreeAddChange {
    /// The path, as the tree writes it.
    path: String,
    /// What happened to it.
    kind: String,
}

impl WriteTreeAddChange {
    /// The answer one changed path is handed over as.
    fn of(change: &AddChange) -> Self {
        Self {
            path: change.path.clone(),
            kind: change_word(change.kind).to_owned(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTreeAddChange {
    /// The path, as the tree writes it.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// What happened to it.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }
}

/// The word the C ABI reports one change by.
const fn change_word(kind: AddChangeKind) -> &'static str {
    match kind {
        AddChangeKind::Added => "added",
        AddChangeKind::Updated => "updated",
        AddChangeKind::Deleted => "deleted",
    }
}

/// Writes `target` over the work at `root`, and takes out what `old` recorded and `target` does not.
///
/// What the old structure already held is what the work already holds, so an entry that did not
/// change is neither read nor written again. A run asked to stop leaves the entries it has written
/// and nothing more.
///
/// # Errors
///
/// Returns [`WriteError::Cancelled`] when `cancellation` is set, [`WriteError::Io`] when a
/// directory or a link cannot be made or taken out, and [`WriteError::Storage`] when a stored file
/// cannot be written.
pub(crate) fn put_back(
    runtime: &tokio::runtime::Runtime,
    store: &StorageSet,
    root: &Path,
    target: &TreeStructure,
    old: &TreeStructure,
    skip_unchanged: bool,
    cancellation: &Cancellation,
) -> Result<(), WriteError> {
    fs::create_dir_all(root).map_err(|error| io(root, &error))?;

    for entry in target.entries() {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        // What the old structure already held is what the work already holds: a move of the record
        // that leaves a path as it was does not read it, write it, or make its directory again.
        if skip_unchanged && old.entry(entry.path()) == Some(entry) {
            continue;
        }

        let disk = root.join(entry.path());

        match entry.kind() {
            EntryKind::Directory => {
                fs::create_dir_all(&disk).map_err(|error| io(&disk, &error))?;
            }
            EntryKind::File | EntryKind::Entry => {
                // A position pinning a file puts that file's content where it stands.
                // WORKAROUND: a position pinning a tree puts a tree rather than content, which waits
                // for the transfer and refresh work that writes a pinned tree; it can go once that
                // work lands.
                let Some(storage) = entry.content() else {
                    continue;
                };
                if let Some(parent) = disk.parent() {
                    fs::create_dir_all(parent).map_err(|error| io(parent, &error))?;
                }
                runtime
                    .block_on(store.extract_file(storage, &disk))
                    .map_err(|error| WriteError::Storage {
                        reason: error.to_string(),
                    })?;
            }
            EntryKind::Symlink => {
                let Some(target_path) = entry.target() else {
                    continue;
                };
                if disk.exists() {
                    let _ = fs::remove_file(&disk);
                }
                if let Some(parent) = disk.parent() {
                    fs::create_dir_all(parent).map_err(|error| io(parent, &error))?;
                }
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(target_path, &disk)
                        .map_err(|error| io(&disk, &error))?;
                }
                #[cfg(windows)]
                {
                    std::os::windows::fs::symlink_file(target_path, &disk)
                        .map_err(|error| io(&disk, &error))?;
                }
            }
        }
    }

    for entry in old.entries() {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        if target.entry(entry.path()).is_some() {
            continue;
        }

        let disk = root.join(entry.path());
        match entry.kind() {
            EntryKind::Directory => {
                let _ = fs::remove_dir(&disk);
            }
            // A position pinning a tree leaves a directory, which only goes when it is empty.
            EntryKind::Entry if disk.is_dir() => {
                let _ = fs::remove_dir(&disk);
            }
            EntryKind::File | EntryKind::Symlink | EntryKind::Entry => {
                let _ = fs::remove_file(&disk);
            }
        }
    }

    Ok(())
}

/// The failure a path the work could not be written to is told as.
fn io(path: &Path, error: &std::io::Error) -> WriteError {
    WriteError::Io {
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use rorolala_layout::{EntryKind as LayoutEntryKind, MutableData};
    use rorolala_storage::{Codec, Key, RorolalaStorage, StorageSet};
    use rorolala_tree::{
        EntryKind, EntryRecord, FileMode, Staging, TreeEntry, TreeStructure, conflict_copy,
    };
    use rorolala_utils_lazyffi::StrSpan;
    use rorolala_utils_location::Locate as _;
    use rorolala_workspace::Workspace;
    use uuid::Uuid;

    use super::{
        AddChangeKind, Cancellation, WriteError, put_back, stage_paths, stage_paths_with,
        write_description, write_description_at,
    };

    /// A position record of `id`, pinning `version` and projecting to `projection`.
    fn position(
        id: u128,
        kind: LayoutEntryKind,
        version: [u8; 32],
        projection: Key,
    ) -> EntryRecord {
        let data = MutableData::new(None, version, String::new()).with_kind(kind);

        EntryRecord::of(Uuid::from_u128(id), &data, projection).expect("a position record")
    }

    /// Writes `structure` as the staged structure a staging run reads as its base.
    fn stage_base(tree: &Path, structure: &TreeStructure) {
        Staging::new(tree).write_structure(structure).unwrap();
    }

    #[test]
    fn a_file_is_added_to_the_staged_structure() {
        let dir = std::env::temp_dir().join(format!("rola-write-add-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/one.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        let answer = super::stage_paths_at(
            &dir,
            "tree",
            StrSpan::from(vec!["one.txt".to_owned()]),
            false,
            false,
        )
        .unwrap();
        assert_eq!(answer.change_count(), 1);
        assert_eq!(
            answer.change_at(0).expect("the change is there").path(),
            "one.txt"
        );

        let changes = super::stage_paths(
            &workspace,
            &dir.join("tree"),
            "",
            &["one.txt".to_owned()],
            false,
        )
        .unwrap();

        assert!(changes.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    /// Staging a tree leaves the scan cache a commit reuses instead of walking the tree again.
    #[test]
    fn staging_a_tree_leaves_the_scan_cache_for_its_commit() {
        let dir = std::env::temp_dir().join(format!("rola-write-add-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/one.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");

        stage_paths(&workspace, &tree, "", &["one.txt".to_owned()], false).unwrap();

        let cache = Staging::new(&tree)
            .read_scan_cache()
            .unwrap()
            .expect("a scan cache");
        let path = rorolala_layout::LayoutPath::new("one.txt").unwrap();
        let entry = cache.get(&path).expect("the staged file is cached");
        assert_eq!(
            entry.digest(),
            rorolala_workspace_analyze::fingerprint::digest(b"one")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_description_is_written_into_the_staging_tree() {
        let dir = std::env::temp_dir().join(format!("rola-write-tree-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::create_dir_all(dir.join("tree")).unwrap();
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();

        let bytes = write_description(&workspace, &dir.join("tree"), "first").unwrap();

        assert_eq!(bytes, 5);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A description is written into the tree a directory names, however the target is written.
    #[test]
    fn a_description_is_written_by_relative_and_absolute_targets() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-description-at-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".rola-tree")).unwrap();
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        Workspace::create(&dir).unwrap();

        // The empty target names the directory itself, which is a tree here.
        let here = write_description_at(&dir, "", "today").unwrap();
        assert_eq!(here.bytes(), 5);

        let relative = write_description_at(&dir, "tree", "two").unwrap();
        assert_eq!(relative.bytes(), 3);
        let text = Staging::new(&dir.join("tree"))
            .description()
            .unwrap()
            .unwrap_or_default();
        assert_eq!(text, "two");

        let absolute =
            write_description_at(&dir, &dir.join("tree").display().to_string(), "one").unwrap();
        assert_eq!(absolute.bytes(), 3);

        let outside = std::env::temp_dir().join(format!(
            "rola-cov-tree-description-none-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        let error = write_description_at(&outside, "", "none").unwrap_err();
        assert!(matches!(error, WriteError::NoWorkspace));

        let _ = fs::remove_dir_all(&outside);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A directory is staged through its whole work, and a file removed from under it is staged
    /// as gone.
    #[test]
    fn staging_a_directory_brings_every_file_under_it() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-directory-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::create_dir_all(dir.join("tree/art/sub")).unwrap();
        fs::write(dir.join("tree/art/one.txt"), b"one").unwrap();
        fs::write(dir.join("tree/art/sub/two.txt"), b"two").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");

        let added = stage_paths(&workspace, &tree, "", &["art".to_owned()], false).unwrap();
        assert!(
            added
                .iter()
                .any(|change| change.path == "art/one.txt" && change.kind == AddChangeKind::Added),
            "the file under the directory is staged"
        );

        fs::write(tree.join("art/one.txt"), b"changed").unwrap();
        let updated = stage_paths(&workspace, &tree, "", &["art".to_owned()], false).unwrap();
        assert!(
            updated
                .iter()
                .any(|change| change.path == "art/one.txt" && change.kind == AddChangeKind::Updated),
            "a changed file under the directory is updated"
        );

        fs::remove_file(tree.join("art/sub/two.txt")).unwrap();
        let deleted = stage_paths(&workspace, &tree, "", &["art".to_owned()], false).unwrap();
        assert!(
            deleted
                .iter()
                .any(|change| change.path == "art/sub/two.txt"
                    && change.kind == AddChangeKind::Deleted),
            "a file the work no longer holds is staged as gone"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path outside the tree, a path the tree never held, and a directory that is not a tree are
    /// each refused, rather than staged as something else.
    #[test]
    fn an_unstageable_path_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-refused-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::create_dir_all(dir.join("plain")).unwrap();
        fs::write(dir.join("tree/one.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");

        let outside =
            stage_paths(&workspace, &tree, "", &["../plain".to_owned()], false).unwrap_err();
        assert!(matches!(outside, WriteError::InvalidPath { .. }));

        let absent =
            stage_paths(&workspace, &tree, "", &["absent.txt".to_owned()], false).unwrap_err();
        assert!(matches!(absent, WriteError::InvalidPath { .. }));

        let not_a_tree = stage_paths(&workspace, &tree, "../plain", &[], false).unwrap_err();
        assert!(matches!(not_a_tree, WriteError::NotATree { .. }));

        let _ = fs::remove_dir_all(&dir);
    }

    /// Staging a path a merge left in conflict takes the path and its copy out of the list.
    #[test]
    fn staging_a_path_takes_it_out_of_the_conflicts() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-conflict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/one.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let staging = Staging::new(&tree);
        staging.ensure_store().unwrap();
        staging.write_conflicts(&["one.txt".to_owned()]).unwrap();
        let copy = tree.join(conflict_copy("one.txt"));
        fs::write(&copy, b"theirs").unwrap();

        stage_paths(&workspace, &tree, "", &["one.txt".to_owned()], false).unwrap();

        assert_eq!(staging.conflicts().unwrap().len(), 0);
        assert!(
            !copy.exists(),
            "the copy a merge left is taken away with the conflict"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// Removing a staged path from the work stages its deletion.
    #[test]
    fn a_staged_path_the_work_no_longer_holds_is_staged_as_gone() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-deleted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/one.txt"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");

        stage_paths(&workspace, &tree, "", &["one.txt".to_owned()], false).unwrap();
        fs::remove_file(tree.join("one.txt")).unwrap();
        let staged = stage_paths(&workspace, &tree, "", &["one.txt".to_owned()], false).unwrap();

        assert!(
            staged
                .iter()
                .any(|change| change.path == "one.txt" && change.kind == AddChangeKind::Deleted),
            "the removal is reported as a deletion"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A changed file position is skipped and the staged structure keeps the position it was.
    #[test]
    fn a_changed_file_position_is_skipped_and_kept_as_the_position() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-position-file-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let key = rorolala_storage::key_of_file(tree.join("a.psd")).unwrap();
        let record = position(7, LayoutEntryKind::File, [7; 32], key);
        let base = TreeStructure::build(None, [TreeEntry::entry("a.psd", record.clone())]).unwrap();
        stage_base(&tree, &base);

        fs::write(tree.join("a.psd"), b"two").unwrap();
        let outcome =
            stage_paths_with(&workspace, &tree, "", &["a.psd".to_owned()], false, false).unwrap();

        assert!(outcome.changes.is_empty());
        assert_eq!(outcome.skipped.len(), 1);
        assert_eq!(outcome.skipped[0].path, "a.psd");
        assert_eq!(outcome.skipped[0].id, Uuid::from_u128(7));
        assert_eq!(outcome.skipped[0].version, [7; 32]);

        let staged = Staging::new(&tree)
            .structure()
            .unwrap()
            .expect("a staged structure");
        let entry = staged.entry("a.psd").expect("the position is staged");
        assert_eq!(entry.kind(), EntryKind::Entry);
        assert_eq!(entry.record(), Some(&record));

        let _ = fs::remove_dir_all(&dir);
    }

    /// With `force` a changed file position is staged as the plain file the work holds, detaching
    /// it.
    #[test]
    fn a_forced_changed_file_position_becomes_a_plain_file() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-position-force-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let key = rorolala_storage::key_of_file(tree.join("a.psd")).unwrap();
        let record = position(7, LayoutEntryKind::File, [7; 32], key);
        let base = TreeStructure::build(None, [TreeEntry::entry("a.psd", record)]).unwrap();
        stage_base(&tree, &base);

        fs::write(tree.join("a.psd"), b"two").unwrap();
        let outcome =
            stage_paths_with(&workspace, &tree, "", &["a.psd".to_owned()], false, true).unwrap();

        assert!(outcome.skipped.is_empty());
        assert!(
            outcome
                .changes
                .iter()
                .any(|change| change.path == "a.psd" && change.kind == AddChangeKind::Updated),
            "the changed file is staged"
        );
        let staged = Staging::new(&tree)
            .structure()
            .unwrap()
            .expect("a staged structure");
        let entry = staged.entry("a.psd").expect("the file is staged");
        assert_eq!(entry.kind(), EntryKind::File);
        assert_eq!(entry.record(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A changed tree position directory is skipped and the staged structure keeps the position.
    #[test]
    fn a_changed_tree_position_is_skipped_and_kept_as_the_position() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-position-dir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::create_dir_all(dir.join("tree/pinned")).unwrap();
        fs::write(dir.join("tree/pinned/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let record = position(8, LayoutEntryKind::Tree, [8; 32], Key::new([8; 32]));
        let base =
            TreeStructure::build(None, [TreeEntry::entry("pinned", record.clone())]).unwrap();
        stage_base(&tree, &base);

        fs::write(tree.join("pinned/a.psd"), b"two").unwrap();
        let outcome =
            stage_paths_with(&workspace, &tree, "", &["pinned".to_owned()], false, false).unwrap();

        assert!(outcome.changes.is_empty());
        assert_eq!(outcome.skipped.len(), 1);
        assert_eq!(outcome.skipped[0].path, "pinned");
        let staged = Staging::new(&tree)
            .structure()
            .unwrap()
            .expect("a staged structure");
        assert_eq!(
            staged.entry("pinned").and_then(TreeEntry::record),
            Some(&record)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A lost position under a staged scope is kept, and the rest of the scope is staged.
    #[test]
    fn a_lost_position_under_a_scope_is_kept() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-position-gone-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/pos.psd"), b"pinned").unwrap();
        fs::write(dir.join("tree/other.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let key = rorolala_storage::key_of_file(tree.join("pos.psd")).unwrap();
        let record = position(9, LayoutEntryKind::File, [9; 32], key);
        let base =
            TreeStructure::build(None, [TreeEntry::entry("pos.psd", record.clone())]).unwrap();
        stage_base(&tree, &base);

        fs::remove_file(tree.join("pos.psd")).unwrap();
        fs::write(tree.join("other.psd"), b"two").unwrap();
        let outcome =
            stage_paths_with(&workspace, &tree, "", &[".".to_owned()], false, false).unwrap();

        assert_eq!(outcome.skipped.len(), 1);
        assert_eq!(outcome.skipped[0].path, "pos.psd");
        assert!(
            outcome
                .changes
                .iter()
                .any(|change| change.path == "other.psd" && change.kind == AddChangeKind::Added),
            "the rest of the scope is staged"
        );
        assert!(
            !outcome
                .changes
                .iter()
                .any(|change| change.path == "pos.psd"),
            "the lost position is not reported as deleted"
        );
        let staged = Staging::new(&tree)
            .structure()
            .unwrap()
            .expect("a staged structure");
        assert_eq!(
            staged.entry("pos.psd").and_then(TreeEntry::record),
            Some(&record)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A position whose work is still what it pins is no change and no skipped position.
    #[test]
    fn an_unchanged_position_is_no_change_and_no_skip() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-position-clean-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let tree = dir.join("tree");
        let key = rorolala_storage::key_of_file(tree.join("a.psd")).unwrap();
        let record = position(7, LayoutEntryKind::File, [7; 32], key);
        let base = TreeStructure::build(None, [TreeEntry::entry("a.psd", record)]).unwrap();
        stage_base(&tree, &base);

        let outcome =
            stage_paths_with(&workspace, &tree, "", &["a.psd".to_owned()], false, false).unwrap();

        assert!(outcome.changes.is_empty());
        assert!(outcome.skipped.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    /// The C ABI answers the skipped positions and stages them as files only when forced.
    #[test]
    fn the_staging_answer_names_skipped_positions_and_force_detaches_them() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-position-ffi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let tree = dir.join("tree");
        let key = rorolala_storage::key_of_file(tree.join("a.psd")).unwrap();
        let record = position(7, LayoutEntryKind::File, [7; 32], key);
        let base = TreeStructure::build(None, [TreeEntry::entry("a.psd", record)]).unwrap();
        stage_base(&tree, &base);

        fs::write(tree.join("a.psd"), b"two").unwrap();
        let skipped = super::stage_paths_at(
            &dir,
            "tree",
            StrSpan::from(vec!["a.psd".to_owned()]),
            false,
            false,
        )
        .unwrap();
        assert_eq!(skipped.change_count(), 0);
        assert_eq!(skipped.skipped_count(), 1);
        let one = skipped
            .skipped_at(0)
            .expect("the skipped position is there");
        assert_eq!(one.path(), "a.psd");
        assert_eq!(one.uuid(), Uuid::from_u128(7).to_string());
        assert_eq!(one.version(), Key::new([7; 32]).hex());

        let forced = super::stage_paths_at(
            &dir,
            "tree",
            StrSpan::from(vec!["a.psd".to_owned()]),
            false,
            true,
        )
        .unwrap();
        assert_eq!(forced.change_count(), 1);
        assert_eq!(forced.skipped_count(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    /// Writing a structure back over a work writes what it names and takes away what it dropped.
    #[test]
    fn putting_back_writes_the_target_and_takes_out_what_it_dropped() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-tree-put-back-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = StorageSet::sole(RorolalaStorage::create(dir.join("store")));
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let alpha = runtime
            .block_on(store.write_object(b"alpha", Codec::Raw))
            .unwrap();
        let beta = runtime
            .block_on(store.write_object(b"beta", Codec::Raw))
            .unwrap();
        let root = dir.join("work");

        let target = TreeStructure::build(
            None,
            [
                TreeEntry::directory("art"),
                TreeEntry::file("art/a.txt", FileMode::Regular, alpha),
                TreeEntry::file("b.txt", FileMode::Regular, beta),
            ],
        )
        .unwrap();
        let old = TreeStructure::build(
            None,
            [
                TreeEntry::directory("art"),
                TreeEntry::directory("gone"),
                TreeEntry::file("art/a.txt", FileMode::Regular, beta),
                TreeEntry::file("art/old.txt", FileMode::Regular, alpha),
            ],
        )
        .unwrap();

        run_put_back(&runtime, &store, &root, &target, &old);

        assert_eq!(fs::read(root.join("art/a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"beta");
        assert!(
            !root.join("art/old.txt").exists(),
            "an entry dropped is taken away"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A put-back asked to stop writes nothing, and one whose content is not in the store says so.
    #[test]
    fn a_cancelled_or_unstored_put_back_is_refused() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-tree-put-back-fail-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = StorageSet::sole(RorolalaStorage::create(dir.join("store")));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let root = dir.join("work");
        let target = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.txt",
                FileMode::Regular,
                rorolala_storage::Key::new([9; 32]),
            )],
        )
        .unwrap();

        let cancelled = Cancellation::new();
        cancelled.cancel();
        let error = put_back(
            &runtime,
            &store,
            &root,
            &target,
            &TreeStructure::empty(),
            false,
            &cancelled,
        )
        .unwrap_err();
        assert!(matches!(error, WriteError::Cancelled));

        let error = put_back(
            &runtime,
            &store,
            &root,
            &target,
            &TreeStructure::empty(),
            false,
            &Cancellation::new(),
        )
        .unwrap_err();
        assert!(matches!(error, WriteError::Storage { .. }));

        let _ = fs::remove_dir_all(&dir);
    }

    /// Writes `target` over `root`, with `old` as what was there before.
    fn run_put_back(
        runtime: &tokio::runtime::Runtime,
        store: &StorageSet,
        root: &std::path::Path,
        target: &TreeStructure,
        old: &TreeStructure,
    ) {
        put_back(
            runtime,
            store,
            root,
            target,
            old,
            true,
            &Cancellation::new(),
        )
        .unwrap();
        put_back(
            runtime,
            store,
            root,
            target,
            target,
            true,
            &Cancellation::new(),
        )
        .unwrap();
    }
}
