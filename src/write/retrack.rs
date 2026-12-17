//! Moving a path's record to a version, and its work with it.
//!
//! A Layout names one version for each path, and the content behind a version stays in the index
//! whether or not anything points at it. What a run names after the path is what the path is to
//! record: a version (a step back, a number, or a hash) which moves the entry's pointer, or another
//! entry (a `Uuid`, or a path of the Vault's own Layout) which makes the path record that entry in
//! place of the one it recorded. A fork is the third: a fresh `Uuid` holding what the path records
//! now.
//!
//! Moving the pointer and leaving the file alone would leave the two apart, the file holds what a
//! newer version did and the Layout now names an older one, so the version's content is written back
//! over the file as well and the reading is told the two agree again. `only_index` is the run that
//! wants the record moved and the work left alone.
//!
//! A file with changes that were never recorded, and one a variant is waiting to be joined into, are
//! not states a retrack that writes content may write over: both are refused. `force` is how a run
//! says to go ahead anyway, the changes are discarded and the merge ended with its variant file.
//!
//! A tree is one Layout entry rather than content at a path: what moves back is the whole structure,
//! and what the work holds is put back from it instead of from a content object. A path inside a
//! tree names the tree, since that is the entry the Layout actually has.
//!
//! What a run may write is read before anything is written, so a refused run leaves the Layout, the
//! tree and the merge exactly as they were. The one exception is a run whose store turns out to be
//! short of the content after the Layout was written: it leaves a record naming a version the file
//! does not hold, which a reading reports as a change and a second run puts right.
//!
//! This module also owns the narrower one-file operation the C ABI exports, which reads no remote
//! copy and knows no tree; see [`retrack_file`].

use std::cell::RefCell;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use rorolala_auth::Account;
use rorolala_errors::Failure as _;
use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{EntryKind as LayoutEntryKind, Layout, LayoutPath, MutableData};
use rorolala_protocol::{ActionError, VaultAddress};
use rorolala_storage::{Blake3Hash, Key, Resolved, ShortHash, StorageSet, key_of_file};
use rorolala_utils_constants::{
    VAULT_LAYOUT_NAME, WORKSPACE_IGNORE_RULES_DIR, WORKSPACE_LAYOUT_DIR,
};
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_utils_progress::Progress;
use rorolala_vault::Vault;
use rorolala_vcs::{VCSIndex, VCSIndexObject, VCSWrite as _, Variant, Version};
use rorolala_workspace::{Merging, Pending, Workspace};
use rorolala_workspace_analyze::{Cache, cache_path, entry_of, tree_diff_remembering};
use serde::Deserialize;
use uuid::Uuid;

use crate::daemon::{
    BringRemoteIndexRequest, Chain, action_bring_remote_index_async, action_fetch_layout,
};
use crate::fetch::Sources;
use crate::status::variant_moves;
use crate::tree::{
    Staging, Tree, TreeRules, TreeStructure, compare, conflict_copy, read_storage, read_structure,
    scan,
};
use crate::tree_refs::{self, TreeRef};
use crate::write::checkout::{
    WriteRestore, forget, remember, restore as restore_path, restore_vault,
};
use crate::write::entry::{self, Located, Position, Scope};
use crate::write::layout::{set_version, switch_entry};
use crate::write::progress::{WriteProgress, watching};
use crate::write::request::{Common, WriteCommon};
use crate::write::tree::{put_back, relative_to};
use crate::write::{Cancellation, WriteError};

/// How alike two text files have to be to count as the same file moved.
///
/// It is the same default the reading uses, since what this acts on is what the reading found.
const DEFAULT_ALIKE: f32 = 0.6;

/// What retracking one path wrote.
#[derive(Debug, Clone)]
pub struct Retracked {
    /// The Layout entry the path names.
    pub id: Uuid,
    /// The version the Layout now records.
    pub version: Key,
}

/// What a retrack may do beside moving the version.
///
/// `fork` is the one-file operation's spelling of [`Recording::Fork`]: a workflow run states the
/// same choice in what it named, so it reads the other three and leaves this one to
/// [`retrack_file`].
#[derive(Debug, Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent choice a caller makes about one retrack"
)]
pub struct RetrackOptions {
    /// Give the path a fresh `Uuid` holding what it records now.
    pub fork: bool,
    /// Leave the work on disk alone.
    pub only_index: bool,
    /// Go past changes the record does not name.
    pub force: bool,
    /// Refuse a target off the path's chain.
    pub deny_jump: bool,
}

/// Moves the record of `path` to `target`, or one version back when it is not named.
///
/// `fork` gives the path a fresh `Uuid` holding what it records now, and cannot be given with a
/// target. `only_index` leaves the work on disk alone; otherwise the content of the target version
/// is written back before the Layout names it.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when the path is outside the Workspace or names no entry,
/// [`WriteError::Precondition`] when there is no version to move to, [`WriteError::Index`] when the
/// history cannot be read, and the failures [`restore_path`] names.
pub fn retrack_file(
    workspace: &Workspace,
    cwd: &Path,
    path: &str,
    target: Option<&str>,
    options: RetrackOptions,
) -> Result<Retracked, WriteError> {
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
    let index = VCSIndex::locate(cwd).ok_or(WriteError::NoIndex)?;
    let root = normalize(workspace.get_root());
    let resolved = resolve(cwd, &root, path, "the path is outside the Workspace")?;
    let relative = relative_to(&root, &resolved).ok_or_else(|| WriteError::InvalidPath {
        path: path.to_owned(),
        reason: "the path is outside the Workspace".to_owned(),
    })?;
    let place = RetrackPlace {
        layout: &layout,
        index: &index,
    };

    retrack_in(
        &place,
        &resolved,
        &relative,
        path,
        target,
        options,
        |version| restore_path(workspace, cwd, path, version).map(|_| ()),
        || forget(&layout, &root, &relative),
    )
}

/// Moves the record of `path` in a Vault to `target`, or one version back when it is not named.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when the path is outside the Vault or names no entry,
/// [`WriteError::Precondition`] when there is no version to move to, [`WriteError::Index`] when the
/// history cannot be read, and the failures [`restore_vault`] names.
pub fn retrack_vault_file(
    vault: &Vault,
    cwd: &Path,
    path: &str,
    target: Option<&str>,
    options: RetrackOptions,
) -> Result<Retracked, WriteError> {
    let layout = vault.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
    let index = VCSIndex::locate(cwd).ok_or(WriteError::NoIndex)?;
    let root = normalize(vault.get_root());
    let resolved = resolve(cwd, &root, path, "the path is outside the Vault")?;
    let relative = relative_to(&root, &resolved).ok_or_else(|| WriteError::InvalidPath {
        path: path.to_owned(),
        reason: "the path is outside the Vault".to_owned(),
    })?;
    let place = RetrackPlace {
        layout: &layout,
        index: &index,
    };

    retrack_in(
        &place,
        &resolved,
        &relative,
        path,
        target,
        options,
        |version| restore_vault(vault, cwd, path, version).map(|_| ()),
        || Ok(()),
    )
}

/// The parts a retrack works over.
struct RetrackPlace<'a> {
    layout: &'a Layout,
    index: &'a VCSIndex,
}

/// Moves one path's record, through the scope's own restore and forget.
#[allow(
    clippy::too_many_arguments,
    reason = "the scope's restore and forget are handed in beside the path they work on"
)]
fn retrack_in<F, G>(
    place: &RetrackPlace<'_>,
    resolved: &Path,
    relative: &str,
    path: &str,
    target: Option<&str>,
    options: RetrackOptions,
    restore: F,
    forget: G,
) -> Result<Retracked, WriteError>
where
    F: FnOnce(&str) -> Result<(), WriteError>,
    G: FnOnce() -> Result<(), WriteError>,
{
    let layout = place.layout;
    let index = place.index;
    let layout_path = LayoutPath::new(relative).map_err(|error| WriteError::InvalidPath {
        path: path.to_owned(),
        reason: error.to_string(),
    })?;
    let id = layout
        .id_of(&layout_path)
        .ok_or_else(|| WriteError::InvalidPath {
            path: path.to_owned(),
            reason: "the Layout names no such path".to_owned(),
        })?;
    let entry = layout.entry(id).ok_or_else(|| WriteError::NotFound {
        what: format!("Layout entry {id}"),
    })?;
    let current = Key::new(entry.version());
    let current_version =
        index
            .read_version(&current.to_string())
            .map_err(|error| WriteError::Index {
                reason: format!("{error:?}"),
            })?;
    let current_variant = index
        .read_variant(&Key::new(*current_version.variant()).to_string())
        .map_err(|error| WriteError::Index {
            reason: format!("{error:?}"),
        })?;
    let current_storage = Key::new(*current_variant.storage_hash());
    if options.fork {
        if target.is_some() {
            return Err(WriteError::Precondition {
                what: path.to_owned(),
                reason: "a fork names no target version".to_owned(),
            });
        }
        let data = MutableData::new(
            entry.owner().map(str::to_owned),
            entry.version(),
            entry.description().to_owned(),
        )
        .with_preference(entry.preference().map(str::to_owned));
        let forked = Uuid::new_v4();
        switch_entry(layout, &layout_path, forked, data)?;

        return Ok(Retracked {
            id: forked,
            version: current,
        });
    }
    let named = asked_version(&current_variant, target, path)?;

    index
        .read_version(&named.to_string())
        .map_err(|error| WriteError::Index {
            reason: format!("{error:?}"),
        })?;
    if options.deny_jump && named != current && !is_ancestor(index, &named, &current)? {
        return Err(WriteError::Precondition {
            what: path.to_owned(),
            reason: "the target is not on the path's chain".to_owned(),
        });
    }
    if !options.only_index && !options.force {
        let on_disk = key_of_file(resolved).map_err(|error| WriteError::Storage {
            reason: error.to_string(),
        })?;
        if on_disk.digest() != current_storage.digest() {
            return Err(WriteError::Precondition {
                what: path.to_owned(),
                reason: "dirty".to_owned(),
            });
        }
    }
    if options.only_index {
        set_version(layout, id, *named.digest())?;
        forget()?;
    } else {
        restore(&named.to_string())?;
    }

    Ok(Retracked { id, version: named })
}

/// The resolved path, refused when it is outside the scope.
fn resolve(
    cwd: &Path,
    root: &Path,
    path: &str,
    outside: &str,
) -> Result<std::path::PathBuf, WriteError> {
    let resolved = if Path::new(path).is_absolute() {
        Path::new(path).to_path_buf()
    } else {
        cwd.join(path)
    };
    let resolved = normalize(&resolved);
    if !resolved.starts_with(root) {
        return Err(WriteError::InvalidPath {
            path: path.to_owned(),
            reason: outside.to_owned(),
        });
    }

    Ok(resolved)
}

/// Whether `ancestor` is `target` or is on the chain behind it.
fn is_ancestor(index: &VCSIndex, target: &Key, ancestor: &Key) -> Result<bool, WriteError> {
    let mut at = *target;
    let mut seen = 0_usize;

    loop {
        if at == *ancestor {
            return Ok(true);
        }

        let version = index
            .read_version(&at.to_string())
            .map_err(|error| WriteError::Index {
                reason: format!("{error:?}"),
            })?;
        let variant = index
            .read_variant(&Key::new(*version.variant()).to_string())
            .map_err(|error| WriteError::Index {
                reason: format!("{error:?}"),
            })?;
        let base = *variant.base_version();
        if base == [0; 32] || base == *at.digest() {
            return Ok(false);
        }

        at = Key::new(base);
        seen += 1;
        if seen > 10_000 {
            return Ok(false);
        }
    }
}

/// The version a one-file retrack asked for, or the one behind the one the path records.
fn asked_version(
    current_variant: &Variant,
    target: Option<&str>,
    path: &str,
) -> Result<Key, WriteError> {
    if let Some(text) = target {
        return Key::from_str(text).map_err(|error| WriteError::Precondition {
            what: format!("version `{text}`"),
            reason: error.to_string(),
        });
    }

    let base = current_variant.base_version();
    if *base == [0; 32] {
        return Err(WriteError::Precondition {
            what: path.to_owned(),
            reason: "the version has no earlier one".to_owned(),
        });
    }

    Ok(Key::new(*base))
}

/// Moves the record of a path under a Workspace to a version.
///
/// # FFI
///
/// A `RolaWriteRestore *` the caller releases with `free_rola_write_restore`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. An empty `target` moves one
/// version back, `fork` gives the path a fresh `Uuid`, and `only_index` leaves the work on disk
/// alone. `force` goes past changes the record does not name, and `deny_jump` refuses a target off
/// the path's chain.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and the failures
/// [`retrack_file`] names.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the C ABI spells each retrack flag as its own bool"
)]
#[lazyffi(export = rola_write_retrack_file)]
pub fn retrack_file_at(
    directory: &Path,
    path: &str,
    target: &str,
    fork: bool,
    only_index: bool,
    force: bool,
    deny_jump: bool,
) -> Result<WriteRestore, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let target = (!target.is_empty()).then_some(target);
    let options = RetrackOptions {
        fork,
        only_index,
        force,
        deny_jump,
    };
    let retracked = retrack_file(&workspace, directory, path, target, options)?;

    Ok(WriteRestore::of(retracked.id, &retracked.version))
}

/// Moves the record of a path under a Vault to a version.
///
/// # FFI
///
/// A `RolaWriteRestore *` the caller releases with `free_rola_write_restore`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. An empty `target` moves one
/// version back, `fork` gives the path a fresh `Uuid`, and `only_index` leaves the work on disk
/// alone. `force` goes past changes the record does not name, and `deny_jump` refuses a target off
/// the path's chain.
///
/// # Errors
///
/// Returns [`WriteError::NoVault`] when no Vault holds `directory`, and the failures
/// [`retrack_vault_file`] names.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the C ABI spells each retrack flag as its own bool"
)]
#[lazyffi(export = rola_write_retrack_vault_file)]
pub fn retrack_vault_file_at(
    directory: &Path,
    path: &str,
    target: &str,
    fork: bool,
    only_index: bool,
    force: bool,
    deny_jump: bool,
) -> Result<WriteRestore, WriteError> {
    let vault = Vault::locate(directory).ok_or(WriteError::NoVault)?;
    let target = (!target.is_empty()).then_some(target);
    let options = RetrackOptions {
        fork,
        only_index,
        force,
        deny_jump,
    };
    let retracked = retrack_vault_file(&vault, directory, path, target, options)?;

    Ok(WriteRestore::of(retracked.id, &retracked.version))
}

/// What a path outside the Workspace is refused with, whichever way the run named it.
const OUTSIDE_WORKSPACE: &str = "the path is outside the Workspace";

/// A retrack asked for as one value, so a command line and a C caller fill the same request.
///
/// [`Common`] comes flattened, so the Workspace, the account, the Vault, the offline and force
/// flags, the concurrency and the labels are the fields every write request carries. `record` is
/// what the path is to record, read the way the command reads it: `~N` is N versions back, a number
/// is the version numbered N, a hash is a version, a `Uuid` or a path of the Vault's Layout is
/// another entry, and nothing at all is one version back.
#[derive(Debug, Clone, Deserialize)]
pub struct RetrackRequest {
    /// The fields every write request carries.
    #[serde(flatten)]
    common: Common,
    /// The one file or tree to retrack, as the run wrote it.
    file: String,
    /// What the path is to record, empty when the run names nothing and wants one version back.
    #[serde(default)]
    record: String,
    /// Whether the record moves and the work on disk is left alone.
    #[serde(default)]
    only_index: bool,
    /// Whether a version or an entry off the way to what the path records is refused.
    #[serde(default)]
    deny_jump: bool,
    /// Whether the path is given a fresh `Uuid` holding what it records now.
    #[serde(default)]
    fork: bool,
}

/// A retrack a C caller asks for.
///
/// # FFI
///
/// A `RolaWriteRetrackRequest` the caller fills. Every `const char *` is borrowed for the call and
/// released by the caller, so nothing here is freed when the call returns. `file` is a path in the
/// Workspace, relative to its root or absolute, and an empty `record` moves one version back.
#[lazyffi(export = RolaWriteRetrackRequest, input)]
#[derive(Debug, Clone)]
pub struct RetrackInput {
    /// The fields every write request carries.
    pub common: WriteCommon,
    /// The one file or tree to retrack.
    pub file: String,
    /// What the path is to record, empty for one version back.
    pub record: String,
    /// Whether the record moves and the work on disk is left alone.
    pub only_index: bool,
    /// Whether a version or an entry off the way to what the path records is refused.
    pub deny_jump: bool,
    /// Whether the path is given a fresh `Uuid` holding what it records now.
    pub fork: bool,
}

impl From<RetrackInput> for RetrackRequest {
    fn from(input: RetrackInput) -> Self {
        Self {
            common: input.common.into(),
            file: input.file,
            record: input.record,
            only_index: input.only_index,
            deny_jump: input.deny_jump,
            fork: input.fork,
        }
    }
}

impl RetrackRequest {
    /// Moves what the named path records, and its work with it, under the request's Workspace.
    ///
    /// The resources are resolved in the order the command resolves them, and what the run turns out
    /// not to need is allowed to be missing: a retrack that stays local reads no Vault and no
    /// account, so a Workspace that binds neither still retracks what it holds. The store and the
    /// index are resolved the same way, since a move of the record alone needs neither. A run that
    /// does need one is answered by [`retrack_path`] with the failure that need is.
    ///
    /// `file` is resolved against the Workspace root, relative or absolute, since a C caller has no
    /// process directory of its own to be relative to.
    ///
    /// `progress` is what the exchanges say themselves to, and `cancellation` is checked before the
    /// run touches anything and between its steps.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::NoWorkspace`] or [`WriteError::NoLayout`] when the request names none,
    /// [`WriteError::InvalidPath`] when `file` is outside the Workspace or names no entry,
    /// [`WriteError::Precondition`] when the request's flags disagree, when `record` names no target
    /// the run can use, or when the path may not be written over, [`WriteError::NoIndex`],
    /// [`WriteError::NoStore`], [`WriteError::NoAccount`], [`WriteError::NoTrack`],
    /// [`WriteError::NoVault`] or [`WriteError::Offline`] when the run needs one and it is not here,
    /// [`WriteError::Action`] when an exchange with a Vault fails, [`WriteError::Cancelled`] when
    /// `cancellation` was set, and the Layout, storage, index and tree failures [`retrack_path`]
    /// names.
    pub fn run(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<RetrackOutcome, WriteError> {
        // A fork records what the path holds now under a fresh `Uuid`, so a target beside it names
        // nothing the run could act on.
        if self.fork && !self.record.is_empty() {
            return Err(WriteError::Precondition {
                what: self.file.clone(),
                reason: "a fork names no target".to_owned(),
            });
        }
        // The two say opposite things about the work on disk: one moves the record and leaves the
        // file, the other is what may write over it. A request that gives both says neither.
        if self.only_index && self.common.force {
            return Err(WriteError::Precondition {
                what: self.file.clone(),
                reason: "a run that leaves the work alone cannot also go past changes to it"
                    .to_owned(),
            });
        }

        let workspace = self.common.workspace()?;
        let index = self.common.index(&workspace).ok();
        let layout = self.common.layout(&workspace)?;
        let refs = if own_layout(&layout, &workspace) {
            tree_refs::refs(workspace.get_root()).map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?
        } else {
            Vec::new()
        };
        let recording = if self.fork {
            Recording::Fork
        } else {
            let record = (!self.record.is_empty()).then_some(self.record.as_str());

            recording_of(record, &refs, || version_keys(index.as_ref())).map_err(|refusal| {
                WriteError::Precondition {
                    what: format!("the target `{}`", self.record),
                    reason: refusal.to_string(),
                }
            })?
        };
        let root = normalize(workspace.get_root());
        // A caller has no process directory of its own, so a relative file is read against the
        // Workspace root, which is the only directory the request names.
        let resolved = resolve(&root, &root, &self.file, OUTSIDE_WORKSPACE)?;
        let relative = relative_to(&root, &resolved).ok_or_else(|| WriteError::InvalidPath {
            path: self.file.clone(),
            reason: OUTSIDE_WORKSPACE.to_owned(),
        })?;
        let path = LayoutPath::new(&relative).map_err(|error| WriteError::InvalidPath {
            path: self.file.clone(),
            reason: error.to_string(),
        })?;

        // The Vault the run reaches is the one it named, and the tracked one when it named none. A
        // Vault with no name is left out, since the copy of its Layout would be kept under the empty
        // name, and a Vault the Layout tracks is what that name is for.
        let reached = self
            .common
            .vault(&workspace)
            .ok()
            .filter(|reached| !reached.name.is_empty());
        let tracked = workspace.layout_track().ok().flatten();
        let vault = reached
            .as_ref()
            .map(|reached| reached.name.as_str())
            .or(tracked.as_deref());
        let reach = reached
            .as_ref()
            .map(|reached| (reached.name.clone(), reached.address.clone()));
        // Candidates and the account are read tolerantly: every Vault the Workspace bound is what
        // content may come from, and a run that needs none of them never asks.
        let candidates = self.common.candidates(&workspace).unwrap_or_default();
        let account = self.common.account(&workspace).ok();
        let store = self.common.store(&workspace).ok();
        // Only a tree is read by the ignore rules: the record of a file is not what they govern, and
        // loading them for a path no tree holds is a reading paid for and not used.
        let rules = if tree_above(&layout, &path).is_some() {
            tree_rules(&workspace)
        } else {
            IgnoreRuleSet::empty()
        };
        let messages = RetrackMessages::default();
        let request = Request {
            workspace: &workspace,
            layout: &layout,
            index: index.as_ref(),
            store: store.as_ref(),
            account: account.as_ref(),
            vault,
            reach: reach.as_ref(),
            candidates: &candidates,
            offline: self.common.offline,
            concurrency: self.common.concurrency,
            rules,
            messages: &messages,
        };
        let options = RetrackOptions {
            fork: self.fork,
            only_index: self.only_index,
            force: self.common.force,
            deny_jump: self.deny_jump,
        };

        retrack_path(&request, &path, &recording, options, progress, cancellation)
            .map_err(|refusal| refused(refusal, &self.record))
    }
}

/// The versions the index holds, for reading a short hash into the one it names.
///
/// A missing or unreadable index is an empty list: a short hash names a version only beside the
/// versions that are here, and a run that goes on to need the index is told it is missing by the
/// step that reads it rather than being refused the target it could have read.
fn version_keys(index: Option<&VCSIndex>) -> Vec<Key> {
    let Some(index) = index else {
        return Vec::new();
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return Vec::new();
    };
    let Ok(objects) = runtime.block_on(index.read_objects()) else {
        return Vec::new();
    };

    objects
        .into_iter()
        .filter_map(|(key, object)| object.is_version().then_some(key))
        .collect()
}

/// The rules a tree is read by, which are the Workspace's own.
fn tree_rules(workspace: &Workspace) -> IgnoreRuleSet {
    IgnoreRuleSet::load(
        &workspace.get_root().join(WORKSPACE_IGNORE_RULES_DIR),
        workspace.get_root(),
    )
    .unwrap_or_else(|_| IgnoreRuleSet::empty())
}

/// Whether `layout` is the Workspace's own, whose local names are read and written.
///
/// A Vault's Layout is a read-only copy of what the Vault holds: naming a tree for this Workspace is
/// not something it can hold, so the names take no part in a run that works from one.
fn own_layout(layout: &Layout, workspace: &Workspace) -> bool {
    normalize(layout.dir()) == normalize(&workspace.get_root().join(WORKSPACE_LAYOUT_DIR))
}

/// Points the local names that name `id` at `version`, when the Layout is the Workspace's own.
fn align_refs(run: &Run<'_>, id: Uuid, version: Blake3Hash) -> Result<(), RetrackRefusal> {
    if !own_layout(run.layout, run.workspace) {
        return Ok(());
    }

    tree_refs::update_cached_version(run.workspace.get_root(), id, version).map_err(|error| {
        RetrackRefusal::Failed(WriteError::Tree {
            reason: error.to_string(),
        })
    })?;

    Ok(())
}

/// The failure a refusal the run may not go past is told as.
///
/// The categories are the ones a caller acts on: a resource the run needed and did not have keeps
/// its own [`WriteError`], an exchange keeps [`WriteError::Action`], and what the run refused because
/// of where the path or the target stands is a [`WriteError::Precondition`] or an
/// [`WriteError::InvalidPath`], with the refusal's words as the reason.
fn refused(refusal: RetrackRefusal, record: &str) -> WriteError {
    let target = if record.is_empty() {
        "the version one step back".to_owned()
    } else {
        format!("the target `{record}`")
    };

    match refusal {
        RetrackRefusal::NotRecorded { path } => WriteError::InvalidPath {
            path,
            reason: "the Layout records no entry there".to_owned(),
        },
        RetrackRefusal::Nothing { path } => WriteError::Precondition {
            what: path,
            reason: "the path records no version".to_owned(),
        },
        RetrackRefusal::Modified { path } => WriteError::Precondition {
            what: path,
            reason: "the file has changes never recorded".to_owned(),
        },
        RetrackRefusal::Merging { path, variant } => WriteError::Precondition {
            what: path,
            reason: format!("the variant {variant} is waiting"),
        },
        RetrackRefusal::TreeDirty { path } => WriteError::Precondition {
            what: path,
            reason: "the tree holds work never recorded".to_owned(),
        },
        RetrackRefusal::Jump { path } => WriteError::Precondition {
            what: path,
            reason: "the target is on another chain".to_owned(),
        },
        RetrackRefusal::Target(kind) => WriteError::Precondition {
            what: target,
            reason: kind.to_string(),
        },
        RetrackRefusal::Entry(kind) => WriteError::Precondition {
            what: target,
            reason: kind.to_string(),
        },
        RetrackRefusal::RefNotTree { name } => WriteError::Precondition {
            what: name,
            reason: "the local name points at no tree".to_owned(),
        },
        RetrackRefusal::RefMalformed { name } => WriteError::Precondition {
            what: name,
            reason: "the local name does not read".to_owned(),
        },
        RetrackRefusal::Action(error) => WriteError::Action {
            reason: error.to_string(),
        },
        RetrackRefusal::Failed(error) => error,
    }
}

/// Retracks one path of a Workspace from a request a C caller fills.
///
/// # FFI
///
/// `request` is a `RolaWriteRetrackRequest` the caller fills and keeps; every `const char *` in it
/// is borrowed for the call and released by the caller. A `RolaWriteRetrack *` the caller releases
/// with `free_rola_write_retrack` answers it, or a `RolaWriteError *` the caller releases with
/// `free_rola_write_error`. `_kind` says whether the record that moved belongs to a path or to a
/// tree. `_path` and `_version` name what moved; `_number_present` and `_number` say the version's
/// number in its chain, which a run that does not know it says with a false `_number_present`;
/// `_previous_number_present` and `_previous_number` say the number the path recorded before the
/// move; `_on_chain` says whether the two versions share a chain; `_changed`, `_switched` and
/// `_forked` say what the run did; `_from` and `_to` name the `Uuid`s a
/// run that recorded another entry moved between, empty when it moved between none; and
/// `_took_count` and `_took_at` name each Vault that handed content over and how many objects it
/// brought. A tree answers no number, no change and no `Uuid`, so those fields say nothing for it.
/// `progress` is the handle the caller polls with `rola_progress_next`, and `cancellation` is the
/// flag it sets with `rola_cancellation_cancel`.
///
/// # Errors
///
/// Returns the failures [`RetrackRequest::run`] names.
#[lazyffi(export = rola_write_retrack)]
pub fn retrack_at(
    request: &RetrackInput,
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteRetrack, WriteError> {
    let request: RetrackRequest = request.clone().into();
    let watched = watching(progress);
    let outcome = request.run(&watched, cancellation)?;

    Ok(WriteRetrack::of(&outcome))
}

/// What a retrack came to, as the C ABI hands it over.
///
/// A path's record and a tree's carry different fields, and `kind` says which one moved. A tree
/// answers no number, no change and no `Uuid`, so a caller reads those only when `kind` is `path`.
///
/// # FFI
///
/// A `RolaWriteRetrack *` the caller releases with `free_rola_write_retrack`. `_kind`, `_path`,
/// `_version`, `_from` and `_to` each return a `char *` the caller releases with `free_string`;
/// `_from` and `_to` are empty when the run moved between no two entries; `_number` says nothing
/// unless `_number_present` is true; `_previous_number` says nothing unless
/// `_previous_number_present` is true, and `_on_chain` says whether the two versions share a
/// chain; `_took_count` and `_took_at` answer the Vaults, each a `RolaWriteRetrackTook *` the
/// caller releases with `free_rola_write_retrack_took`.
#[lazyffi(export = RolaWriteRetrack)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is one fact about what the run did, and a caller reads each on its own"
)]
#[derive(Debug, Clone, Default)]
pub struct WriteRetrack {
    /// Whether the record that moved belongs to one path or to a tree.
    kind: String,
    /// Where the entry sits in the Layout.
    path: String,
    /// The version it records now, as hex.
    version: String,
    /// Whether the version's number in its chain is known.
    number_present: bool,
    /// That version's number in its chain, or 0 when it is not known.
    number: u64,
    /// Whether the version the path recorded before the move has a number.
    previous_number_present: bool,
    /// That version's number, or 0 when it is not known.
    previous_number: u64,
    /// Whether the version moved to is on the same chain as the one the path recorded.
    on_chain: bool,
    /// Whether what the path records is not what it recorded before.
    changed: bool,
    /// Whether the version's content was written back over the file.
    switched: bool,
    /// The `Uuid` the path recorded before, empty when the run recorded no entry.
    from: String,
    /// The `Uuid` the path records now, empty when the run recorded no entry.
    to: String,
    /// Whether the run gave the entry a fresh `Uuid`.
    forked: bool,
    /// What each Vault handed over while the run went on.
    took: Vec<WriteRetrackTook>,
}

impl WriteRetrack {
    /// The answer a retrack is handed over as.
    fn of(outcome: &RetrackOutcome) -> Self {
        let took = outcome
            .took
            .iter()
            .map(|(vault, count)| WriteRetrackTook {
                vault: vault.clone(),
                count: u64::try_from(*count).unwrap_or(u64::MAX),
            })
            .collect();

        match &outcome.record {
            Recorded::Path(path) => Self {
                kind: "path".to_owned(),
                path: path.path.clone(),
                version: path.version.clone(),
                number_present: path.number.is_some(),
                number: path.number.unwrap_or_default(),
                previous_number_present: path.previous_number.is_some(),
                previous_number: path.previous_number.unwrap_or_default(),
                on_chain: path.on_chain,
                changed: path.changed,
                switched: path.switched,
                from: path.from.clone().unwrap_or_default(),
                to: path.to.clone().unwrap_or_default(),
                forked: path.forked,
                took,
            },
            Recorded::Tree(tree) => Self {
                kind: "tree".to_owned(),
                path: tree.path.clone(),
                version: tree.version.clone(),
                took,
                ..Self::default()
            },
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteRetrack {
    /// Whether the record that moved belongs to one path or to a tree.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// Where the entry sits in the Layout.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The version it records now, as hex.
    #[must_use]
    pub fn version(&self) -> String {
        self.version.clone()
    }

    /// Whether the version's number in its chain is known.
    #[must_use]
    pub const fn number_present(&self) -> bool {
        self.number_present
    }

    /// That version's number in its chain, or 0 when it is not known.
    #[must_use]
    pub const fn number(&self) -> u64 {
        self.number
    }

    /// Whether the version the path recorded before the move has a number.
    #[must_use]
    pub const fn previous_number_present(&self) -> bool {
        self.previous_number_present
    }

    /// That version's number, or 0 when it is not known.
    #[must_use]
    pub const fn previous_number(&self) -> u64 {
        self.previous_number
    }

    /// Whether the version moved to is on the same chain as the one the path recorded.
    #[must_use]
    pub const fn on_chain(&self) -> bool {
        self.on_chain
    }

    /// Whether what the path records is not what it recorded before.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
    }

    /// Whether the version's content was written back over the file.
    #[must_use]
    pub const fn switched(&self) -> bool {
        self.switched
    }

    /// The `Uuid` the path recorded before, or an empty string when the run recorded no entry.
    #[must_use]
    pub fn from(&self) -> String {
        self.from.clone()
    }

    /// The `Uuid` the path records now, or an empty string when the run recorded no entry.
    #[must_use]
    pub fn to(&self) -> String {
        self.to.clone()
    }

    /// Whether the run gave the entry a fresh `Uuid`.
    #[must_use]
    pub const fn forked(&self) -> bool {
        self.forked
    }

    /// How many Vaults handed content over.
    #[must_use]
    pub const fn took_count(&self) -> usize {
        self.took.len()
    }

    /// One Vault that handed content over, or null past the end.
    #[must_use]
    pub fn took_at(&self, index: usize) -> Option<WriteRetrackTook> {
        self.took.get(index).cloned()
    }
}

/// How many objects one Vault handed over, as a retrack reports it.
///
/// # FFI
///
/// A `RolaWriteRetrackTook *` the caller releases with `free_rola_write_retrack_took`. `_vault`
/// returns a `char *` the caller releases with `free_string`, and `_count` the objects it handed
/// over.
#[lazyffi(export = RolaWriteRetrackTook)]
#[derive(Debug, Clone, Default)]
pub struct WriteRetrackTook {
    /// The Vault's name.
    vault: String,
    /// The objects it handed over.
    count: u64,
}

#[lazyffi(export = rola_)]
impl WriteRetrackTook {
    /// The Vault's name.
    #[must_use]
    pub fn vault(&self) -> String {
        self.vault.clone()
    }

    /// How many objects it handed over.
    #[must_use]
    pub const fn objects(&self) -> u64 {
        self.count
    }
}

/// What a run asked the path to record.
#[derive(Debug, Clone)]
pub enum Recording {
    /// A version the entry is to be at, which moves its pointer.
    Version(VersionTarget),
    /// Another entry the path is to record, in place of the one it recorded.
    Entry(EntryTarget),
    /// A fresh `Uuid`, with what the path records now.
    Fork,
}

/// Where a version target moves the pointer to.
#[derive(Debug, Clone)]
pub enum VersionTarget {
    /// N versions back.
    Steps(u64),
    /// The version numbered N.
    Number(u64),
    /// The version a hash names.
    Hash(Key),
}

/// What an entry target names.
#[derive(Debug, Clone)]
pub enum EntryTarget {
    /// A `Uuid`, which needs no path to name an entry.
    Uuid(Uuid),
    /// A path of the Vault's own Layout.
    Upstream(LayoutPath),
    /// A local name of the Workspace's own.
    Ref(TreeRef),
}

/// The words a run that retracks says a failure in.
///
/// The library does not know the caller's language, so a caller fills these from its own
/// translations. Each carries `{}` where a value goes, filled left to right.
#[derive(Debug, Clone)]
pub struct RetrackMessages {
    /// An object the index holds that is not a version: `{}` is its hash.
    pub not_a_version: String,
    /// An object that is not the variant of its version: `{}` is its hash.
    pub not_a_variant: String,
    /// A hash nothing is stored under: `{}` is the hash.
    pub unstored: String,
    /// A Vault's Layout a fetch did not leave behind: `{}` is the Vault's name.
    pub copy_missing: String,
    /// An entry that is a file where the path is a tree: the first `{}` is the target, the second
    /// the path.
    pub kind_mismatch: String,
    /// A structure a step needed and did not read: `{}` is `target` or `recorded`.
    pub structure_missing: String,
}

impl Default for RetrackMessages {
    fn default() -> Self {
        Self {
            not_a_version: "the object {} is not a version".to_owned(),
            not_a_variant: "the object {} is not the variant of the version".to_owned(),
            unstored: "nothing is stored under the hash {}".to_owned(),
            copy_missing: "the copy of `{}`'s Layout was fetched and is not here".to_owned(),
            kind_mismatch: "`{}` names a file, and `{}` is a tree".to_owned(),
            structure_missing: "the {} structure was not read".to_owned(),
        }
    }
}

/// Fills the placeholders of `template` with `values`, left to right.
fn told(template: impl AsRef<str>, values: &[&str]) -> String {
    let mut said = template.as_ref().to_owned();

    for value in values {
        said = said.replacen("{}", value, 1);
    }

    said
}

/// What a retrack works over: the Workspace, the Layout, the index and the Vaults it may ask.
///
/// Everything that is a choice of the run's own is here rather than read from a configuration,
/// since how a Workspace reaches a Vault and which account it acts as are the caller's to resolve:
/// each of those failures has a category and an exit code of its own that a library cannot speak.
pub struct Request<'a> {
    /// The Workspace being worked in.
    pub workspace: &'a Workspace,
    /// The Layout being worked in.
    pub layout: &'a Layout,
    /// The index the versions are read from.
    pub index: Option<&'a VCSIndex>,
    /// The store the content is read from.
    pub store: Option<&'a StorageSet>,
    /// The account the run acts as, when it has one.
    pub account: Option<&'a Account>,
    /// The Vault the Layout tracks, as the Layout names it.
    pub vault: Option<&'a str>,
    /// Where that Vault answers, when the caller could resolve it.
    pub reach: Option<&'a (String, VaultAddress)>,
    /// Every Vault the run may bring content from, the one it named first.
    pub candidates: &'a [(String, VaultAddress)],
    /// Whether the run may reach a Vault at all.
    pub offline: bool,
    /// How many units of content a transfer carries at a time.
    pub concurrency: usize,
    /// The rules a tree is read by.
    pub rules: IgnoreRuleSet,
    /// The words a failure is said in.
    pub messages: &'a RetrackMessages,
}

/// What a retrack came to.
#[derive(Debug, Clone)]
pub struct RetrackOutcome {
    /// What the path records now.
    pub record: Recorded,
    /// What each Vault handed over while the run went on, in the order they were asked.
    pub took: Vec<(String, usize)>,
}

/// What a retrack moved.
///
/// The `kind` an outcome is written with tells a path's record from a tree's: the two carry
/// different fields, and a caller that acts on one has to know which it was given.
#[derive(Debug, Clone)]
pub enum Recorded {
    /// The record of one path, and its work with it.
    Path(RetrackedPath),
    /// The record of a tree, and its work put back from the version.
    Tree(RetrackedTree),
}

/// What moving a path's record came to.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is one fact about what the run did, and a caller reads each on its own"
)]
#[derive(Debug, Clone)]
pub struct RetrackedPath {
    /// Where the entry sits in the Layout.
    pub path: String,
    /// The version it records now, as hex.
    pub version: String,
    /// That version's number in its chain, when it is known.
    pub number: Option<u64>,
    /// The number of the version the path recorded before the move, when it is known.
    pub previous_number: Option<u64>,
    /// Whether the version moved to is on the same chain as the one the path recorded.
    pub on_chain: bool,
    /// Whether what the path records is not what it recorded before.
    pub changed: bool,
    /// Whether the version's content was written back over the file.
    pub switched: bool,
    /// The `Uuid` the path recorded before, when the run recorded an entry.
    pub from: Option<String>,
    /// The `Uuid` the path records now, when the run recorded an entry.
    pub to: Option<String>,
    /// Whether the run gave the entry a fresh `Uuid` rather than recording another entry's.
    pub forked: bool,
}

/// What moving a tree's record came to.
#[derive(Debug, Clone)]
pub struct RetrackedTree {
    /// The `Uuid` the tree's entry has after the run.
    pub id: Uuid,
    /// The tree as a person knows it.
    pub path: String,
    /// The version it records now, as hex.
    pub version: String,
}

/// Why a retrack did not finish.
#[derive(Debug)]
pub enum RetrackRefusal {
    /// The Layout names nothing at the path, or holds no entry for what it names.
    NotRecorded {
        /// Where the entry was looked for.
        path: String,
    },
    /// The entry records no version, so there is nowhere to go.
    Nothing {
        /// Where the entry sits in the Layout.
        path: String,
    },
    /// The file has changes the Layout does not name.
    Modified {
        /// Where the file sits in the Layout.
        path: String,
    },
    /// A variant is waiting to be joined into the file.
    Merging {
        /// Where the file sits in the Layout.
        path: String,
        /// The variant that is waiting, as hex.
        variant: String,
    },
    /// A tree holds work that was never recorded.
    TreeDirty {
        /// The tree.
        path: String,
    },
    /// The two versions are on different chains, and the run refused the jump.
    Jump {
        /// Where the entry sits in the Layout.
        path: String,
    },
    /// The target names no version the run can move to.
    Target(TargetRefusal),
    /// The target names no entry the run can record.
    Entry(EntryRefusal),
    /// A local name does not point at a tree.
    RefNotTree {
        /// The local name.
        name: String,
    },
    /// A local name cannot be read.
    RefMalformed {
        /// The local name, or the file that does not read.
        name: String,
    },
    /// The exchange with a Vault failed.
    Action(ActionError),
    /// The write stopped: it was cancelled, or a store, an index, a Layout or a step of the run
    /// refused in a way that is no refusal of the run's own.
    Failed(WriteError),
}

impl fmt::Display for RetrackRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRecorded { path } => {
                write!(formatter, "the Layout records no entry at {path}")
            }
            Self::Nothing { path } => write!(formatter, "{path} was never recorded"),
            Self::Modified { path } => write!(formatter, "{path} has changes never recorded"),
            Self::Merging { path, variant } => {
                write!(formatter, "{path} has the variant {variant} waiting")
            }
            Self::TreeDirty { path } => write!(formatter, "{path} holds work never recorded"),
            Self::Jump { path } => write!(formatter, "{path} would jump to another chain"),
            Self::Target(refusal) => write!(formatter, "{refusal}"),
            Self::Entry(refusal) => write!(formatter, "{refusal}"),
            Self::RefNotTree { name } => {
                write!(formatter, "the local ref {name} names a file, not a tree")
            }
            Self::RefMalformed { name } => {
                write!(formatter, "the local ref {name} does not read")
            }
            Self::Action(error) => write!(formatter, "{error}"),
            Self::Failed(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for RetrackRefusal {}

impl From<WriteError> for RetrackRefusal {
    fn from(error: WriteError) -> Self {
        Self::Failed(error)
    }
}

/// The ways a target names no version the run can move to.
#[derive(Debug, Clone)]
pub enum TargetRefusal {
    /// It is no target at all.
    NotATarget,
    /// It is a step count written with a dash, which the command line reads as a flag.
    DashNumber,
    /// It is a step or a number past an end of the chain the entry is the top of.
    OutOfChain {
        /// Where the entry sits in the Layout.
        path: String,
    },
    /// The hash names no version in the index.
    NotAVersion,
    /// The hash names more than one version in the index.
    AmbiguousHash {
        /// The versions it names, as hex.
        candidates: Vec<String>,
    },
    /// The hash names a version that is not on the way back from where the entry is.
    NotAncestor {
        /// Where the entry sits in the Layout.
        path: String,
    },
}

impl fmt::Display for TargetRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotATarget => formatter.write_str("the target is not something a path records"),
            Self::DashNumber => {
                formatter.write_str("a step count written with a dash is read as a flag")
            }
            Self::OutOfChain { path } => {
                write!(formatter, "the target is outside the chain {path} is at")
            }
            Self::NotAVersion => formatter.write_str("the hash names no version"),
            Self::AmbiguousHash { candidates } => {
                write!(formatter, "the hash names {}", candidates.join(", "))
            }
            Self::NotAncestor { path } => {
                write!(formatter, "the target is not on the way back from {path}")
            }
        }
    }
}

/// The ways a target names no entry the run can record.
#[derive(Debug, Clone)]
pub enum EntryRefusal {
    /// The target is a path, and the Layout tracks no Vault.
    NoVaultTracked,
    /// The Vault's Layout names no such path.
    NotUpstream {
        /// The Vault whose Layout names none.
        vault: String,
    },
    /// Neither this Layout nor the copy of the Vault's Layout holds the `Uuid`.
    UnknownUuid {
        /// The `Uuid` nothing holds.
        uuid: String,
    },
    /// The `Uuid` is the one the path records already.
    SameUuid {
        /// The `Uuid` the path records.
        uuid: String,
    },
    /// The `Uuid` is recorded under another path.
    Named {
        /// The `Uuid` another path records.
        uuid: String,
        /// The path that records it.
        path: String,
    },
    /// The entry records no version, so there is nothing to switch to.
    NoVersion {
        /// The `Uuid` whose entry records no version.
        uuid: String,
    },
}

impl fmt::Display for EntryRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVaultTracked => formatter.write_str("the Layout tracks no Vault"),
            Self::NotUpstream { vault } => write!(formatter, "{vault} names no such path"),
            Self::UnknownUuid { uuid } => write!(formatter, "nothing holds {uuid}"),
            Self::SameUuid { uuid } => write!(formatter, "the path records {uuid} already"),
            Self::Named { uuid, path } => write!(formatter, "{uuid} is recorded under {path}"),
            Self::NoVersion { uuid } => write!(formatter, "{uuid} records no version"),
        }
    }
}

/// Moves what a path records to a version, another entry or a fresh `Uuid`, and its work with it.
///
/// A path inside a tree names the tree, since a tree is one Layout entry rather than content at a
/// path. What a run may write is read before anything is written, and every step that reads a long
/// chain or writes many files checks `cancellation` between its steps.
///
/// # Errors
///
/// Returns [`RetrackRefusal`] when the run may not move the record, [`RetrackRefusal::Action`] when an exchange
/// with a Vault fails, and [`WriteError::Cancelled`] inside [`RetrackRefusal::Failed`] when `cancellation`
/// was set.
pub fn retrack_path(
    request: &Request<'_>,
    path: &LayoutPath,
    recording: &Recording,
    options: RetrackOptions,
    progress: &Progress,
    cancellation: &Cancellation,
) -> Result<RetrackOutcome, RetrackRefusal> {
    if cancellation.is_cancelled() {
        return Err(RetrackRefusal::Failed(WriteError::Cancelled));
    }

    // A place a tree records is a version unit of its own, so a path that names one moves that
    // place rather than the tree standing over it. It is read before the tree redirect: a path
    // inside a tree that names no position still names the tree, which is what the Layout has.
    if request.layout.id_of(path).is_none()
        && let (Some(index), Some(store)) = (request.index, request.store)
    {
        let runtime =
            tokio::runtime::Runtime::new().map_err(|error| internal(error.to_string()))?;
        let scope = Scope {
            workspace: request.workspace,
            layout: request.layout,
            index,
            store,
            runtime: &runtime,
        };

        match entry::locate(&scope, path) {
            Ok(Some(located)) if matches!(located.position, Position::Entry { .. }) => {
                let run = Run {
                    workspace: request.workspace,
                    layout: request.layout,
                    index,
                    store: Some(store),
                    account: request.account,
                    vault: request.vault,
                    reach: request.reach,
                    candidates: request.candidates,
                    offline: request.offline,
                    concurrency: request.concurrency,
                    rules: &request.rules,
                    messages: request.messages,
                    runtime: &runtime,
                    progress,
                    cancellation,
                    took: RefCell::new(Vec::new()),
                };

                return retrack_entry(&run, store, &located, path, recording, options);
            }
            Ok(_) => {}
            Err(error) => return Err(RetrackRefusal::Failed(error)),
        }
    }

    // A tree is one Layout entry, so a path inside one names the tree's record: a retrack of a file
    // the tree holds is a retrack of the tree, which is the entry the Layout actually has.
    let path = tree_above(request.layout, path).unwrap_or_else(|| path.clone());
    let named = path.as_str().to_owned();
    let Some(id) = request.layout.id_of(&path) else {
        return Err(RetrackRefusal::NotRecorded { path: named });
    };
    let Some(data) = request.layout.entry(id) else {
        return Err(RetrackRefusal::NotRecorded { path: named });
    };

    // The root version is what an entry is at before anything was recorded for it, so it is no
    // version to go back to: a file the Layout names this way has no record yet.
    if data.version() == [0; 32] {
        return Err(RetrackRefusal::Nothing { path: named });
    }

    let Some(index) = request.index else {
        return Err(RetrackRefusal::Failed(WriteError::NoIndex));
    };
    let runtime = tokio::runtime::Runtime::new().map_err(|error| internal(error.to_string()))?;
    let run = Run {
        workspace: request.workspace,
        layout: request.layout,
        index,
        store: request.store,
        account: request.account,
        vault: request.vault,
        reach: request.reach,
        candidates: request.candidates,
        offline: request.offline,
        concurrency: request.concurrency,
        rules: &request.rules,
        messages: request.messages,
        runtime: &runtime,
        progress,
        cancellation,
        took: RefCell::new(Vec::new()),
    };

    // A tree is one version unit rather than content at a path: what moves back is the whole
    // structure, and what the work holds is put back from it rather than from a content object.
    if data.kind() == LayoutEntryKind::Tree {
        let Some(store) = run.store else {
            return Err(RetrackRefusal::Failed(WriteError::NoStore));
        };

        return retrack_tree(&run, store, &path, id, &data, recording, options);
    }

    match recording {
        Recording::Version(level) => record_version(&run, &path, id, &data, level, options),
        Recording::Entry(entry) => switch_uuid(&run, &path, id, &data, Some(entry), options),
        Recording::Fork => switch_uuid(&run, &path, id, &data, None, options),
    }
}

/// The request as the steps of one run read it, with the runtime, the watching and what has been
/// brought beside it.
struct Run<'a> {
    /// The Workspace being worked in.
    workspace: &'a Workspace,
    /// The Layout being worked in.
    layout: &'a Layout,
    /// The index the versions are read from.
    index: &'a VCSIndex,
    /// The store the content is read from.
    store: Option<&'a StorageSet>,
    /// The account the run acts as, when it has one.
    account: Option<&'a Account>,
    /// The Vault the Layout tracks, as the Layout names it.
    vault: Option<&'a str>,
    /// Where that Vault answers, when the caller could resolve it.
    reach: Option<&'a (String, VaultAddress)>,
    /// Every Vault the run may bring content from, the one it named first.
    candidates: &'a [(String, VaultAddress)],
    /// Whether the run may reach a Vault at all.
    offline: bool,
    /// How many units of content a transfer carries at a time.
    concurrency: usize,
    /// The rules a tree is read by.
    rules: &'a IgnoreRuleSet,
    /// The words a failure is said in.
    messages: &'a RetrackMessages,
    /// The runtime the asynchronous exchanges are waited on.
    runtime: &'a tokio::runtime::Runtime,
    /// What the exchanges say about themselves while they run.
    progress: &'a Progress,
    /// Whether the caller has asked the run to stop.
    cancellation: &'a Cancellation,
    /// What each Vault handed over, gathered for the caller to say once the run is done.
    took: RefCell<Vec<(String, usize)>>,
}

impl Run<'_> {
    /// Takes in what a set of sources brought, so the caller can say it.
    ///
    /// A fetch a run did not make is one it does not report, and what a set of sources did not
    /// bring is left out of what it answers with, so this is nothing when nothing crossed.
    fn absorb(&self, sources: &Sources<'_>) {
        self.took.borrow_mut().extend(sources.took());
    }

    /// What the Vaults handed over, taking it out of the run.
    fn took(&self) -> Vec<(String, usize)> {
        self.took.take()
    }

    /// Whether the caller has asked the run to stop, as the one answer every loop reads.
    fn stopped(&self) -> Result<(), RetrackRefusal> {
        if self.cancellation.is_cancelled() {
            return Err(RetrackRefusal::Failed(WriteError::Cancelled));
        }

        Ok(())
    }
}

/// What a run is to do to the file on disk, once the reading says it may be acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Move the pointer and leave the file alone.
    Pointer,
    /// Write the version's content back over the file, the pointer moving with it.
    Content,
}

/// Moves the version pointer of the entry the path names to the version `level` names.
fn record_version(
    run: &Run<'_>,
    path: &LayoutPath,
    id: Uuid,
    data: &MutableData,
    level: &VersionTarget,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let here = read_version(run, data.version())?;
    let chain = ancestors(run, &here)?;

    // The version the pointer goes to may be one this index never fetched. It is checked here
    // before the target is resolved, so that a hash the Vault holds is a version to go to rather
    // than one this side cannot name, and so that the chain left behind is one that can be read.
    if let VersionTarget::Hash(key) = level {
        match presence(run, *key.digest()) {
            Presence::Version => {}
            Presence::Elsewhere => {
                return Err(RetrackRefusal::Target(TargetRefusal::NotAVersion));
            }
            Presence::Missing => {
                // Nothing the run asked for is here, and an offline run may not go looking for it.
                if run.offline {
                    return Err(RetrackRefusal::Failed(WriteError::Offline));
                }

                bring(run, *key.digest())?;
            }
        }
    }

    let asked = Asked {
        level,
        path: path.as_str(),
        deny_jump: options.deny_jump,
    };
    let (target, number, on_chain) = resolve_target(run, &chain, &asked)?;
    let previous_number = chain
        .len()
        .checked_sub(1)
        .and_then(|top| u64::try_from(top).ok());

    let current = data.version();
    let moved = target != current;

    // What the run is to do to the file is worked out before anything is written, so a run that is
    // refused leaves the Layout, the tree and the merge exactly as they were.
    let mut merging = Merging::read(run.workspace.get_root());
    let pending = merging.at(id).cloned();
    // Retracking moves a version pointer of an entry the Layout names, which the ignore rules have
    // no jurisdiction over, so the reading is taken unfiltered.
    let diff = tree_diff_remembering(
        run.layout,
        run.workspace,
        DEFAULT_ALIKE,
        &IgnoreRuleSet::empty(),
    )
    .map_err(|error| internal(error.to_string()))?;

    let action = match &pending {
        // A variant waiting for the file is a merge that was never recorded, and a pointer moved
        // under it would leave the merge with a file it does not match. `only_index` cannot end one,
        // so it is refused rather than answered with a merge still in progress.
        Some(pending) if options.only_index || !options.force => {
            return Err(RetrackRefusal::Merging {
                path: path.as_str().to_owned(),
                variant: hex(*pending.variant()),
            });
        }
        None if options.only_index => Action::Pointer,
        // Changes the Layout does not name are the run's to discard or to leave alone, and they are
        // not something a retrack may decide by itself.
        None if !options.force && diff.modified.contains(path) => {
            return Err(RetrackRefusal::Modified {
                path: path.as_str().to_owned(),
            });
        }
        _ => Action::Content,
    };

    if moved {
        let owner = data.owner().map(str::to_owned);

        if let Err(error) = run.layout.update_entry(id, data.renewed(owner, target)) {
            return Err(RetrackRefusal::Failed(WriteError::Layout {
                reason: error.to_string(),
            }));
        }
    }

    let switched = match action {
        Action::Pointer => {
            // What the file is to agree with now, which is the content the version moved to holds.
            // One the index does not hold is nothing to read, and the agreement is then taken back.
            let agreed = read_version(run, target)
                .ok()
                .and_then(|version| stored_hash(run, &version).ok());

            disagree(run, path, agreed)?;

            false
        }
        Action::Content => {
            write_version_over(run, path, target)?;

            // Only a forced run reaches here with a merge waiting, and forcing it is what ends it:
            // the variant file is the content that was just replaced, so the record and the file go
            // with it.
            if let Some(pending) = &pending {
                let disk = variant_disk(run, &merging, &diff.untagged, pending);

                end_merge(&mut merging, run.workspace.get_root(), id, disk)?;
            }

            true
        }
    };

    Ok(RetrackOutcome {
        record: Recorded::Path(RetrackedPath {
            path: path.as_str().to_owned(),
            version: hex(target),
            number,
            previous_number,
            on_chain,
            changed: moved,
            switched,
            from: None,
            to: None,
            forked: false,
        }),
        took: run.took(),
    })
}

/// Records another `Uuid` for the path, from a target that names an entry or from a fork.
///
/// What the path records is dropped and the entry it is to record takes its place, in one batch: an
/// entry is its `Uuid`, so the two are one change and not a removal and a creation a reader could
/// meet between. Nothing else is touched, the index, the stores and the working tree know nothing of
/// a Layout's paths, except the file the run writes back or leaves alone.
///
/// What is read is read before anything is written, so a refused run leaves the Layout, the tree and
/// the merge as they were.
#[allow(
    clippy::too_many_lines,
    reason = "the run resolves the entry, the file and the merge in one order, and the fields that say what it did are part of that order"
)]
fn switch_uuid(
    run: &Run<'_>,
    path: &LayoutPath,
    old: Uuid,
    data: &MutableData,
    entry: Option<&EntryTarget>,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let mut merging = Merging::read(run.workspace.get_root());
    let pending = merging.at(old).cloned();

    // A variant waiting for the file is a merge that was never recorded, and an entry recorded under
    // another `Uuid` under it would leave the merge with a file it does not match. `only_index`
    // cannot end one, so only `force` goes past this.
    if let Some(pending) = &pending
        && !options.force
    {
        return Err(RetrackRefusal::Merging {
            path: path.as_str().to_owned(),
            variant: hex(*pending.variant()),
        });
    }

    // What the path is to record, and what that entry holds: a fresh `Uuid` with what the path
    // records now, or the entry the target names.
    let (target, source) = match entry {
        None => (Uuid::new_v4(), data.clone()),
        Some(entry) => {
            let found = recorded_entry(run, entry, old)?;
            if found.data.kind() != data.kind() {
                return Err(RetrackRefusal::Failed(WriteError::Precondition {
                    what: path.as_str().to_owned(),
                    reason: "the target records another kind of thing".to_owned(),
                }));
            }

            (found.id, found.data)
        }
    };

    // The file is left alone unless the versions say otherwise: an entry that records the same
    // version, or one ahead of what the target records, keeps the work on disk as it is. Whether the
    // file may be written at all is what the reading of it says below.
    let action = match entry {
        None => SwitchAction::Keep,
        Some(_) => match switch_action(
            stand_of(run, data, &source)?,
            options.only_index,
            options.deny_jump,
        ) {
            Ok(action) => action,
            Err(SwitchRefusal::NotOnChain) => {
                return Err(RetrackRefusal::Jump {
                    path: path.as_str().to_owned(),
                });
            }
        },
    };

    // What the new entry records: the version the path records now when that is what the file
    // holds, and the version the entry to record holds when the content is switched.
    let version = match action {
        SwitchAction::Keep => data.version(),
        SwitchAction::Pointer | SwitchAction::Content => source.version(),
    };
    let new_data = switched_data(&source, data, version);

    // Whether the file is to be written, and where the variant a merge is waiting for lies, are both
    // read from the tree as it stands before the Layout changes: a tree read after the change has no
    // entry naming the variant's file, so a move of one is not found again.
    let diff = if pending.is_some() || action == SwitchAction::Content {
        Some(
            tree_diff_remembering(
                run.layout,
                run.workspace,
                DEFAULT_ALIKE,
                &IgnoreRuleSet::empty(),
            )
            .map_err(|error| internal(error.to_string()))?,
        )
    } else {
        None
    };
    let pending_disk = match (&pending, &diff) {
        (Some(pending), Some(diff)) => variant_disk(run, &merging, &diff.untagged, pending),
        _ => None,
    };

    // Changes the Layout does not name are the run's to discard or to leave alone: a content switch
    // over them is what `force` is for, and what a run without it is refused for.
    if action == SwitchAction::Content
        && !options.force
        && diff
            .as_ref()
            .is_some_and(|diff| diff.modified.contains(path))
    {
        return Err(RetrackRefusal::Modified {
            path: path.as_str().to_owned(),
        });
    }

    // The Layout is written before the content, so a run whose store is short of it leaves a record
    // naming a version the file does not hold, which a reading reports as a change, and a second
    // retrack puts right.
    if let Err(error) = switch_entry(run.layout, path, target, new_data) {
        return Err(RetrackRefusal::Failed(error));
    }

    let switched = match action {
        SwitchAction::Keep => false,
        SwitchAction::Pointer => {
            // What the file is to agree with now: the content the version it records holds, when
            // that version can be read, and nothing at all when it cannot.
            let agreed = read_version(run, version)
                .ok()
                .and_then(|version| stored_hash(run, &version).ok());

            disagree(run, path, agreed)?;

            false
        }
        SwitchAction::Content => {
            write_version_over(run, path, version)?;

            true
        }
    };

    // Only a forced run reaches here with a merge waiting, and forcing it is what ends it: the merge
    // was never recorded, so its record goes and the variant file it named goes with it.
    if pending.is_some() {
        end_merge(&mut merging, run.workspace.get_root(), old, pending_disk)?;
    }

    let number = read_version(run, version)
        .ok()
        .and_then(|version| run.runtime.block_on(run.index.version_num(&version)).ok());

    Ok(RetrackOutcome {
        record: Recorded::Path(RetrackedPath {
            path: path.as_str().to_owned(),
            version: hex(version),
            number,
            previous_number: None,
            on_chain: false,
            changed: true,
            switched,
            from: Some(old.to_string()),
            to: Some(target.to_string()),
            forked: entry.is_none(),
        }),
        took: run.took(),
    })
}

/// The words a version made under a place says, when a run moves a place held inside a pinned tree.
///
/// A retrack names no message, and a place held inside another version's structure becomes a version
/// of that structure when it moves: the words are the run's own constant rather than an editor's.
const ENTRY_MESSAGE: &str = "retrack entry";

/// One place of a tree, and the record the path holds.
struct EntryRetrack<'a> {
    /// The tree holding the place.
    tree: &'a Tree,
    /// The place, relative to the tree's root.
    at: &'a str,
    /// The path the run named, as the Layout spells paths.
    path: &'a LayoutPath,
    /// The entry the place follows.
    id: Uuid,
    /// What the place records.
    data: &'a MutableData,
}

/// Moves the record a place of a tree holds, and its work with it.
fn retrack_entry(
    run: &Run<'_>,
    store: &StorageSet,
    located: &Located,
    path: &LayoutPath,
    recording: &Recording,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let Position::Entry { tree, path: at } = &located.position else {
        return Err(internal(
            "a path inside a tree was not read as a place of it",
        ));
    };
    let place = EntryRetrack {
        tree,
        at,
        path,
        id: located.id,
        data: &located.data,
    };

    let mut merging = Merging::read(run.workspace.get_root());
    let pending = merging.at(place.id).cloned();
    if let Some(pending) = &pending {
        let refuse = match recording {
            Recording::Fork => !options.force,
            Recording::Version(_) | Recording::Entry(_) => options.only_index || !options.force,
        };
        if refuse {
            return Err(RetrackRefusal::Merging {
                path: place.path.as_str().to_owned(),
                variant: hex(*pending.variant()),
            });
        }
    }

    // Only a forced run with a merge waiting reaches here; the variant file is found before the
    // write, while the tree still names it, and the merge is ended once the write landed.
    let pending_disk = match &pending {
        Some(pending) => {
            let diff = tree_diff_remembering(
                run.layout,
                run.workspace,
                DEFAULT_ALIKE,
                &IgnoreRuleSet::empty(),
            )
            .map_err(|error| internal(error.to_string()))?;
            Some(variant_disk(run, &merging, &diff.untagged, pending))
        }
        None => None,
    };

    let outcome = match recording {
        Recording::Fork => entry_fork(run, store, &place)?,
        Recording::Version(level) => entry_version(run, store, &place, level, options)?,
        Recording::Entry(entry) => entry_switch(run, store, &place, entry, options)?,
    };

    if let Some(disk) = pending_disk {
        end_merge(&mut merging, run.workspace.get_root(), place.id, disk)?;
    }

    Ok(outcome)
}

/// Gives the place a fresh `Uuid`, holding the version it records now.
fn entry_fork(
    run: &Run<'_>,
    store: &StorageSet,
    place: &EntryRetrack<'_>,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let target = Uuid::new_v4();
    write_entry(run, store, place.tree, place.at, target, place.data)?;

    Ok(RetrackOutcome {
        record: Recorded::Path(RetrackedPath {
            path: place.path.as_str().to_owned(),
            version: hex(place.data.version()),
            number: version_number(run, place.data.version()),
            previous_number: None,
            on_chain: false,
            changed: true,
            switched: false,
            from: Some(place.id.to_string()),
            to: Some(target.to_string()),
            forked: true,
        }),
        took: run.took(),
    })
}

/// Moves the version the place pins to the one `level` names, and writes its work back.
#[allow(
    clippy::too_many_lines,
    reason = "the steps are one ordered reading and one ordered writing, which is what it has to say"
)]
fn entry_version(
    run: &Run<'_>,
    store: &StorageSet,
    place: &EntryRetrack<'_>,
    level: &VersionTarget,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let here = read_version(run, place.data.version())?;
    let chain = ancestors(run, &here)?;

    // The version the place is to pin may be one this index never fetched. It is checked before the
    // target is resolved, so a hash the Vault holds is a version to go to rather than one this side
    // cannot name, and so the chain left behind is one that can be read.
    if let VersionTarget::Hash(key) = level {
        match presence(run, *key.digest()) {
            Presence::Version => {}
            Presence::Elsewhere => {
                return Err(RetrackRefusal::Target(TargetRefusal::NotAVersion));
            }
            Presence::Missing => {
                if run.offline {
                    return Err(RetrackRefusal::Failed(WriteError::Offline));
                }

                bring(run, *key.digest())?;
            }
        }
    }

    let (target, number, on_chain) = resolve_target(
        run,
        &chain,
        &Asked {
            level,
            path: place.path.as_str(),
            deny_jump: options.deny_jump,
        },
    )?;
    let previous_number = chain
        .len()
        .checked_sub(1)
        .and_then(|top| u64::try_from(top).ok());

    // What the run is to do to the work is decided before anything is written, so a run that is
    // refused leaves the staging area and the work exactly as they were.
    if !options.only_index && !options.force && entry_dirty(run, store, place)? {
        return Err(RetrackRefusal::Modified {
            path: place.path.as_str().to_owned(),
        });
    }

    // The record keeps the key of the description a tree version names, so the nodes are read here
    // even for a run that leaves the work alone.
    if place.data.kind() == LayoutEntryKind::Tree {
        let _ = structure_here(run, store, target)?;
    }

    let written = place
        .data
        .renewed(place.data.owner().map(str::to_owned), target);
    write_entry(run, store, place.tree, place.at, place.id, &written)?;

    let switched = if options.only_index {
        false
    } else {
        write_entry_work(
            run,
            store,
            place.path,
            place.data.kind(),
            place.data.version(),
            target,
            options.force,
        )?;

        true
    };

    Ok(RetrackOutcome {
        record: Recorded::Path(RetrackedPath {
            path: place.path.as_str().to_owned(),
            version: hex(target),
            number,
            previous_number,
            on_chain,
            changed: target != place.data.version(),
            switched,
            from: None,
            to: None,
            forked: false,
        }),
        took: run.took(),
    })
}

/// Records the entry a target names in place of the one the place holds, and writes its work back.
#[allow(
    clippy::too_many_lines,
    reason = "the steps are one ordered reading and one ordered writing, which is what it has to say"
)]
fn entry_switch(
    run: &Run<'_>,
    store: &StorageSet,
    place: &EntryRetrack<'_>,
    target: &EntryTarget,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let source = entry_source(run, store, target, place.id)?;

    if source.data.kind() != place.data.kind() {
        return Err(RetrackRefusal::Failed(WriteError::Precondition {
            what: place.path.as_str().to_owned(),
            reason: "the target records another kind of thing".to_owned(),
        }));
    }

    let relation = stand_of(run, place.data, &source.data)?;
    let action = match switch_action(relation, options.only_index, options.deny_jump) {
        Ok(action) => action,
        Err(SwitchRefusal::NotOnChain) => {
            return Err(RetrackRefusal::Jump {
                path: place.path.as_str().to_owned(),
            });
        }
    };

    let version = match action {
        SwitchAction::Keep => place.data.version(),
        SwitchAction::Pointer | SwitchAction::Content => source.data.version(),
    };
    let written = switched_data(&source.data, place.data, version).with_kind(place.data.kind());

    if action == SwitchAction::Content && !options.force && entry_dirty(run, store, place)? {
        return Err(RetrackRefusal::Modified {
            path: place.path.as_str().to_owned(),
        });
    }

    if place.data.kind() == LayoutEntryKind::Tree && action != SwitchAction::Keep {
        let _ = structure_here(run, store, version)?;
    }

    write_entry(run, store, place.tree, place.at, source.id, &written)?;

    if action == SwitchAction::Content {
        write_entry_work(
            run,
            store,
            place.path,
            place.data.kind(),
            place.data.version(),
            version,
            options.force,
        )?;
    }

    Ok(RetrackOutcome {
        record: Recorded::Path(RetrackedPath {
            path: place.path.as_str().to_owned(),
            version: hex(version),
            number: version_number(run, version),
            previous_number: None,
            on_chain: false,
            changed: true,
            switched: action == SwitchAction::Content,
            from: Some(place.id.to_string()),
            to: Some(source.id.to_string()),
            forked: false,
        }),
        took: run.took(),
    })
}

/// Writes `data` as the record of the place at `at`, in the staging area that holds it.
fn write_entry(
    run: &Run<'_>,
    store: &StorageSet,
    tree: &Tree,
    at: &str,
    id: Uuid,
    data: &MutableData,
) -> Result<(), RetrackRefusal> {
    let scope = Scope {
        workspace: run.workspace,
        layout: run.layout,
        index: run.index,
        store,
        runtime: run.runtime,
    };

    // A place the tree holds outright is replaced in the tree's own staging area, which needs no
    // account. One held inside a tree the tree pins is another version's structure, and moving it
    // makes a version, which is written as the account the run acts as.
    let creator = if entry::holds(&scope, tree, at).map_err(RetrackRefusal::Failed)? {
        String::new()
    } else {
        run.account
            .ok_or(RetrackRefusal::Failed(WriteError::NoAccount))?
            .name()
    };

    entry::write_position(&scope, tree, at, id, data, &creator, ENTRY_MESSAGE)
        .map_err(RetrackRefusal::Failed)
}

/// Whether the work at the place still holds what the place records.
fn entry_dirty(
    run: &Run<'_>,
    store: &StorageSet,
    place: &EntryRetrack<'_>,
) -> Result<bool, RetrackRefusal> {
    let disk = run.workspace.get_root().join(place.path.to_path_buf());

    match place.data.kind() {
        LayoutEntryKind::File => {
            // A file that is not there is not work of one's own: the target version writes it back,
            // the way a Layout path's missing file is restored rather than treated as modified.
            if !disk.exists() {
                return Ok(false);
            }
            if !disk.is_file() {
                return Ok(true);
            }

            let scope = Scope {
                workspace: run.workspace,
                layout: run.layout,
                index: run.index,
                store,
                runtime: run.runtime,
            };
            let projection = entry::projection_of(&scope, place.data.version())
                .map_err(RetrackRefusal::Failed)?;
            let found = key_of_file(&disk).map_err(|error| {
                RetrackRefusal::Failed(WriteError::Storage {
                    reason: error.to_string(),
                })
            })?;

            Ok(found.digest() != projection.digest())
        }
        LayoutEntryKind::Tree => {
            if !disk.is_dir() {
                return Ok(true);
            }

            let pinned = structure_here(run, store, place.data.version())?;
            let rules = TreeRules::empty(run.rules.clone());
            let scanned = scan(&disk, &rules, &Cache::empty(), &pinned, true)
                .map_err(|error| tree_error(&error))?;

            Ok(scanned.structure.entries() != pinned.entries())
        }
    }
}

/// Writes the work the version `target` names over the path, for the kind of thing it records.
fn write_entry_work(
    run: &Run<'_>,
    store: &StorageSet,
    path: &LayoutPath,
    kind: LayoutEntryKind,
    current: Blake3Hash,
    target: Blake3Hash,
    force: bool,
) -> Result<(), RetrackRefusal> {
    match kind {
        LayoutEntryKind::File => write_entry_file(run, store, path, target),
        LayoutEntryKind::Tree => write_entry_tree(run, store, path, current, target, force),
    }
}

/// Writes the content the file version `version` holds over the path, bringing it when it is not here.
fn write_entry_file(
    run: &Run<'_>,
    store: &StorageSet,
    path: &LayoutPath,
    version: Blake3Hash,
) -> Result<(), RetrackRefusal> {
    let content = content_of(run, version)?;
    let disk = run.workspace.get_root().join(path.to_path_buf());

    if let Some(parent) = disk.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        return Err(internal(error.to_string()));
    }

    if !holds(run, content) {
        let account = run
            .account
            .ok_or(RetrackRefusal::Failed(WriteError::NoAccount))?;
        let sources = sources_of(run, account)?;

        sources.bring(store, &[Key::new(content)]);
        run.absorb(&sources);
    }

    if let Err(error) = run
        .runtime
        .block_on(store.extract_file(&Key::new(content), &disk))
    {
        return Err(RetrackRefusal::Failed(WriteError::Storage {
            reason: error.to_string(),
        }));
    }

    Ok(())
}

/// Writes the tree version `target` over the path, and takes away what `current` held and it does not.
fn write_entry_tree(
    run: &Run<'_>,
    store: &StorageSet,
    path: &LayoutPath,
    current: Blake3Hash,
    target: Blake3Hash,
    force: bool,
) -> Result<(), RetrackRefusal> {
    let wanted = structure_here(run, store, target)?;
    let old = structure_here(run, store, current)?;
    let disk = run.workspace.get_root().join(path.to_path_buf());

    bring_tree_content(run, store, &wanted, &old, !force)?;
    put_back(
        run.runtime,
        store,
        &disk,
        &wanted,
        &old,
        !force,
        run.cancellation,
    )
    .map_err(RetrackRefusal::Failed)
}

/// The number the version has in its chain, when it can be read.
fn version_number(run: &Run<'_>, version: Blake3Hash) -> Option<u64> {
    read_version(run, version)
        .ok()
        .and_then(|version| run.runtime.block_on(run.index.version_num(&version)).ok())
}

/// Reads what the entry a target names is to be recorded as.
///
/// A `Uuid` needs no path and no fetch: one this Layout holds at no path is the entry to record, and
/// the copy of the Vault's Layout is read only when it is here already. A path is read from that
/// copy, fetched first when it is not here, the one step of this that may leave the machine.
fn recorded_entry(
    run: &Run<'_>,
    target: &EntryTarget,
    old: Uuid,
) -> Result<EntryFound, RetrackRefusal> {
    let (id, source) = match target {
        EntryTarget::Ref(tree_ref) => {
            // A local name describes a tree: a file path that named one would record an entry the
            // name does not describe, so it is refused before anything is written.
            return Err(RetrackRefusal::RefNotTree {
                name: tree_ref.name.to_string(),
            });
        }
        EntryTarget::Uuid(id) => {
            // The copy is used when it is here, and never fetched for a `Uuid`: a `Uuid` gives no
            // reason to reach anywhere, and the entry may be one this Layout holds at no path.
            let copy = match run.vault {
                Some(name) => open_copy(run, name)?,
                None => None,
            };
            let source = copy
                .as_ref()
                .and_then(|copy| copy.entry(*id))
                .or_else(|| run.layout.entry(*id));
            let source = match source {
                Some(data) => Some(data),
                None => tree_position_data(run, *id)?,
            };

            (*id, source)
        }
        EntryTarget::Upstream(path) => upstream_target(run, path)?,
    };

    // The entry the path records already is the one case every other check would be told apart
    // from: it is named by a path, this one, so it is refused for being the entry it is.
    if id == old {
        return Err(RetrackRefusal::Entry(EntryRefusal::SameUuid {
            uuid: id.to_string(),
        }));
    }
    if let Some(named) = run.layout.path_of(id) {
        return Err(RetrackRefusal::Entry(EntryRefusal::Named {
            uuid: id.to_string(),
            path: named.as_str().to_owned(),
        }));
    }

    let Some(data) = source else {
        return Err(RetrackRefusal::Entry(EntryRefusal::UnknownUuid {
            uuid: id.to_string(),
        }));
    };

    // The root version is what an entry is at before anything was recorded for it, so an entry that
    // records it records no version to switch to.
    if data.version() == [0; 32] {
        return Err(RetrackRefusal::Entry(EntryRefusal::NoVersion {
            uuid: id.to_string(),
        }));
    }

    Ok(EntryFound { id, data })
}

/// The entry a path of the Vault's Layout names, read from the copy the Workspace keeps.
///
/// A copy that is not here is fetched, unless the run may not leave the machine, and a path the
/// copy does not name is the entry that is not upstream.
fn upstream_target(
    run: &Run<'_>,
    path: &LayoutPath,
) -> Result<(Uuid, Option<MutableData>), RetrackRefusal> {
    let Some(name) = run.vault else {
        return Err(RetrackRefusal::Entry(EntryRefusal::NoVaultTracked));
    };

    let copy = if let Some(copy) = open_copy(run, name)? {
        copy
    } else {
        if run.offline {
            return Err(RetrackRefusal::Failed(WriteError::Offline));
        }

        fetch_copy(run)?;

        match open_copy(run, name)? {
            Some(copy) => copy,
            None => return Err(internal(told(&run.messages.copy_missing, &[name]))),
        }
    };

    let Some(id) = copy.id_of(path) else {
        return Err(RetrackRefusal::Entry(EntryRefusal::NotUpstream {
            vault: name.to_owned(),
        }));
    };

    Ok((id, copy.entry(id)))
}

/// The entry a run is to record in place of the one a place of a tree holds.
///
/// A place may be pinned beside other places of the same `Uuid`, so an entry the Layout names under
/// another path is still one this place may record: what the Layout cannot hold twice is two paths
/// for one `Uuid`, which is why the rule that refuses one is the Layout's and not this one's.
fn entry_source(
    run: &Run<'_>,
    store: &StorageSet,
    target: &EntryTarget,
    old: Uuid,
) -> Result<EntryFound, RetrackRefusal> {
    let (id, source) = match target {
        EntryTarget::Ref(tree_ref) => {
            let (id, data, _) = ref_entry(run, store, tree_ref)?;

            (id, Some(data))
        }
        EntryTarget::Uuid(id) => {
            let copy = match run.vault {
                Some(name) => open_copy(run, name)?,
                None => None,
            };
            let source = copy
                .as_ref()
                .and_then(|copy| copy.entry(*id))
                .or_else(|| run.layout.entry(*id));
            let source = match source {
                Some(data) => Some(data),
                None => tree_position_data(run, *id)?,
            };

            (*id, source)
        }
        EntryTarget::Upstream(path) => upstream_target(run, path)?,
    };

    if id == old {
        return Err(RetrackRefusal::Entry(EntryRefusal::SameUuid {
            uuid: id.to_string(),
        }));
    }

    let Some(data) = source else {
        return Err(RetrackRefusal::Entry(EntryRefusal::UnknownUuid {
            uuid: id.to_string(),
        }));
    };

    if data.version() == [0; 32] {
        return Err(RetrackRefusal::Entry(EntryRefusal::NoVersion {
            uuid: id.to_string(),
        }));
    }

    Ok(EntryFound { id, data })
}

/// The data a tree position with `id` records, when a tree this Layout names holds one.
///
/// A `Uuid` created inside a tree may never enter any Layout, so a lookup that misses both the copy
/// and the local Layout falls back to the trees the Layout names, in path order. A run with no store
/// has no positions to read; a tree that cannot be read is a failure rather than an absent target.
fn tree_position_data(run: &Run<'_>, id: Uuid) -> Result<Option<MutableData>, RetrackRefusal> {
    let Some(store) = run.store else {
        return Ok(None);
    };
    let scope = Scope {
        workspace: run.workspace,
        layout: run.layout,
        index: run.index,
        store,
        runtime: run.runtime,
    };
    let mut trees: Vec<LayoutPath> = run
        .layout
        .entries()
        .into_iter()
        .filter(|(_, data)| data.kind() == LayoutEntryKind::Tree)
        .filter_map(|(tree_id, _)| run.layout.path_of(tree_id))
        .collect();
    trees.sort();
    let root = normalize(run.workspace.get_root());

    for path in trees {
        let disk = root.join(path.to_path_buf());
        let tree = Tree::open(&root, &disk).map_err(|error| {
            RetrackRefusal::Failed(WriteError::Tree {
                reason: error.to_string(),
            })
        })?;
        let structure = entry::base_structure(&scope, &tree).map_err(RetrackRefusal::Failed)?;
        for place in entry::occurrences(&scope, &structure).map_err(RetrackRefusal::Failed)? {
            if place.record.id() == id {
                return Ok(Some(place.record.data()));
            }
        }
    }

    Ok(None)
}

/// The `Uuid` a run that records an entry is to record, and what that entry holds.
struct EntryFound {
    /// The `Uuid` the path is to record.
    id: Uuid,
    /// What it holds, from the copy of the Vault's Layout that has it or from this Layout.
    data: MutableData,
}

/// Writes a version's content back over the file, bringing it from a Vault when it is not here.
///
/// The store is asked first, and a Vault is bound to only when it is short of the content: a
/// retrack of content this Workspace has is local work, and asking for an account would make it fail
/// where there is nothing to fetch.
fn write_version_over(
    run: &Run<'_>,
    path: &LayoutPath,
    version: Blake3Hash,
) -> Result<(), RetrackRefusal> {
    let recorded = content_of(run, version)?;
    let account = if holds(run, recorded) {
        None
    } else {
        Some(
            run.account
                .ok_or(RetrackRefusal::Failed(WriteError::NoAccount))?,
        )
    };
    let sources = match &account {
        Some(account) => Some(sources_of(run, account)?),
        None => None,
    };

    restore_content(run, path, recorded, sources.as_ref())?;

    if let Some(sources) = &sources {
        run.absorb(sources);
    }

    Ok(())
}

/// Writes the version's content back over the file, and remembers that the two agree.
///
/// `recorded` is the content the version is of, which is what the store holds it under. The store
/// may not hold it: what is not here is brought from a Vault first, which is the one step of a
/// retrack that may leave the machine, and `sources` is the run that may do it, nothing when the
/// content was already here and there is nothing to ask for.
fn restore_content(
    run: &Run<'_>,
    path: &LayoutPath,
    recorded: Blake3Hash,
    sources: Option<&Sources<'_>>,
) -> Result<(), RetrackRefusal> {
    let Some(store) = run.store else {
        return Err(RetrackRefusal::Failed(WriteError::NoStore));
    };

    let root = run.workspace.get_root();
    let disk = root.join(path.to_path_buf());

    if let Some(parent) = disk.parent()
        && let Err(error) = fs::create_dir_all(parent)
    {
        return Err(internal(error.to_string()));
    }

    if let Some(sources) = sources {
        sources.bring(store, &[Key::new(recorded)]);
    }

    if let Err(error) = run
        .runtime
        .block_on(store.extract_file(&Key::new(recorded), &disk))
    {
        return Err(RetrackRefusal::Failed(WriteError::Storage {
            reason: error.to_string(),
        }));
    }

    // What was written is what the Layout names again, so the reading has to be told: a path left
    // marked as disagreed would be reported as changed by the very next reading.
    remember(run.layout, root, path.as_str())?;

    Ok(())
}

/// What changing the `Uuid` a path records does to the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitchAction {
    /// Leave the file alone: it still holds what the entry it records holds.
    Keep,
    /// Record the entry and leave the file alone, the reading told the two disagree.
    Pointer,
    /// Write the recorded version's content over the file.
    Content,
}

/// The ways the two versions standing apart refuse a change of `Uuid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitchRefusal {
    /// The two are on different chains, and the run asked to stay on the chain.
    NotOnChain,
}

/// What changing the `Uuid` a path records does, for how the two versions stand.
///
/// The two versions being on one chain is what decides how little is done: the file already holds
/// what the path records, so an entry that records the same version or a later one is a change of
/// identity and nothing more, and one that records an earlier version has that version's content
/// written over the file. Whether the file may be written is what the caller's reading of it decides:
/// a file that stands as recorded is written without being asked, and one holding changes that were
/// never recorded is what `force` is for. Different chains are not a step back at all, so they are
/// what a run does unless it asked to stay on the chain with `deny_jump`.
const fn switch_action(
    relation: Relation,
    only_index: bool,
    deny_jump: bool,
) -> Result<SwitchAction, SwitchRefusal> {
    match relation {
        Relation::Equal | Relation::Ahead => Ok(SwitchAction::Keep),
        Relation::Apart if deny_jump => Err(SwitchRefusal::NotOnChain),
        Relation::Behind | Relation::Apart if only_index => Ok(SwitchAction::Pointer),
        Relation::Behind | Relation::Apart => Ok(SwitchAction::Content),
    }
}

/// The data the entry a path comes to record is given.
///
/// Who holds it and what it says come from the entry being recorded, since that is the entry the
/// path comes to be. The cut it prefers stays the one the path's own entry preferred: how content is
/// written is about the file, not about the `Uuid` it is recorded under.
fn switched_data(source: &MutableData, old: &MutableData, version: [u8; 32]) -> MutableData {
    MutableData::new(
        source.owner().map(str::to_owned),
        version,
        source.description().to_owned(),
    )
    .with_preference(old.preference().map(str::to_owned))
}

/// Whether the store here already holds the content `recorded`.
///
/// A store that cannot answer is read as holding none of it, the way a fetch reads one: an asking
/// that turns out to be unnecessary costs a look-up, while the other way round leaves content that
/// is needed behind.
fn holds(run: &Run<'_>, recorded: Blake3Hash) -> bool {
    let Some(store) = run.store else {
        return false;
    };

    run.runtime
        .block_on(store.contains_keys(&[Key::new(recorded)]))
        .is_ok_and(|presence| presence.held(0))
}

/// The stored content the version `version` is of.
fn content_of(run: &Run<'_>, version: Blake3Hash) -> Result<Blake3Hash, RetrackRefusal> {
    let version = read_version(run, version)?;

    stored_hash(run, &version)
}

/// Ends the merge waiting for `target`: the record goes, and the variant file with it.
///
/// The record is written out before the file is removed, since a record that outlived its variant
/// file is a merge a reading reports as broken, while a variant file left by a write that failed is
/// only a path the tree holds untagged, and the target's content is replaced by the caller.
///
/// `disk` is where the variant file was found before the caller changed anything, read before the
/// change because a change of `Uuid` takes away the entry the merge names its file by.
fn end_merge(
    merging: &mut Merging,
    root: &Path,
    target: Uuid,
    disk: Option<PathBuf>,
) -> Result<(), RetrackRefusal> {
    merging.remove(target);
    if let Err(error) = merging.write(root) {
        return Err(internal(error.to_string()));
    }

    // A variant file that is already gone is one the merge can still be ended from: what was brought
    // in is the content the record names, and the file was only how it was shown.
    if let Some(disk) = disk
        && disk.is_file()
        && let Err(error) = fs::remove_file(&disk)
    {
        return Err(internal(error.to_string()));
    }

    Ok(())
}

/// Where the variant file waiting for `pending` lies, when the tree still holds it.
///
/// The record names the place under the convention, but a run that moved the file with the
/// filesystem rather than with `rola fs-ops mv` leaves it elsewhere; it is found again by the
/// content it holds, the way a reading of the tree finds it.
fn variant_disk(
    run: &Run<'_>,
    merging: &Merging,
    untagged: &[LayoutPath],
    pending: &Pending,
) -> Option<PathBuf> {
    let root = run.workspace.get_root();
    let from = merging.variant_path(run.layout, pending)?;
    let disk = root.join(from.to_path_buf());
    if disk.is_file() {
        return Some(disk);
    }

    variant_moves(
        merging,
        run.layout,
        root,
        Some(run.index),
        run.runtime,
        untagged,
    )
    .into_iter()
    .find(|moved| moved.target == pending.target())
    .map(|moved| root.join(moved.to.to_path_buf()))
}

/// What a run asked the pointer to be moved to.
struct Asked<'a> {
    /// Where the pointer is to go.
    level: &'a VersionTarget,
    /// The path the entry is at, for the words a refusal uses.
    path: &'a str,
    /// Whether a version off the way back is refused.
    deny_jump: bool,
}

/// The version the pointer is to be moved to, its number when it is known, and whether it shares
/// the chain the entry is the top of.
///
/// A step count and a number are worked out from the chain the entry is the top of; a hash is that
/// chain when it names a version on it, and a version of the index otherwise, which is a jump the
/// run makes unless it asked to stay on the chain. A jump still shares the chain when the version
/// is one the entry's chain is behind, which is a move forward rather than another chain.
fn resolve_target(
    run: &Run<'_>,
    chain: &[Version],
    asked: &Asked<'_>,
) -> Result<(Blake3Hash, Option<u64>, bool), RetrackRefusal> {
    let out_of_chain = || {
        RetrackRefusal::Target(TargetRefusal::OutOfChain {
            path: asked.path.to_owned(),
        })
    };
    // A version with nothing behind it has no chain to count from, which is the same answer as a
    // step past the end: there is nothing there to move to.
    let Some(top) = chain.len().checked_sub(1) else {
        return Err(out_of_chain());
    };

    match asked.level {
        VersionTarget::Steps(back) => {
            let Ok(back) = usize::try_from(*back) else {
                return Err(out_of_chain());
            };
            let Some(version) = chain.get(back) else {
                return Err(out_of_chain());
            };

            Ok((*version.hash().digest(), Some(number_at(top, back)), true))
        }
        VersionTarget::Number(number) => {
            let Ok(number) = usize::try_from(*number) else {
                return Err(out_of_chain());
            };
            if number > top {
                return Err(out_of_chain());
            }

            let at = top - number;
            Ok((
                *chain[at].hash().digest(),
                Some(u64::try_from(number).unwrap_or(u64::MAX)),
                true,
            ))
        }
        VersionTarget::Hash(key) => {
            if let Some((at, version)) = chain
                .iter()
                .enumerate()
                .find(|(_, version)| version.hash().digest() == key.digest())
            {
                return Ok((*version.hash().digest(), Some(number_at(top, at)), true));
            }

            let Ok(version) = read_version(run, *key.digest()) else {
                return Err(RetrackRefusal::Target(TargetRefusal::NotAVersion));
            };

            if asked.deny_jump {
                return Err(RetrackRefusal::Target(TargetRefusal::NotAncestor {
                    path: asked.path.to_owned(),
                }));
            }

            let number = run.runtime.block_on(run.index.version_num(&version)).ok();
            let current = *chain[0].hash().digest();
            let on_chain = ancestors(run, &version).is_ok_and(|target_chain| {
                target_chain
                    .iter()
                    .any(|version| version.hash().digest() == &current)
            });

            Ok((*key.digest(), number, on_chain))
        }
    }
}

/// The copy of `vault`'s own Layout the Workspace keeps, opened, or nothing when it was not fetched.
///
/// A copy that is not here is nothing rather than a failure: a run that has not fetched reads no
/// copy here, and whether one is fetched is the caller's to say.
fn open_copy(run: &Run<'_>, vault: &str) -> Result<Option<Layout>, RetrackRefusal> {
    let Some(dir) = run.workspace.readonly_layout_copy(vault, VAULT_LAYOUT_NAME) else {
        return Ok(None);
    };

    // A directory the Layout's own files are not in is not a copy, and reading it must not make one.
    match Layout::open_existing(&dir) {
        Ok(copy) => Ok(Some(copy)),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(RetrackRefusal::Failed(WriteError::Layout {
            reason: error.to_string(),
        })),
    }
}

/// Fetches `vault`'s own Layout into the read-only copy the Workspace keeps.
fn fetch_copy(run: &Run<'_>) -> Result<(), RetrackRefusal> {
    if run.vault.is_none() {
        return Err(RetrackRefusal::Failed(WriteError::NoTrack));
    }
    let Some((name, address)) = run.reach else {
        return Err(RetrackRefusal::Failed(WriteError::NoVault));
    };
    let Some(account) = run.account else {
        return Err(RetrackRefusal::Failed(WriteError::NoAccount));
    };

    action_fetch_layout(
        run.workspace,
        account,
        address.to_string(),
        &crate::daemon::FetchLayoutRequest { name: name.clone() },
    )
    .map_err(RetrackRefusal::Action)
}

/// Whether this index holds the version under a hash, holds something else there, or holds nothing.
enum Presence {
    /// The version is here, so a run that goes to it needs nothing brought.
    Version,
    /// The index holds an object under the hash, and it is not a version.
    Elsewhere,
    /// The index holds nothing under the hash.
    Missing,
}

/// Where a version this index does not hold is read from, and as whom.
struct VaultEnd<'a> {
    /// The address the Vault is reached at.
    address: String,
    /// The account the read is spoken as.
    account: &'a Account,
}

/// Reads the chain a version is the top of into this index, from the Vault that holds it.
///
/// A retrack may go to a version the Vault holds and this side never fetched. The chain under it,
/// the version, the variant that produced it, the words they are named by, and so on down to a
/// version this index already holds, is asked for in one exchange, and what the Vault walks is
/// written here as one pack: what is left behind is a chain as readable here as one a sync brought.
fn bring(run: &Run<'_>, hash: Blake3Hash) -> Result<(), RetrackRefusal> {
    let end = vault_end(run)?;
    let said = run
        .runtime
        .block_on(action_bring_remote_index_async(
            run.workspace,
            end.account,
            end.address,
            BringRemoteIndexRequest {
                hash: Key::new(hash).hex(),
            },
            run.progress.clone(),
        ))
        .map_err(RetrackRefusal::Action)?;

    let chain = said.chain();

    match chain {
        Chain::Brought => Ok(()),
        Chain::NotAVersion => Err(RetrackRefusal::Target(TargetRefusal::NotAVersion)),
        Chain::NotAVariant(key) => Err(internal(told(&run.messages.not_a_variant, &[&key]))),
        Chain::Missing(key) => Err(internal(told(&run.messages.unstored, &[&key]))),
    }
}

/// Whether this index holds a version under `hash`.
fn presence(run: &Run<'_>, hash: Blake3Hash) -> Presence {
    match run.runtime.block_on(run.index.read(Key::new(hash))) {
        Ok(VCSIndexObject::Version(_)) => Presence::Version,
        Ok(_) => Presence::Elsewhere,
        Err(_) => Presence::Missing,
    }
}

/// Reads where a version missing here is brought from, and as whom.
///
/// A hash names no Vault, so the Vault the Layout tracks is the one asked.
fn vault_end<'a>(run: &Run<'a>) -> Result<VaultEnd<'a>, RetrackRefusal> {
    if run.vault.is_none() {
        return Err(RetrackRefusal::Failed(WriteError::NoTrack));
    }
    let Some((_, address)) = run.reach else {
        return Err(RetrackRefusal::Failed(WriteError::NoVault));
    };
    let Some(account) = run.account else {
        return Err(RetrackRefusal::Failed(WriteError::NoAccount));
    };

    Ok(VaultEnd {
        address: address.to_string(),
        account,
    })
}

/// The sources a run may bring content from, as itself: the Vaults it may ask and what it says.
fn sources_of<'a>(run: &Run<'a>, account: &'a Account) -> Result<Sources<'a>, RetrackRefusal> {
    let sources = Sources::new(run.workspace, account, run.candidates.to_vec(), run.offline)
        .map_err(internal)?;

    Ok(sources
        .reporting(run.progress.clone())
        .with_concurrency(run.concurrency))
}

/// Writes down what the file is to agree with now that the Layout names an older version.
///
/// Moving the pointer and leaving the file alone leaves the two apart, the file is what the newer
/// version held and the Layout names an older one, but the reading does not tell that from the
/// pointer: what it compares is the file against what the Layout was last known to agree with. So
/// the agreement is written afresh here rather than left standing, or the very next `rola status`
/// would call a file with changes never recorded one with nothing to record.
///
/// What is written is the content the new version holds, so a file that is then put back to it by
/// hand reads as agreed again, a plain "nothing" would leave such a file reported as changed with
/// `rola track` having nothing to say about it. The content of a version the index does not hold is
/// nothing that can be read, so the agreement is taken back rather than guessed at.
///
/// A path the tree does not hold is nothing to write down: it is read as lost however the cache
/// stands, and there is no file to read a stamp from.
fn disagree(
    run: &Run<'_>,
    path: &LayoutPath,
    agreed: Option<Blake3Hash>,
) -> Result<(), RetrackRefusal> {
    let root = run.workspace.get_root();
    let disk = root.join(path.to_path_buf());
    if !disk.is_file() {
        return Ok(());
    }

    let file = cache_path(root, run.layout);
    let mut cache = Cache::read(&file);
    let entry = entry_of(&disk).map_err(|error| internal(error.to_string()))?;

    cache.insert(path.clone(), entry.with_agreed(agreed));
    cache
        .write(&file)
        .map_err(|error| internal(error.to_string()))
}

/// The versions from `top` back to the first, the top first.
fn ancestors(run: &Run<'_>, top: &Version) -> Result<Vec<Version>, RetrackRefusal> {
    let mut chain = Vec::new();
    let mut current = top.clone();

    while !current.is_root() {
        run.stopped()?;

        let variant = read_variant(run, *current.variant())?;
        chain.push(current);
        current = read_version(run, *variant.base_version())?;
    }

    Ok(chain)
}

/// The number of the version `at` steps back from a chain whose top is numbered `top`.
fn number_at(top: usize, at: usize) -> u64 {
    u64::try_from(top.saturating_sub(at)).unwrap_or(u64::MAX)
}

/// The `Version` stored under `hash`.
fn read_version(run: &Run<'_>, hash: Blake3Hash) -> Result<Version, RetrackRefusal> {
    run.runtime
        .block_on(run.index.read(Key::new(hash)))
        .map_err(|error| {
            RetrackRefusal::Failed(WriteError::Index {
                reason: error.reason(),
            })
        })?
        .expect_version()
        .map_err(|error| {
            RetrackRefusal::Failed(WriteError::Index {
                reason: error.to_string(),
            })
        })
}

/// The `Variant` stored under `hash`.
fn read_variant(run: &Run<'_>, hash: Blake3Hash) -> Result<Variant, RetrackRefusal> {
    run.runtime
        .block_on(run.index.read(Key::new(hash)))
        .map_err(|error| {
            RetrackRefusal::Failed(WriteError::Index {
                reason: error.reason(),
            })
        })?
        .expect_variant()
        .map_err(|error| {
            RetrackRefusal::Failed(WriteError::Index {
                reason: error.to_string(),
            })
        })
}

/// The stored hash the variant of `version` points at.
fn stored_hash(run: &Run<'_>, version: &Version) -> Result<Blake3Hash, RetrackRefusal> {
    let variant = read_variant(run, *version.variant())?;

    Ok(*variant.storage_hash())
}

/// The tree whose Layout entry holds `path`, when one does.
///
/// It is the path itself when the path is a tree, the root included, and its nearest recorded
/// ancestor otherwise: a file inside a tree is not an entry of its own, and a retrack names the
/// tree's record rather than a path the Layout does not have.
#[must_use]
pub fn tree_above(layout: &Layout, path: &LayoutPath) -> Option<LayoutPath> {
    if path.is_root() {
        let id = layout.id_of(path)?;
        let data = layout.entry(id)?;

        return (data.kind() == LayoutEntryKind::Tree).then(|| path.clone());
    }

    let parts: Vec<&str> = path.as_str().split('/').collect();

    for end in (1..=parts.len()).rev() {
        let Ok(candidate) = LayoutPath::new(&parts[..end].join("/")) else {
            continue;
        };
        let Some(id) = layout.id_of(&candidate) else {
            continue;
        };
        let Some(data) = layout.entry(id) else {
            continue;
        };

        if data.kind() == LayoutEntryKind::Tree {
            return Some(candidate);
        }
    }

    None
}

/// The stored hash `hash` is written as, in hex.
fn hex(hash: Blake3Hash) -> String {
    Key::new(hash).hex()
}

/// The answer a step that read something other than what it needed gives.
///
/// It is not a refusal of the run's own, and not a category a caller acts on: what reached here is
/// data that does not match what the step was told it would be, which is why the reason is the
/// message rather than a value the caller branches on.
fn internal(reason: impl Into<String>) -> RetrackRefusal {
    RetrackRefusal::Failed(WriteError::Internal {
        reason: reason.into(),
    })
}

/// Moves a tree's record to another version, and puts the work back from it.
///
/// What is put back is the target version's structure: a path it holds is written as it holds it,
/// and a path the tree recorded that the target does not hold is taken out of the work. What the
/// tree never recorded is left where it is, so a retrack does not reach beyond the version unit.
#[allow(
    clippy::too_many_lines,
    reason = "one tree retrack walking the chain, the work, the staging and the baseline in order"
)]
fn retrack_tree(
    run: &Run<'_>,
    store: &StorageSet,
    path: &LayoutPath,
    id: Uuid,
    data: &MutableData,
    recording: &Recording,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let level = match recording {
        Recording::Fork => return retrack_tree_fork(run, path, data),
        Recording::Entry(entry) => {
            return retrack_tree_entry(run, store, path, id, data, entry, options);
        }
        Recording::Version(level) => level,
    };

    let current = read_version(run, data.version())?;
    let chain = ancestors(run, &current)?;
    let (target_hash, _, _) = resolve_target(
        run,
        &chain,
        &Asked {
            level,
            path: path.as_str(),
            deny_jump: options.deny_jump,
        },
    )?;

    let root = run.workspace.get_root();
    let tree_root = root.join(path.to_path_buf());
    let tree = Tree::open(root, &tree_root).map_err(|error| tree_error(&error))?;

    // A version moved to may be a structure this side has never read, whose directory nodes are not
    // in the store yet: the reading brings them from the Vaults the run may reach.
    let target = structure_here(run, store, target_hash)?;

    let recorded = run
        .runtime
        .block_on(tree.recorded_structure(run.layout, run.index, store))
        .map_err(|error| tree_error(&error))?;

    let staging = Staging::new(&tree_root);
    let staged = match staging.structure() {
        Ok(Some(staged)) => staged,
        Ok(None) => recorded.clone(),
        Err(error) => return Err(tree_error(&error)),
    };
    let conflicts = staging.conflicts().map_err(|error| tree_error(&error))?;

    let rules = tree
        .rules(run.rules.clone())
        .map_err(|error| tree_error(&error))?;
    let positions = run
        .runtime
        .block_on(rorolala_tree::pinned_positions(store, &staged));
    let scanned = tree
        .scan_positions(&positions, &rules, false)
        .map_err(|error| tree_error(&error))?;
    let status = compare(&recorded, &staged, &scanned.structure, &conflicts);

    let dirty =
        !status.staged.is_empty() || !status.unstaged.is_empty() || !status.conflicts.is_empty();

    if dirty && !options.only_index && !options.force {
        return Err(RetrackRefusal::TreeDirty {
            path: path.as_str().to_owned(),
        });
    }

    if !options.only_index {
        bring_tree_content(run, store, &target, &recorded, !options.force)?;
        settle_tree(run, store, &tree_root, &target, &recorded, options.force)?;
    }

    let written = MutableData::new(
        data.owner().map(str::to_owned),
        target_hash,
        data.description().to_owned(),
    )
    .with_kind(LayoutEntryKind::Tree)
    .with_preference(data.preference().map(str::to_owned));

    let mut batch = run.layout.batch();
    if let Err(error) = batch.update_entry(id, written) {
        return Err(RetrackRefusal::Failed(WriteError::Layout {
            reason: error.to_string(),
        }));
    }
    if let Err(error) = batch.commit() {
        return Err(RetrackRefusal::Failed(WriteError::Layout {
            reason: error.to_string(),
        }));
    }

    let positions = run
        .runtime
        .block_on(rorolala_tree::pinned_positions(store, &target));
    let scanned = tree
        .scan_positions(&positions, &rules, false)
        .map_err(|error| tree_error(&error))?;
    let baseline = tree.baseline();
    baseline
        .write_structure(&target, &target_hash)
        .map_err(|error| tree_error(&error))?;
    baseline
        .write_entries(&scanned.cache)
        .map_err(|error| tree_error(&error))?;
    // A tree recorded before the mark held its id gets one the next time it is recorded.
    tree.write_local_id(id)
        .map_err(|error| tree_error(&error))?;

    if path.is_root() {
        align_refs(run, id, target_hash)?;
    }

    Ok(RetrackOutcome {
        record: Recorded::Tree(RetrackedTree {
            id,
            path: path.as_str().to_owned(),
            version: hex(target_hash),
        }),
        took: run.took(),
    })
}

/// Gives a tree's Layout entry a fresh `Uuid`, with what it records now.
///
/// The tree's own mark keeps the id the Layout names it by, so it is written with the new one: a
/// directory whose mark still named the old entry would be read as a loss and a gain.
fn retrack_tree_fork(
    run: &Run<'_>,
    path: &LayoutPath,
    data: &MutableData,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let root = run.workspace.get_root();
    let tree =
        Tree::open(root, &root.join(path.to_path_buf())).map_err(|error| tree_error(&error))?;
    let target = Uuid::new_v4();

    if let Err(error) = switch_entry(run.layout, path, target, data.clone()) {
        return Err(RetrackRefusal::Failed(error));
    }
    tree.write_local_id(target)
        .map_err(|error| tree_error(&error))?;

    Ok(RetrackOutcome {
        record: Recorded::Tree(RetrackedTree {
            id: target,
            path: path.as_str().to_owned(),
            version: hex(data.version()),
        }),
        took: run.took(),
    })
}

/// Makes a tree record the entry a run names, in place of the one it records now.
// It is one ordered reading followed by one ordered writing, and what the order is is the whole of
// what this does: what the two versions stand at is read before the work is written over, and what
// the tree recorded is read before the entry it names changes. Splitting it would pass the same
// eight values through a second signature rather than make any step of it clearer.
#[allow(
    clippy::too_many_lines,
    reason = "the steps are one ordered reading and one ordered writing, which is what it has to say"
)]
fn retrack_tree_entry(
    run: &Run<'_>,
    store: &StorageSet,
    path: &LayoutPath,
    id: Uuid,
    data: &MutableData,
    entry: &EntryTarget,
    options: RetrackOptions,
) -> Result<RetrackOutcome, RetrackRefusal> {
    let root = run.workspace.get_root();
    let tree_root = root.join(path.to_path_buf());
    let tree = Tree::open(root, &tree_root).map_err(|error| tree_error(&error))?;
    let (target_id, target_data, there) = if let EntryTarget::Ref(tree_ref) = entry {
        ref_entry(run, store, tree_ref)?
    } else {
        let target = recorded_entry(run, entry, id)?;
        let version = target.data.version();

        (target.id, target.data, version)
    };

    if target_data.kind() != LayoutEntryKind::Tree {
        let written = entry_written(entry);

        return Err(internal(told(
            &run.messages.kind_mismatch,
            &[written.as_str(), path.as_str()],
        )));
    }

    let current = data.version();
    let relation = if current == there {
        Relation::Equal
    } else {
        let here = read_version(run, current)?;
        let wanted = read_version(run, there)?;
        let here_chain = digests(&ancestors(run, &here)?);
        let there_chain = digests(&ancestors(run, &wanted)?);

        relation(current, there, &here_chain, &there_chain)
    };
    // A local name is the user asking for the tree it points at, and a root named by its entry is
    // the same request: the version moves to the one the target resolves even when the path
    // records a later version on the same chain. The rule that keeps a later version is for a
    // file path naming another entry, which says nothing about which version the path should
    // record. A tree below the root reached by an entry keeps that rule, since it was made for
    // entries rather than for switching the worktree.
    let pinned = path.is_root() || matches!(entry, EntryTarget::Ref(_));
    let action = if pinned {
        match relation {
            Relation::Equal => SwitchAction::Keep,
            Relation::Apart if options.deny_jump => {
                return Err(RetrackRefusal::Jump {
                    path: path.as_str().to_owned(),
                });
            }
            _ if options.only_index => SwitchAction::Pointer,
            _ => SwitchAction::Content,
        }
    } else {
        match switch_action(relation, options.only_index, options.deny_jump) {
            Ok(action) => action,
            Err(SwitchRefusal::NotOnChain) => {
                return Err(RetrackRefusal::Jump {
                    path: path.as_str().to_owned(),
                });
            }
        }
    };

    if action == SwitchAction::Content && !options.force && tree_has_work(run, store, &tree) {
        return Err(RetrackRefusal::TreeDirty {
            path: path.as_str().to_owned(),
        });
    }

    let version = match action {
        SwitchAction::Keep => current,
        SwitchAction::Pointer | SwitchAction::Content => there,
    };
    let written = switched_data(&target_data, data, version).with_kind(LayoutEntryKind::Tree);

    let wanted = if action == SwitchAction::Keep {
        None
    } else {
        Some(structure_here(run, store, there)?)
    };
    let recorded = if action == SwitchAction::Content {
        Some(
            run.runtime
                .block_on(tree.recorded_structure(run.layout, run.index, store))
                .map_err(|error| tree_error(&error))?,
        )
    } else {
        None
    };

    if action == SwitchAction::Content {
        let Some(wanted) = wanted.as_ref() else {
            return Err(internal(told(&run.messages.structure_missing, &["target"])));
        };
        let Some(recorded) = recorded.as_ref() else {
            return Err(internal(told(
                &run.messages.structure_missing,
                &["recorded"],
            )));
        };

        bring_tree_content(run, store, wanted, recorded, !options.force)?;
    }

    if let Err(error) = switch_entry(run.layout, path, target_id, written) {
        return Err(RetrackRefusal::Failed(error));
    }

    if action == SwitchAction::Content {
        // The two structures are read above exactly when the content is to be written.
        let (Some(wanted), Some(recorded)) = (wanted.as_ref(), recorded.as_ref()) else {
            return Err(internal(told(&run.messages.structure_missing, &["target"])));
        };

        settle_tree(run, store, &tree_root, wanted, recorded, options.force)?;
    }

    if action == SwitchAction::Pointer {
        // The target structure is read above for every switch that is not a keep.
        let Some(wanted) = wanted.as_ref() else {
            return Err(internal(told(&run.messages.structure_missing, &["target"])));
        };

        tree.baseline()
            .write_structure(wanted, &there)
            .map_err(|error| tree_error(&error))?;
    }

    if action == SwitchAction::Content
        && let Some(wanted) = wanted.as_ref()
    {
        tree.baseline()
            .write_structure(wanted, &there)
            .map_err(|error| tree_error(&error))?;
    }
    tree.write_local_id(target_id)
        .map_err(|error| tree_error(&error))?;

    Ok(RetrackOutcome {
        record: Recorded::Tree(RetrackedTree {
            id: target_id,
            path: path.as_str().to_owned(),
            version: hex(version),
        }),
        took: run.took(),
    })
}

/// The entry a local name points at, resolved to the version the run is to record and the data the
/// entry is to hold.
///
/// A name may point at a tree no Layout here records, which is why the object it cached is what the
/// version falls back to. When a Layout does record the `Uuid`, its version is the one that entry is
/// at, and the name takes it: the object beside a name is a cache that follows the entry.
fn ref_entry(
    run: &Run<'_>,
    store: &StorageSet,
    tree_ref: &TreeRef,
) -> Result<(Uuid, MutableData, Blake3Hash), RetrackRefusal> {
    let local = run.layout.entry(tree_ref.id);
    let upstream = match run.vault {
        Some(name) => open_copy(run, name)?.and_then(|copy| copy.entry(tree_ref.id)),
        None => None,
    };
    let source = local.as_ref().or(upstream.as_ref());

    if let Some(data) = source
        && data.kind() != LayoutEntryKind::Tree
    {
        return Err(RetrackRefusal::RefNotTree {
            name: tree_ref.name.to_string(),
        });
    }

    let version = source.map_or(tree_ref.cached, MutableData::version);
    // A name may point at a tree this side has never carried, and the nodes are what says it is a
    // tree at all. They are asked for when the store is short of them, since a name that reads
    // and then cannot be followed is worse than one refused here.
    let structure =
        structure_here(run, store, version).map_err(|_| RetrackRefusal::RefNotTree {
            name: tree_ref.name.to_string(),
        })?;

    let data = source.map_or_else(
        || {
            let description = structure
                .description()
                .and_then(|key| run.runtime.block_on(store.read_object(key)).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .unwrap_or_default();

            MutableData::new(run.account.map(Account::name), version, description)
                .with_kind(LayoutEntryKind::Tree)
        },
        |source| {
            source
                .renewed(source.owner().map(str::to_owned), version)
                .with_kind(LayoutEntryKind::Tree)
        },
    );

    align_refs(run, tree_ref.id, version)?;

    Ok((tree_ref.id, data, version))
}

/// The structure a version names, bringing the nodes from a Vault when the store is short of them.
///
/// A tree's version names its root node through the index, and every directory names the node under
/// it through the store. A version this side has read of but never carried is therefore a name
/// without a shape, which a run that may reach a Vault asks for before it reads: the nodes are
/// brought one directory at a time, and the files they name are left to the run that writes work.
fn structure_here(
    run: &Run<'_>,
    store: &StorageSet,
    version: Blake3Hash,
) -> Result<TreeStructure, RetrackRefusal> {
    let read = || {
        run.runtime
            .block_on(read_structure(run.index, store, &version))
    };

    let missing = match read() {
        Ok(structure) => return Ok(structure),
        Err(error) => error,
    };

    // The index is what turns a version into the root node: without the version or its variant
    // there is nothing to ask a Vault for, and the reading is the answer.
    let Ok(root) = run.runtime.block_on(read_storage(run.index, &version)) else {
        return Err(tree_error(&missing));
    };
    let Some(account) = run.account else {
        return Err(tree_error(&missing));
    };

    let sources = sources_of(run, account)?;

    match sources.bring_tree(store, root) {
        Ok(Some(structure)) => {
            run.absorb(&sources);

            Ok(structure)
        }
        _ => Err(tree_error(&missing)),
    }
}

/// Brings the content a tree structure names from a Vault when the store here is short of it.
///
/// A tree's work is many files, and the version moved to may be one this side has never carried. What
/// is fetched is every file's content key, one request rather than one per file, before anything is
/// written over the work.
///
/// A run with no account bound fetches nothing: it is a local run, and what it then writes is what
/// the store already holds.
fn bring_tree_content(
    run: &Run<'_>,
    store: &StorageSet,
    structure: &TreeStructure,
    old: &TreeStructure,
    changed_only: bool,
) -> Result<(), RetrackRefusal> {
    let keys: Vec<Key> = structure
        .entries()
        .iter()
        .filter(|entry| !changed_only || old.entry(entry.path()) != Some(entry))
        .filter_map(|entry| entry.storage().copied())
        .collect();

    if keys.is_empty() {
        return Ok(());
    }

    let Some(account) = run.account else {
        return Ok(());
    };
    let sources = sources_of(run, account)?;

    sources.bring(store, &keys);
    run.absorb(&sources);

    Ok(())
}

/// Writes `target` over the tree's work, and takes away what the move leaves behind: the conflict
/// copies a merge left, and the staging area that stood for the old record.
fn settle_tree(
    run: &Run<'_>,
    store: &StorageSet,
    tree_root: &Path,
    target: &TreeStructure,
    old: &TreeStructure,
    force: bool,
) -> Result<(), RetrackRefusal> {
    put_back(
        run.runtime,
        store,
        tree_root,
        target,
        old,
        !force,
        run.cancellation,
    )
    .map_err(RetrackRefusal::Failed)?;

    let staging = Staging::new(tree_root);
    let conflicts = staging.conflicts().map_err(|error| tree_error(&error))?;
    for conflict in &conflicts {
        let _ = fs::remove_file(tree_root.join(conflict_copy(conflict)));
    }
    staging.clear().map_err(|error| tree_error(&error))?;

    Ok(())
}

/// Whether the tree holds work a move of its record would write over.
fn tree_has_work(run: &Run<'_>, store: &StorageSet, tree: &Tree) -> bool {
    run.runtime
        .block_on(tree.status(run.layout, run.index, store, run.rules.clone(), false))
        .map_or(true, |status| {
            !status.staged.is_empty() || !status.unstaged.is_empty() || !status.conflicts.is_empty()
        })
}

/// The answer a tree that cannot be read or written gives.
fn tree_error(error: &crate::tree::TreeError) -> RetrackRefusal {
    RetrackRefusal::Failed(WriteError::Tree {
        reason: error.to_string(),
    })
}

/// The way a run wrote the entry a target names, for the words a refusal uses.
///
/// A `Uuid` is written as itself; a path is written as the path of the Vault's Layout it names, which
/// is what the run said and what a reader can compare against the Layout it read.
fn entry_written(entry: &EntryTarget) -> String {
    match entry {
        EntryTarget::Uuid(id) => id.to_string(),
        EntryTarget::Upstream(path) => path.as_str().to_owned(),
        EntryTarget::Ref(tree_ref) => tree_ref.name.to_string(),
    }
}

/// Where the two versions stand beside one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    /// They are the same version.
    Equal,
    /// The version the path records is ahead: the other is behind it on its own chain.
    Ahead,
    /// The version the path records is behind: it is behind the other on the other's chain.
    Behind,
    /// They are on different chains.
    Apart,
}

/// The relation `target` has to `cur`, from the chains each version is the top of.
///
/// Both chains are the hashes of what is under each version, the nearest first, as [`ancestors`]
/// answers them, and each holds what is behind its own version rather than the version itself: what
/// is asked is whether one version is on the way down from the other.
fn relation(
    cur: [u8; 32],
    target: [u8; 32],
    cur_chain: &[[u8; 32]],
    target_chain: &[[u8; 32]],
) -> Relation {
    if cur == target {
        return Relation::Equal;
    }

    // The target is behind `cur` on the way down, so what the path records is the newer one.
    if cur_chain.contains(&target) {
        return Relation::Ahead;
    }
    if target_chain.contains(&cur) {
        return Relation::Behind;
    }

    Relation::Apart
}

/// How the version a path records stands beside the version the entry to record holds.
///
/// A version the index does not hold is brought from the Vault the Layout tracks, since a chain that
/// cannot be read cannot be compared, which is the one step of this that may leave the machine.
fn stand_of(
    run: &Run<'_>,
    data: &MutableData,
    target: &MutableData,
) -> Result<Relation, RetrackRefusal> {
    let cur = data.version();
    let target_version = target.version();
    if cur == target_version {
        return Ok(Relation::Equal);
    }

    match presence(run, target_version) {
        Presence::Version => {}
        Presence::Elsewhere => {
            return Err(internal(told(
                &run.messages.not_a_version,
                &[&hex(target_version)],
            )));
        }
        Presence::Missing => {
            // Nothing the run asked for is here, and an offline run may not go looking for it.
            if run.offline {
                return Err(RetrackRefusal::Failed(WriteError::Offline));
            }

            bring(run, target_version)?;
        }
    }

    let here = read_version(run, cur)?;
    let there = read_version(run, target_version)?;
    let cur_chain = digests(&ancestors(run, &here)?);
    let target_chain = digests(&ancestors(run, &there)?);

    Ok(relation(cur, target_version, &cur_chain, &target_chain))
}

/// The hashes `chain` holds, in the order it holds them.
fn digests(chain: &[Version]) -> Vec<[u8; 32]> {
    chain
        .iter()
        .map(|version| *version.hash().digest())
        .collect()
}

/// Reads what a run said the path is to record.
///
/// The shapes are read in the order that cannot be mistaken: a local name first, since a name may
/// be spelled like a `Uuid` or a hash and the run wrote it as a name; then a step count and a
/// version number, which are digits; then a `Uuid`, the one shape that names an entry without a
/// path; then a hash, settled among the versions `versions` names; and anything left is a path of
/// the Vault's own Layout. A hash that is well formed but names no version is refused rather than
/// read as a path, since a run that wrote one meant the version.
///
/// `versions` is asked for only when the word is the head of a hash rather than a whole one, so a run
/// that names a step count does not pay for listing the index.
///
/// # Errors
///
/// Returns [`TargetRefusal`] when `text` is no version the run can move to, and when it is a step
/// count written with a dash.
pub fn recording_of(
    text: Option<&str>,
    refs: &[TreeRef],
    versions: impl FnOnce() -> Vec<Key>,
) -> Result<Recording, TargetRefusal> {
    let Some(text) = text else {
        return Ok(Recording::Version(VersionTarget::Steps(1)));
    };

    // Nothing at all names nothing either: a target is something, and an empty word is not.
    if text.is_empty() {
        return Err(TargetRefusal::NotATarget);
    }

    // A local name is what the user wrote, even when it is spelled like the shape a later step reads:
    // the name takes the word before it can be read as an entry, a hash or a path.
    if let Some(tree_ref) = refs.iter().find(|tree_ref| tree_ref.name.as_str() == text) {
        return Ok(Recording::Entry(EntryTarget::Ref(tree_ref.clone())));
    }

    // A sign that is not a step count is a word the parser would read as an option, and one written
    // this way names no level: `~N` is how a step count is written as a word.
    if text.strip_prefix('-').is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return Err(TargetRefusal::DashNumber);
    }
    if text.starts_with('-') || text.starts_with('+') {
        return Err(TargetRefusal::NotATarget);
    }

    if let Some(rest) = text.strip_prefix('~') {
        return rest
            .parse::<u64>()
            .map(VersionTarget::Steps)
            .map(Recording::Version)
            .map_err(|_| TargetRefusal::NotATarget);
    }

    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text
            .parse::<u64>()
            .map(VersionTarget::Number)
            .map(Recording::Version)
            .map_err(|_| TargetRefusal::NotATarget);
    }

    if let Ok(id) = Uuid::from_str(text) {
        return Ok(Recording::Entry(EntryTarget::Uuid(id)));
    }

    match resolve_hash(text, versions) {
        Ok(key) => return Ok(Recording::Version(VersionTarget::Hash(key))),
        Err(HashMiss::Malformed) => {}
        Err(HashMiss::Unknown) => return Err(TargetRefusal::NotAVersion),
        Err(HashMiss::Ambiguous(candidates)) => {
            return Err(TargetRefusal::AmbiguousHash { candidates });
        }
    }

    LayoutPath::new(text)
        .map(|path| Recording::Entry(EntryTarget::Upstream(path)))
        .map_err(|_| TargetRefusal::NotATarget)
}

/// Why a word named no one hash.
enum HashMiss {
    /// It reads as neither a hash nor the head of one.
    Malformed,
    /// It reads as a head, and nothing the run can reach starts with it.
    Unknown,
    /// It reads as a head, and more than one thing the run can reach starts with it.
    Ambiguous(Vec<String>),
}

/// Reads `text` as a whole hash, or as the head of one among the versions there are.
///
/// A whole hash is read on its own, so a run that names one pays no listing.
fn resolve_hash(text: &str, versions: impl FnOnce() -> Vec<Key>) -> Result<Key, HashMiss> {
    if let Ok(key) = Key::from_str(text) {
        return Ok(key);
    }

    let Ok(head) = ShortHash::new(text) else {
        return Err(HashMiss::Malformed);
    };

    match head.resolve(versions().iter()) {
        Resolved::ExactlyOne(key) => Ok(key),
        Resolved::NoMatch => Err(HashMiss::Unknown),
        Resolved::Ambiguous(keys) => Err(HashMiss::Ambiguous(keys.iter().map(Key::hex).collect())),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rorolala_layout::{EntryKind, MutableData};
    use rorolala_storage::Key;
    use rorolala_utils_location::Locate as _;
    use rorolala_vault::Vault;
    use rorolala_workspace::{Merging, Pending, Workspace};
    use uuid::Uuid;

    use crate::tree::{
        EntryRecord, EntryUpdate, Staging, Tree, TreeEntry, TreeNodes, TreeStructure,
    };
    use crate::tree_refs::{RefName, TreeRef};

    use super::{
        EntryRefusal, EntryTarget, HashMiss, Recorded, Recording, Relation, RetrackInput,
        RetrackOptions, RetrackOutcome, RetrackRefusal, RetrackedPath, RetrackedTree, SwitchAction,
        SwitchRefusal, TargetRefusal, VersionTarget, WriteRetrack, digests, entry_written, hex,
        internal, recording_of, refused, relation, resolve_hash, retrack_at, retrack_file,
        retrack_file_at, retrack_vault_file, retrack_vault_file_at, switch_action, switched_data,
        told, tree_above, tree_rules, version_keys,
    };
    use crate::write::track::batch::{TrackAgreed, TrackInput, TrackMessage};
    use crate::write::track::{
        TrackOptions, track_apply_at, track_file, track_plan_at, track_vault_file,
    };
    use crate::write::tree::stage_paths;
    use crate::write::{Cancellation, WriteError, WriteProgress};

    #[test]
    fn only_index_leaves_the_work_alone() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-retrack-index-{}", std::process::id()));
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

        retrack_file(
            &workspace,
            &dir,
            "a.txt",
            Some(&first.version.to_string()),
            RetrackOptions {
                only_index: true,
                ..RetrackOptions::default()
            },
        )
        .unwrap();

        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"two");
        assert_eq!(
            workspace
                .layout()
                .unwrap()
                .entry(first.id)
                .map(|entry| entry.version()),
            Some(*first.version.digest())
        );

        let layout = workspace.layout().unwrap();
        let cache = rorolala_workspace_analyze::Cache::read(
            &rorolala_workspace_analyze::cache_path(&dir, &layout),
        );
        assert!(
            cache
                .get(&rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap())
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_moves_back_one_version() {
        let dir = std::env::temp_dir().join(format!("rola-write-retrack-{}", std::process::id()));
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

        let back =
            retrack_file(&workspace, &dir, "a.txt", None, RetrackOptions::default()).unwrap();

        assert_eq!(back.version, first.version);
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let forked = retrack_file(
            &workspace,
            &dir,
            "a.txt",
            None,
            RetrackOptions {
                fork: true,
                only_index: true,
                ..RetrackOptions::default()
            },
        )
        .unwrap();
        assert_ne!(forked.id, first.id);
        assert_eq!(
            workspace
                .layout()
                .unwrap()
                .id_of(&rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap()),
            Some(forked.id)
        );

        let absent = rorolala_storage::Key::new([9; 32]).to_string();
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "a.txt",
                Some(&absent),
                RetrackOptions {
                    only_index: true,
                    ..RetrackOptions::default()
                }
            )
            .is_err()
        );

        fs::write(dir.join("b.txt"), b"other").unwrap();
        let other = track_file(
            &workspace,
            &dir,
            "b.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "a.txt",
                Some(&other.version.to_string()),
                RetrackOptions {
                    deny_jump: true,
                    ..RetrackOptions::default()
                }
            )
            .is_err()
        );

        fs::write(dir.join("a.txt"), b"dirty").unwrap();
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "a.txt",
                Some(&first.version.to_string()),
                RetrackOptions::default()
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vault_path_moves_back_one_version() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-retrack-vault-{}", std::process::id()));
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

        let retracked = retrack_vault_file(
            &vault,
            &dir,
            "a.txt",
            Some(&first.version.to_string()),
            RetrackOptions::default(),
        )
        .unwrap();

        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");
        assert_eq!(retracked.version, first.version);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Saying nothing is one version back, and a step count is how that is said as a target.
    #[test]
    fn one_step_back_is_the_default_and_the_word_for_it() {
        assert!(matches!(
            recording_of(None, &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Steps(1)))
        ));
        assert!(matches!(
            recording_of(Some("~1"), &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Steps(1)))
        ));
    }

    /// A step count is `~N`, a version number is digits, a hash is a hash, and anything left that a
    /// Layout may hold is a path of the Vault's own Layout.
    #[test]
    fn each_shape_is_read_as_the_target_it_is() {
        assert!(matches!(
            recording_of(Some("~3"), &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Steps(3)))
        ));
        assert!(matches!(
            recording_of(Some("~0"), &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Steps(0)))
        ));
        assert!(matches!(
            recording_of(Some("0"), &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Number(0)))
        ));
        assert!(matches!(
            recording_of(Some("12"), &[], Vec::new),
            Ok(Recording::Version(VersionTarget::Number(12)))
        ));
        assert!(matches!(
            recording_of(Some("art/hero.psd"), &[], Vec::new),
            Ok(Recording::Entry(EntryTarget::Upstream(path)))
                if path.as_str() == "art/hero.psd"
        ));

        let hex = "0f".repeat(32);
        let Ok(Recording::Version(VersionTarget::Hash(key))) =
            recording_of(Some(&hex), &[], Vec::new)
        else {
            panic!("a hash is read as a hash");
        };
        assert_eq!(key, Key::new([0x0f; 32]));
    }

    /// A `Uuid` names an entry, and is read as one before anything else is tried: it is also a path
    /// a Layout may hold, so reading it as one would send the run looking upstream for an entry this
    /// Layout may hold at no path.
    #[test]
    fn a_uuid_is_read_as_an_entry_before_it_is_read_as_a_path() {
        let id = Uuid::from_u128(7);

        assert!(matches!(
            recording_of(Some(&id.to_string()), &[], Vec::new),
            Ok(Recording::Entry(EntryTarget::Uuid(read))) if read == id
        ));
    }

    /// A local name is read before the shape it is spelled like, and a name that looks like a
    /// `Uuid` is still the name.
    #[test]
    fn a_local_name_is_read_before_a_uuid() {
        let id = Uuid::new_v4();
        let name = RefName::new(&id.to_string()).unwrap();
        let tree_ref = TreeRef {
            name,
            id,
            cached: [7; 32],
        };

        assert!(matches!(
            recording_of(Some(&id.to_string()), &[tree_ref], Vec::new),
            Ok(Recording::Entry(EntryTarget::Ref(read))) if read.id == id
        ));
    }

    /// The head of a hash is read against the versions there are: one match is that version, none
    /// is a version that is not here, and more than one is a question that needs more digits.
    #[test]
    fn a_head_is_read_against_the_versions_there_are() {
        let one = Key::new([0x0f; 32]);
        let mut digest = [0x0f; 32];
        digest[31] = 0x1f;
        let two = Key::new(digest);

        assert!(matches!(
            recording_of(Some("0f0f"), &[], || vec![one]),
            Ok(Recording::Version(VersionTarget::Hash(key))) if key == one
        ));
        assert!(matches!(
            recording_of(Some("0f0f"), &[], Vec::new),
            Err(TargetRefusal::NotAVersion)
        ));
        assert!(matches!(
            recording_of(Some("0f0f"), &[], || vec![one, two]),
            Err(TargetRefusal::AmbiguousHash { .. })
        ));
    }

    /// What is no target is refused, with a step count written with a dash refused for the spelling
    /// it is: the command line reads `-N` as a flag, so `~N` is the word for one.
    #[test]
    fn a_target_that_is_not_one_is_refused() {
        assert!(recording_of(Some("~"), &[], Vec::new).is_err());
        assert!(recording_of(Some("~x"), &[], Vec::new).is_err());
        assert!(recording_of(Some("+1"), &[], Vec::new).is_err());
        assert!(recording_of(Some(""), &[], Vec::new).is_err());
        assert!(matches!(
            recording_of(Some("-1"), &[], Vec::new),
            Err(TargetRefusal::DashNumber)
        ));
    }

    /// A word that is neither a whole hash nor the head of one names no hash at all, and one that is
    /// a whole hash is read on its own, without the versions being asked for.
    #[test]
    fn only_a_head_is_read_against_the_versions() {
        assert!(matches!(
            resolve_hash("not-a-hash", || panic!(
                "a word that is no hash asks for none"
            )),
            Err(HashMiss::Malformed)
        ));

        let whole = Key::new([0x2a; 32]).to_string();
        let read = resolve_hash(&whole, || panic!("a whole hash asks for none"));

        assert_eq!(read.ok(), Some(Key::new([0x2a; 32])));
    }

    /// Where two versions stand is read from the chains each is the top of: the same version, one
    /// behind the other on its own chain, or two chains that meet nowhere.
    #[test]
    fn the_relation_of_two_versions_is_read_from_their_chains() {
        let old = [1; 32];
        let cur = [3; 32];
        let other = [9; 32];
        let cur_chain = [[2; 32], old];
        let target_chain = [[8; 32], old];

        assert_eq!(relation(cur, cur, &[], &[]), Relation::Equal);
        assert_eq!(
            relation(cur, old, &cur_chain, &target_chain),
            Relation::Ahead
        );
        assert_eq!(relation(old, cur, &[], &target_chain), Relation::Behind);
        assert_eq!(
            relation(cur, other, &cur_chain, &[[7; 32]]),
            Relation::Apart
        );
    }

    /// What a change of `Uuid` does to the file is decided by how the two versions stand and by the
    /// flags the run gave: the same version or a later one keeps the file, an earlier one has its
    /// content written over it unless the record alone is asked for, and another chain is a jump
    /// unless the run refused one.
    #[test]
    fn what_a_change_of_uuid_does_to_the_file_follows_the_versions_and_the_flags() {
        assert_eq!(
            switch_action(Relation::Equal, false, false),
            Ok(SwitchAction::Keep)
        );
        assert_eq!(
            switch_action(Relation::Equal, true, true),
            Ok(SwitchAction::Keep)
        );
        assert_eq!(
            switch_action(Relation::Ahead, false, false),
            Ok(SwitchAction::Keep)
        );
        assert_eq!(
            switch_action(Relation::Ahead, true, true),
            Ok(SwitchAction::Keep)
        );

        // A version behind the one the entry records has its content written over the file: what
        // decides whether the file may be written is whether it stands as recorded, not the flag.
        assert_eq!(
            switch_action(Relation::Behind, false, false),
            Ok(SwitchAction::Content)
        );
        assert_eq!(
            switch_action(Relation::Behind, true, false),
            Ok(SwitchAction::Pointer)
        );
        assert_eq!(
            switch_action(Relation::Behind, true, true),
            Ok(SwitchAction::Pointer)
        );

        // Another chain is a jump, and a jump is what a run makes unless it asked not to.
        assert_eq!(
            switch_action(Relation::Apart, false, false),
            Ok(SwitchAction::Content)
        );
        assert_eq!(
            switch_action(Relation::Apart, true, false),
            Ok(SwitchAction::Pointer)
        );
        // A run that refused the jump is refused however else it was asked to go.
        assert_eq!(
            switch_action(Relation::Apart, false, true),
            Err(SwitchRefusal::NotOnChain)
        );
        assert_eq!(
            switch_action(Relation::Apart, true, true),
            Err(SwitchRefusal::NotOnChain)
        );
    }

    /// The entry a path comes to record holds what the entry it records holds, and is cut the way
    /// the path's own entry asked for: what is written is about the file, not about its `Uuid`.
    #[test]
    fn the_entry_recorded_holds_what_it_held_and_the_preference_of_the_old_one() {
        let source = MutableData::new(Some("bob".to_owned()), [2; 32], "upstream".to_owned())
            .with_preference(Some("upstream-policy".to_owned()));
        let old = MutableData::new(Some("alice".to_owned()), [1; 32], "mine".to_owned())
            .with_preference(Some("maya-binary".to_owned()));

        let data = switched_data(&source, &old, [5; 32]);

        assert_eq!(data.owner(), Some("bob"));
        assert_eq!(data.description(), "upstream");
        assert_eq!(data.version(), [5; 32]);
        assert_eq!(data.preference(), Some("maya-binary"));
    }

    /// A message carries its values where the caller put the placeholders, left to right.
    #[test]
    fn a_message_is_filled_where_its_placeholders_are() {
        assert_eq!(
            told("`{}` names a file, and `{}` is a tree", &["a.psd", "art"]),
            "`a.psd` names a file, and `art` is a tree"
        );
        assert_eq!(told("no placeholders", &["x"]), "no placeholders");
    }

    /// A JSON request reads what a caller can fill, and answers with the fields a C caller maps: the
    /// kind, the path, the version, the flags, and the `took` the Vaults handed over.
    #[test]
    fn a_json_request_retracks_one_path_and_answers_with_its_kind() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-retrack-json-{}", std::process::id()));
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

        // Nothing else is said: the bools are false, `record` is empty, and a run that needs no
        // Vault, account or store resolution beyond the Workspace's own still retracks. The file is
        // relative, which the request reads against the Workspace root rather than a process cwd.
        let request = RetrackInput {
            common: super::super::request::WriteCommon {
                workspace: dir.to_str().unwrap().to_owned(),
                ..Default::default()
            },
            file: "a.txt".to_owned(),
            record: String::new(),
            only_index: false,
            deny_jump: false,
            fork: false,
        };
        let answer = retrack_at(&request, &WriteProgress::new(), &Cancellation::new()).unwrap();

        assert_eq!(answer.kind(), "path");
        assert_eq!(answer.path(), "a.txt");
        assert_eq!(answer.version(), first.version.hex());
        assert!(answer.changed());
        assert!(answer.switched());
        assert!(!answer.forked());
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// What a run came to is written with the kind a caller branches on and with every field the
    /// command's result carries, so a number and a `Uuid` the run does not know are absent and not
    /// guessed, and a tree is told apart by its kind rather than by which fields happen to be there.
    #[test]
    fn what_a_retrack_came_to_is_written_with_its_kind_and_fields() {
        let moved = RetrackOutcome {
            record: Recorded::Path(RetrackedPath {
                path: "art/a.psd".to_owned(),
                version: "0f".repeat(32),
                number: Some(3),
                previous_number: Some(2),
                on_chain: true,
                changed: true,
                switched: false,
                from: None,
                to: None,
                forked: false,
            }),
            took: vec![("origin".to_owned(), 2)],
        };
        let answer = WriteRetrack::of(&moved);

        assert_eq!(answer.kind(), "path");
        assert_eq!(answer.path(), "art/a.psd");
        assert!(answer.number_present());
        assert_eq!(answer.number(), 3);
        assert!(answer.previous_number_present());
        assert_eq!(answer.previous_number(), 2);
        assert!(answer.on_chain());
        assert!(!answer.switched());
        assert_eq!(answer.from(), "");
        assert_eq!(answer.took_count(), 1);
        let took = answer.took_at(0).expect("the Vault is named");
        assert_eq!(took.vault(), "origin");
        assert_eq!(took.objects(), 2);

        let tree = RetrackOutcome {
            record: Recorded::Tree(RetrackedTree {
                id: Uuid::from_u128(7),
                path: "art".to_owned(),
                version: "0f".repeat(32),
            }),
            took: Vec::new(),
        };
        let answer = WriteRetrack::of(&tree);

        assert_eq!(answer.kind(), "tree");
        assert_eq!(answer.path(), "art");
        assert_eq!(answer.took_count(), 0);
        assert!(!answer.previous_number_present());
        assert!(!answer.on_chain());
    }

    /// A refusal of where the path stands is the failure a caller branches on: a path the Layout
    /// does not name is an invalid path, and every other one is a precondition on the run.
    #[test]
    fn a_refusal_of_the_path_is_the_failure_a_caller_branches_on() {
        assert!(matches!(
            refused(
                RetrackRefusal::NotRecorded {
                    path: "a.txt".to_owned(),
                },
                "",
            ),
            WriteError::InvalidPath { .. }
        ));
        assert!(matches!(
            refused(
                RetrackRefusal::Nothing {
                    path: "a.txt".to_owned(),
                },
                "",
            ),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(
                RetrackRefusal::Modified {
                    path: "a.txt".to_owned(),
                },
                "",
            ),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(
                RetrackRefusal::Merging {
                    path: "a.txt".to_owned(),
                    variant: "0f".to_owned(),
                },
                "",
            ),
            WriteError::Precondition { .. }
        ));
    }

    /// A tree that holds work and a jump off the chain are preconditions too, and so is a failure
    /// the run carries as itself.
    #[test]
    fn a_refusal_of_a_tree_or_a_step_is_a_precondition() {
        assert!(matches!(
            refused(
                RetrackRefusal::TreeDirty {
                    path: "art".to_owned(),
                },
                "",
            ),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(
                RetrackRefusal::Jump {
                    path: "a.txt".to_owned(),
                },
                "",
            ),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(RetrackRefusal::Target(TargetRefusal::NotATarget), ""),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(RetrackRefusal::Entry(EntryRefusal::NoVaultTracked), "x"),
            WriteError::Precondition { .. }
        ));
        assert!(matches!(
            refused(RetrackRefusal::Failed(WriteError::NoIndex), ""),
            WriteError::NoIndex
        ));
    }

    /// A refusal says what it refused, in the words a caller reads.
    #[test]
    fn a_refusal_says_what_it_refused() {
        assert_eq!(
            RetrackRefusal::NotRecorded {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "the Layout records no entry at a.txt"
        );
        assert_eq!(
            RetrackRefusal::Nothing {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "a.txt was never recorded"
        );
        assert_eq!(
            RetrackRefusal::Modified {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "a.txt has changes never recorded"
        );
        assert_eq!(
            RetrackRefusal::Merging {
                path: "a.txt".to_owned(),
                variant: "0f".to_owned(),
            }
            .to_string(),
            "a.txt has the variant 0f waiting"
        );
    }

    /// The rest of the refusals say what they refused as well, a tree and a jump included.
    #[test]
    fn the_other_refusals_say_what_they_refused() {
        assert_eq!(
            RetrackRefusal::TreeDirty {
                path: "art".to_owned(),
            }
            .to_string(),
            "art holds work never recorded"
        );
        assert_eq!(
            RetrackRefusal::Jump {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "a.txt would jump to another chain"
        );
        assert_eq!(
            RetrackRefusal::Target(TargetRefusal::DashNumber).to_string(),
            "a step count written with a dash is read as a flag"
        );
        assert_eq!(
            RetrackRefusal::Target(TargetRefusal::AmbiguousHash {
                candidates: vec!["0f".to_owned(), "1f".to_owned()],
            })
            .to_string(),
            "the hash names 0f, 1f"
        );
        assert_eq!(
            RetrackRefusal::Entry(EntryRefusal::Named {
                uuid: "0f".to_owned(),
                path: "b.txt".to_owned(),
            })
            .to_string(),
            "0f is recorded under b.txt"
        );
        assert_eq!(
            RetrackRefusal::Failed(WriteError::NoIndex).to_string(),
            WriteError::NoIndex.to_string()
        );
    }

    /// A target refusal names the chain it is outside and the way back it is not on, and an entry
    /// refusal names the Vault, the `Uuid` and the version a caller reads.
    #[test]
    fn a_target_and_an_entry_refusal_say_what_they_found() {
        assert_eq!(
            TargetRefusal::NotAVersion.to_string(),
            "the hash names no version"
        );
        assert_eq!(
            TargetRefusal::OutOfChain {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "the target is outside the chain a.txt is at"
        );
        assert_eq!(
            TargetRefusal::NotAncestor {
                path: "a.txt".to_owned(),
            }
            .to_string(),
            "the target is not on the way back from a.txt"
        );

        assert_eq!(
            EntryRefusal::NoVaultTracked.to_string(),
            "the Layout tracks no Vault"
        );
        assert_eq!(
            EntryRefusal::NotUpstream {
                vault: "origin".to_owned(),
            }
            .to_string(),
            "origin names no such path"
        );
        assert_eq!(
            EntryRefusal::UnknownUuid {
                uuid: "0f".to_owned(),
            }
            .to_string(),
            "nothing holds 0f"
        );
        assert_eq!(
            EntryRefusal::SameUuid {
                uuid: "0f".to_owned(),
            }
            .to_string(),
            "the path records 0f already"
        );
        assert_eq!(
            EntryRefusal::NoVersion {
                uuid: "0f".to_owned(),
            }
            .to_string(),
            "0f records no version"
        );
    }

    /// The small helpers read what they are given: a hash is written as hex, a chain names the
    /// hashes it holds, and an empty index names no version at all.
    #[test]
    fn the_helpers_answer_what_they_are_given() {
        assert_eq!(hex([1; 32]), Key::new([1; 32]).hex());
        assert!(matches!(
            internal("broken"),
            RetrackRefusal::Failed(WriteError::Internal { .. })
        ));
        assert_eq!(digests(&[]).len(), 0);
        assert_eq!(
            entry_written(&EntryTarget::Uuid(Uuid::from_u128(3))),
            Uuid::from_u128(3).to_string()
        );
        assert_eq!(
            entry_written(&EntryTarget::Upstream(
                rorolala_layout::LayoutPath::new("art").unwrap()
            )),
            "art"
        );
        assert_eq!(version_keys(None).len(), 0);
    }

    /// The rules a tree is read by are the Workspace's own, and a Workspace with none reads as
    /// none rather than as a failure.
    #[test]
    fn the_rules_of_a_tree_are_the_workspaces_own() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-rules-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        let rules = tree_rules(&workspace);
        assert!(!rules.is_ignore(std::path::Path::new("a.txt"), false));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path outside the Workspace and a target that is no version are refused before anything is
    /// read, and a fork beside a target names nothing the run could act on.
    #[test]
    fn a_path_or_a_target_the_run_cannot_use_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-refused-{}", std::process::id()));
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

        assert!(
            retrack_file(
                &workspace,
                &dir,
                "../outside.txt",
                None,
                RetrackOptions::default()
            )
            .is_err()
        );
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "missing.txt",
                None,
                RetrackOptions::default()
            )
            .is_err()
        );
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "a.txt",
                Some("not-a-hash"),
                RetrackOptions::default()
            )
            .is_err()
        );
        assert!(
            retrack_file(
                &workspace,
                &dir,
                "a.txt",
                Some("0f".repeat(32).as_str()),
                RetrackOptions {
                    fork: true,
                    ..RetrackOptions::default()
                }
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// The one-file C entry works for a Workspace and for a Vault, and answers what it wrote.
    #[test]
    fn a_one_file_retrack_crosses_the_abi() {
        let dir = std::env::temp_dir().join(format!("rola-cov-retrack-abi-{}", std::process::id()));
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

        let answer = retrack_file_at(
            &dir,
            "a.txt",
            &first.version.hex(),
            false,
            true,
            false,
            false,
        )
        .expect("the record moves");
        assert_eq!(answer.version(), first.version.to_string());

        let vault_dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-abi-vault-{}", std::process::id()));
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

        let answer = retrack_vault_file_at(
            &vault_dir,
            "a.txt",
            &first.version.hex(),
            false,
            true,
            false,
            false,
        )
        .expect("the record moves");
        assert_eq!(answer.version(), first.version.to_string());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&vault_dir);
    }

    /// A request that says two opposite things, and one the caller stopped, are refused before the
    /// Workspace is reached.
    #[test]
    fn a_request_that_says_two_opposite_things_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-request-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();

        let common = crate::write::request::WriteCommon {
            workspace: dir.display().to_string(),
            ..Default::default()
        };
        let fork = RetrackInput {
            common: common.clone(),
            file: "a.txt".to_owned(),
            record: "~1".to_owned(),
            only_index: false,
            deny_jump: false,
            fork: true,
        };
        let error = retrack_at(&fork, &WriteProgress::new(), &Cancellation::new())
            .expect_err("a fork names no target");
        assert!(matches!(error, WriteError::Precondition { .. }));

        let both = RetrackInput {
            common: crate::write::request::WriteCommon {
                force: true,
                ..common
            },
            file: "a.txt".to_owned(),
            record: String::new(),
            only_index: true,
            deny_jump: false,
            fork: false,
        };
        let error = retrack_at(&both, &WriteProgress::new(), &Cancellation::new())
            .expect_err("the two flags disagree");
        assert!(matches!(error, WriteError::Precondition { .. }));

        let cancellation = Cancellation::new();
        cancellation.cancel();
        let stopped = RetrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                ..Default::default()
            },
            file: "a.txt".to_owned(),
            record: String::new(),
            only_index: false,
            deny_jump: false,
            fork: false,
        };
        let error = retrack_at(&stopped, &WriteProgress::new(), &cancellation)
            .expect_err("the run was asked to stop");
        assert!(matches!(error, WriteError::Cancelled));

        let _ = fs::remove_dir_all(&dir);
    }

    /// Two paths may record one version: a retrack moves the record of the path it names, and the
    /// version it moves to is free to be one another path already records. Only a `Uuid` is unique in
    /// a Layout, which is why a switch to another entry's `Uuid` is the refusal beside this one.
    #[test]
    fn two_paths_may_record_the_same_version() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-shared-{}", std::process::id()));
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
        fs::write(dir.join("b.txt"), b"other").unwrap();
        let second = track_file(
            &workspace,
            &dir,
            "b.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();
        assert_ne!(first.version, second.version);

        let request = RetrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                ..Default::default()
            },
            file: "b.txt".to_owned(),
            record: first.version.hex(),
            only_index: true,
            deny_jump: false,
            fork: false,
        };
        let answer = retrack_at(&request, &WriteProgress::new(), &Cancellation::new())
            .expect("the record of b.txt moves to the version a.txt records");
        assert!(answer.changed());
        assert_eq!(answer.version(), first.version.hex());

        // Both entries stand on one version, and each keeps its own `Uuid`.
        let layout = workspace.layout().unwrap();
        let at = layout
            .id_of(&rorolala_layout::LayoutPath::new("a.txt").unwrap())
            .unwrap();
        let other = layout
            .id_of(&rorolala_layout::LayoutPath::new("b.txt").unwrap())
            .unwrap();
        assert_ne!(at, other);
        assert_eq!(layout.entry(at).unwrap().version(), *first.version.digest());
        assert_eq!(
            layout.entry(other).unwrap().version(),
            *first.version.digest()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// The entry a target names is refused when this Layout already names it under another path.
    #[test]
    fn an_entry_named_under_another_path_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-named-{}", std::process::id()));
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
        fs::write(dir.join("b.txt"), b"other").unwrap();
        let other = track_file(
            &workspace,
            &dir,
            "b.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();

        let request = RetrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                ..Default::default()
            },
            file: "a.txt".to_owned(),
            record: other.id.to_string(),
            only_index: true,
            deny_jump: false,
            fork: false,
        };
        let error = retrack_at(&request, &WriteProgress::new(), &Cancellation::new())
            .expect_err("the entry is named elsewhere");
        assert!(matches!(error, WriteError::Precondition { .. }));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A Workspace holding one tree at `tree`, with `one` in `a.txt`, and a key file that lets a
    /// recording act as `alice` without signing anything.
    fn tree_workspace(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-retrack-{tag}-{}", std::process::id()));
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

    /// Records the tree `name` as its work stands, and answers the version the Layout names.
    fn record_tree(dir: &std::path::Path, name: &str) -> [u8; 32] {
        let workspace = Workspace::locate(dir).expect("the Workspace is there");
        stage_paths(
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

        let workspace = Workspace::locate(dir).expect("the Workspace is there");
        let layout = workspace.layout().expect("the Layout is there");
        let path = rorolala_layout::LayoutPath::new(name).expect("a path a Layout names");
        let id = layout.id_of(&path).expect("the tree is recorded");

        layout.entry(id).expect("the entry is there").version()
    }

    /// A request that retracks the tree `tree`.
    fn tree_request(
        dir: &std::path::Path,
        record: &str,
        only_index: bool,
        force: bool,
        fork: bool,
    ) -> RetrackInput {
        RetrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                force,
                ..Default::default()
            },
            file: "tree".to_owned(),
            record: record.to_owned(),
            only_index,
            deny_jump: false,
            fork,
        }
    }

    /// A tree is one Layout entry: moving it back a version puts the work back from the structure
    /// the version holds, the whole tree and not a file at a path.
    #[test]
    fn a_tree_moves_back_a_version_with_its_work() {
        let dir = tree_workspace("tree-back");
        let first = record_tree(&dir, "tree");
        fs::write(dir.join("tree/a.txt"), b"two").unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        stage_paths(
            &workspace,
            &dir.join("tree"),
            "",
            &["a.txt".to_owned()],
            false,
        )
        .unwrap();
        record_tree(&dir, "tree");

        let request = tree_request(&dir, "~1", false, false, false);
        let answer = retrack_at(&request, &WriteProgress::new(), &Cancellation::new())
            .expect("the tree moves back");

        assert_eq!(answer.kind(), "tree");
        assert_eq!(answer.path(), "tree");
        assert_eq!(answer.version(), Key::new(first).hex());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");

        let _ = fs::remove_dir_all(&dir);
    }

    /// Work the tree never recorded is not written over unless the run was forced to, and forcing
    /// it is what moves the record and the work together.
    #[test]
    fn a_tree_with_work_is_refused_until_it_is_forced() {
        let dir = tree_workspace("tree-dirty");
        let first = record_tree(&dir, "tree");
        fs::write(dir.join("tree/a.txt"), b"two").unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        stage_paths(
            &workspace,
            &dir.join("tree"),
            "",
            &["a.txt".to_owned()],
            false,
        )
        .unwrap();
        let second = record_tree(&dir, "tree");

        // Back to the first version, so the work is clean, and then changed without being recorded.
        let back = tree_request(&dir, &Key::new(first).hex(), false, false, false);
        retrack_at(&back, &WriteProgress::new(), &Cancellation::new())
            .expect("the tree moves back");
        fs::write(dir.join("tree/a.txt"), b"dirty").unwrap();

        let forced = tree_request(&dir, &Key::new(second).hex(), false, true, false);
        let refused = tree_request(&dir, &Key::new(second).hex(), false, false, false);
        let error = retrack_at(&refused, &WriteProgress::new(), &Cancellation::new())
            .expect_err("the tree holds work");
        assert!(matches!(error, WriteError::Precondition { .. }));

        retrack_at(&forced, &WriteProgress::new(), &Cancellation::new())
            .expect("a forced run writes over the work");
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"two");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A fork gives the tree a fresh `Uuid` holding what it records now, and the mark follows so a
    /// reading pairs the directory with the entry rather than a loss and a gain.
    #[test]
    fn a_tree_is_forked_with_what_it_records() {
        let dir = tree_workspace("tree-fork");
        let first = record_tree(&dir, "tree");
        let workspace = Workspace::locate(&dir).unwrap();
        let path = rorolala_layout::LayoutPath::new("tree").unwrap();
        let old = workspace
            .layout()
            .unwrap()
            .id_of(&path)
            .expect("the tree is named");

        let request = tree_request(&dir, "", false, false, true);
        let answer = retrack_at(&request, &WriteProgress::new(), &Cancellation::new())
            .expect("the tree forks");

        assert_eq!(answer.kind(), "tree");
        assert_eq!(answer.version(), Key::new(first).hex());
        let now = workspace
            .layout()
            .unwrap()
            .id_of(&path)
            .expect("the tree is named");
        assert_ne!(now, old);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree whose record alone moves leaves the work as it stands, and a short hash names the
    /// version it is the head of.
    #[test]
    fn a_tree_record_moves_alone_and_a_short_hash_names_it() {
        let dir = tree_workspace("tree-index");
        let first = record_tree(&dir, "tree");
        fs::write(dir.join("tree/a.txt"), b"two").unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        stage_paths(
            &workspace,
            &dir.join("tree"),
            "",
            &["a.txt".to_owned()],
            false,
        )
        .unwrap();
        record_tree(&dir, "tree");

        let short = &Key::new(first).hex()[..8];
        let request = tree_request(&dir, short, true, false, false);
        let answer = retrack_at(&request, &WriteProgress::new(), &Cancellation::new())
            .expect("the record moves alone");

        assert_eq!(answer.version(), Key::new(first).hex());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"two");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path inside a tree names the tree, since that is the entry the Layout has, and a path in
    /// no tree names none.
    #[test]
    fn a_path_names_the_tree_it_sits_in() {
        let dir = tree_workspace("tree-above");
        record_tree(&dir, "tree");
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();

        let inside = rorolala_layout::LayoutPath::new("tree/a.txt").unwrap();
        assert_eq!(
            tree_above(&layout, &inside).map(|path| path.as_str().to_owned()),
            Some("tree".to_owned())
        );
        let outside = rorolala_layout::LayoutPath::new("nothing.txt").unwrap();
        assert!(tree_above(&layout, &outside).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    /// The root is itself when its entry is a tree, and no tree when it is not.
    #[test]
    fn the_root_is_a_tree_when_its_entry_is_one() {
        let dir = tree_workspace("tree-above-root");
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let id = Uuid::new_v4();
        let mut batch = layout.batch();
        batch
            .create_file(
                id,
                MutableData::new(None, [1; 32], String::new())
                    .with_kind(rorolala_layout::EntryKind::Tree),
                &rorolala_layout::LayoutPath::root(),
            )
            .unwrap();
        batch.commit().unwrap();

        assert_eq!(
            tree_above(&layout, &rorolala_layout::LayoutPath::root())
                .map(|path| path.as_str().to_owned()),
            Some(String::new())
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// What a retrack came to says which `Uuid`s it moved between, and that it forked the entry.
    #[test]
    fn what_a_retrack_came_to_knows_the_uuid_it_moved_between() {
        let moved = RetrackOutcome {
            record: Recorded::Path(RetrackedPath {
                path: "art/a.psd".to_owned(),
                version: "0f".repeat(32),
                number: None,
                previous_number: None,
                on_chain: false,
                changed: true,
                switched: false,
                from: Some(Uuid::from_u128(1).to_string()),
                to: Some(Uuid::from_u128(2).to_string()),
                forked: true,
            }),
            took: Vec::new(),
        };
        let answer = WriteRetrack::of(&moved);

        assert_eq!(answer.from(), Uuid::from_u128(1).to_string());
        assert_eq!(answer.to(), Uuid::from_u128(2).to_string());
        assert!(answer.forked());
        assert!(!answer.number_present());
        assert!(!answer.previous_number_present());
        assert!(!answer.on_chain());
        assert!(answer.took_at(0).is_none());
    }

    /// Records `file` inside the test's tree as a place of it, answering the version, the `Uuid` and
    /// the projection the place now holds.
    fn record_entry(
        dir: &std::path::Path,
        file: &str,
        content: &[u8],
        text: &str,
    ) -> ([u8; 32], Uuid, Key) {
        fs::write(dir.join(file), content).unwrap();

        let request = TrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                ..Default::default()
            },
            files: vec![file.to_owned()].into(),
            replace: false,
            policy: String::new(),
            include_ignored: false,
        };
        let progress = WriteProgress::new();
        let cancellation = Cancellation::new();
        let planned = track_plan_at(&request, &progress, &cancellation).expect("the place plans");
        let subject = planned.subject_at(0).expect("the place is a subject");
        let agreed = vec![TrackAgreed {
            path: subject.path(),
            digest: subject.digest(),
        }];
        let messages = vec![TrackMessage {
            path: subject.path(),
            text: text.to_owned(),
        }];
        track_apply_at(&request, &agreed, &messages, &progress, &cancellation)
            .expect("the place records");

        let at = file.strip_prefix("tree/").unwrap_or(file);
        let record = staged_entry(dir, at);

        (record.version(), record.id(), *record.projection())
    }

    /// The record the tree's staging area holds at `at`.
    fn staged_entry(dir: &std::path::Path, at: &str) -> EntryRecord {
        Tree::open(dir, &dir.join("tree"))
            .expect("the tree is there")
            .staging()
            .structure()
            .expect("the staging reads")
            .expect("the staging holds the structure")
            .entry(at)
            .expect("the place is staged")
            .record()
            .expect("the place records")
            .clone()
    }

    /// The entry changes the tree's staging area holds.
    fn staged_updates(dir: &std::path::Path) -> Vec<EntryUpdate> {
        Tree::open(dir, &dir.join("tree"))
            .expect("the tree is there")
            .staging()
            .entry_updates()
            .expect("the entry changes read")
    }

    /// A request that retracks the place `file` of the test's tree.
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "each flag is one retrack choice the test spells on its own"
    )]
    fn entry_request(
        dir: &std::path::Path,
        file: &str,
        record: &str,
        only_index: bool,
        force: bool,
        deny_jump: bool,
        fork: bool,
    ) -> RetrackInput {
        RetrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                force,
                ..Default::default()
            },
            file: file.to_owned(),
            record: record.to_owned(),
            only_index,
            deny_jump,
            fork,
        }
    }

    /// A place a tree holds moves back a version with its work, and the staging area names the
    /// version it moved to.
    #[test]
    fn a_place_of_a_tree_moves_back_a_version() {
        let dir = tree_workspace("entry-back");
        let (first, _, projection) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let (second, _, _) = record_entry(&dir, "tree/a.txt", b"two", "second");
        assert_ne!(first, second);
        let _ = record_tree(&dir, "tree");

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("the place moves back");

        assert_eq!(answer.kind(), "path");
        assert_eq!(answer.path(), "tree/a.txt");
        assert_eq!(answer.version(), Key::new(first).hex());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");

        let record = staged_entry(&dir, "a.txt");
        assert_eq!(record.version(), first);
        assert_eq!(record.projection(), &projection);
        assert!(matches!(
            staged_updates(&dir).as_slice(),
            [EntryUpdate::Version { path, old, new, .. }]
                if path == "a.txt" && *old == second && *new == first
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A run that moves the record alone leaves the work as it stands.
    #[test]
    fn only_index_moves_a_place_and_leaves_its_work() {
        let dir = tree_workspace("entry-index");
        let (first, _, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        record_entry(&dir, "tree/a.txt", b"two", "second");

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", true, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("the place moves back");

        assert!(!answer.switched());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"two");
        assert_eq!(staged_entry(&dir, "a.txt").version(), first);

        let _ = fs::remove_dir_all(&dir);
    }

    /// Work the place never recorded is not written over unless the run was forced to.
    #[test]
    fn a_place_with_work_is_refused_until_it_is_forced() {
        let dir = tree_workspace("entry-dirty");
        let (first, _, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let (second, _, _) = record_entry(&dir, "tree/a.txt", b"two", "second");
        fs::write(dir.join("tree/a.txt"), b"dirty").unwrap();

        let error = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("the place holds work");
        assert!(matches!(error, WriteError::Precondition { .. }));

        retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, true, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("a forced run writes over the work");

        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");
        assert_eq!(staged_entry(&dir, "a.txt").version(), first);
        assert_ne!(first, second);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A fork gives the place a fresh `Uuid`, holding the version it records now.
    #[test]
    fn a_place_is_forked_with_what_it_records() {
        let dir = tree_workspace("entry-fork");
        let (version, id, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let _ = record_tree(&dir, "tree");

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "", true, false, false, true),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("the place forks");

        assert!(answer.forked());
        assert_eq!(answer.from(), id.to_string());
        assert_ne!(answer.to(), id.to_string());

        let record = staged_entry(&dir, "a.txt");
        assert_eq!(record.version(), version);
        assert_eq!(record.id().to_string(), answer.to());

        let forked = answer.to();
        assert!(matches!(
            staged_updates(&dir).as_slice(),
            [EntryUpdate::Uuid { old: Some(was), new, .. }]
                if *was == id && new.to_string() == forked
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A place records the entry a `Uuid` names, and a chain the place is not on is a jump a run
    /// refuses only when it asked to stay on the chain.
    #[test]
    fn a_place_records_the_entry_a_uuid_names() {
        let dir = tree_workspace("entry-switch");
        let (_, id, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        record_entry(&dir, "tree/a.txt", b"two", "second");
        let _ = record_tree(&dir, "tree");

        fs::write(dir.join("other.txt"), b"other").unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let other = track_file(
            &workspace,
            &dir,
            "other.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();

        let error = retrack_at(
            &entry_request(
                &dir,
                "tree/a.txt",
                &other.id.to_string(),
                false,
                false,
                true,
                false,
            ),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("the two chains meet nowhere");
        assert!(matches!(error, WriteError::Precondition { .. }));

        let answer = retrack_at(
            &entry_request(
                &dir,
                "tree/a.txt",
                &other.id.to_string(),
                false,
                false,
                false,
                false,
            ),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("the place records the entry");

        assert_eq!(answer.from(), id.to_string());
        assert_eq!(answer.to(), other.id.to_string());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"other");

        let record = staged_entry(&dir, "a.txt");
        assert_eq!(record.id(), other.id);
        assert_eq!(record.version(), *other.version.digest());
        assert!(matches!(
            staged_updates(&dir).as_slice(),
            [EntryUpdate::Uuid { old: Some(was), new, .. }]
                if *was == id && *new == other.id
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree position's `Uuid` that no Layout entry names is still a target a Layout path can switch
    /// to, and the Layout path takes the position's version.
    #[test]
    fn a_layout_path_switches_to_a_tree_only_uuid() {
        let dir = tree_workspace("uuid-tree-only");
        let (position_version, position_id, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let _ = record_tree(&dir, "tree");
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("other.txt"), b"other").unwrap();
        let other = track_file(
            &workspace,
            &dir,
            "other.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();
        assert_ne!(other.id, position_id);

        let answer = retrack_at(
            &entry_request(
                &dir,
                "other.txt",
                &position_id.to_string(),
                false,
                false,
                false,
                false,
            ),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("the Layout path records the tree position's entry");

        assert_eq!(answer.from(), other.id.to_string());
        assert_eq!(answer.to(), position_id.to_string());
        let layout = workspace.layout().unwrap();
        let path = rorolala_layout::LayoutPath::new("other.txt").unwrap();
        let id = layout.id_of(&path).unwrap();
        assert_eq!(id, position_id);
        assert_eq!(layout.entry(id).unwrap().version(), position_version);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A Layout file path cannot record a tree position's `Uuid` when the target is a tree.
    #[test]
    fn a_layout_path_cannot_switch_to_a_tree_target() {
        let dir = tree_workspace("uuid-tree-target");
        let _ = record_tree(&dir, "tree");
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("other.txt"), b"other").unwrap();
        let other = track_file(
            &workspace,
            &dir,
            "other.txt",
            "alice",
            "other",
            TrackOptions::default(),
        )
        .unwrap();

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let store = workspace.storage_set().unwrap();
        let nodes = TreeNodes::from_structure(&TreeStructure::empty()).unwrap();
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }
        let projection = nodes.root();
        let target = Uuid::from_u128(900);
        let record = EntryRecord::of(
            target,
            &MutableData::new(
                Some("alice".to_owned()),
                *other.version.digest(),
                String::new(),
            )
            .with_kind(EntryKind::Tree),
            projection,
        )
        .unwrap();
        let staged = TreeStructure::build(None, [TreeEntry::entry("sub", record)]).unwrap();
        Staging::new(&dir.join("tree"))
            .write_structure(&staged)
            .unwrap();

        let error = retrack_at(
            &entry_request(
                &dir,
                "other.txt",
                &target.to_string(),
                false,
                false,
                false,
                false,
            ),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("a file path cannot record a tree target");
        assert!(
            matches!(error, WriteError::Precondition { .. }),
            "{error:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A file position whose work is missing restores the target version without `--force`, the
    /// way a missing Layout path does.
    #[test]
    fn a_missing_place_restores_its_target_version() {
        let dir = tree_workspace("entry-missing");
        let (first, _, projection) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let (second, _, _) = record_entry(&dir, "tree/a.txt", b"two", "second");
        let _ = record_tree(&dir, "tree");
        fs::remove_file(dir.join("tree/a.txt")).unwrap();

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("a missing place moves back and restores its work");

        assert_eq!(answer.version(), Key::new(first).hex());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");
        let record = staged_entry(&dir, "a.txt");
        assert_eq!(record.version(), first);
        assert_eq!(record.projection(), &projection);
        assert!(matches!(
            staged_updates(&dir).as_slice(),
            [EntryUpdate::Version { path, old, new, .. }]
                if path == "a.txt" && *old == second && *new == first
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    /// A missing place moved by `--only-index` still leaves the work alone.
    #[test]
    fn a_missing_place_moves_by_index_only_without_writing_work() {
        let dir = tree_workspace("entry-missing-index");
        let (first, _, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        record_entry(&dir, "tree/a.txt", b"two", "second");
        fs::remove_file(dir.join("tree/a.txt")).unwrap();

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", true, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("a missing place moves by index alone");

        assert!(!answer.switched());
        assert_eq!(staged_entry(&dir, "a.txt").version(), first);
        assert!(!dir.join("tree/a.txt").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree position's retrack respects a pending merge, and a forced run ends it.
    #[test]
    fn a_place_of_a_tree_respects_a_pending_merge() {
        let dir = tree_workspace("entry-merging");
        let (first, id, _) = record_entry(&dir, "tree/a.txt", b"one", "first");
        let (second, _, _) = record_entry(&dir, "tree/a.txt", b"two", "second");
        assert_ne!(first, second);

        let variant = [0xab; 32];
        let mut merging = Merging::read(&dir);
        merging.push(Pending::new(id, variant, None));
        merging.write(&dir).unwrap();

        let expect_merging = |error: WriteError, what: &str| match error {
            WriteError::Precondition { reason, .. } => {
                assert!(reason.contains("waiting"), "{what}: {reason}");
            }
            other => panic!("{what}: {other:?}"),
        };

        let error = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("a pending merge refuses a version move");
        expect_merging(error, "~1");

        let error = retrack_at(
            &entry_request(&dir, "tree/a.txt", "", true, false, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("a pending merge refuses an index-only move");
        expect_merging(error, "only-index");

        let error = retrack_at(
            &entry_request(&dir, "tree/a.txt", "", false, false, false, true),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect_err("a pending merge refuses a fork");
        expect_merging(error, "fork");

        let merging = Merging::read(&dir);
        assert_eq!(merging.at(id), Some(&Pending::new(id, variant, None)));
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"two");
        assert_eq!(staged_entry(&dir, "a.txt").version(), second);

        let answer = retrack_at(
            &entry_request(&dir, "tree/a.txt", "~1", false, true, false, false),
            &WriteProgress::new(),
            &Cancellation::new(),
        )
        .expect("a forced run ends the merge");

        assert_eq!(answer.version(), Key::new(first).hex());
        assert!(Merging::read(&dir).at(id).is_none());
        assert_eq!(fs::read(dir.join("tree/a.txt")).unwrap(), b"one");
        assert_eq!(staged_entry(&dir, "a.txt").version(), first);

        let _ = fs::remove_dir_all(&dir);
    }
}
