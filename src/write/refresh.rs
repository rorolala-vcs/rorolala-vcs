//! Refreshing the entries a tree records: the versions a Vault holds now, written where they stand.
//!
//! A tree records a version per position, and a Vault moves those versions forward without the tree
//! hearing about it. A refresh reads the copy of the Vault's Layout the last fetch left here, and for
//! every position whose version moved it brings the content in, writes it where the position stands,
//! and records the version it pins now. A position whose work was changed here is reported and left
//! alone: what a person changed is not a refresh's to overwrite.
//!
//! A position pinning a tree is refreshed from its own inside: what the version holds is read as a
//! structure of its own, and an entry changed there is written as a version of that structure, then
//! of the one that pins it, outward. That takes an account, since a version names who made it.

use std::fs;
use std::path::{Path, PathBuf};

use rorolala_storage::{Blake3Hash, Key, StorageSet};
use rorolala_tree::{EntryRecord, MAX_DEPTH, Tree, TreeReader, TreeStructure, read_storage};
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_utils_progress::Progress;
use uuid::Uuid;

use crate::auth::Account;
use crate::fetch::Sources;
use crate::ignore::IgnoreRuleSet;
use crate::layout::{Layout, MutableData};
use crate::vcs::VCSIndex;
use crate::workspace::Workspace;
use crate::write::WriteError;
use crate::write::bring::{pull_index, write_worktree};
use crate::write::entry::{self, Located, Position, Scope};
use crate::write::layout::cached_copy;
use crate::write::request::Common;
use crate::write::storage::extract_file;

/// The words a version the refresh makes says.
///
/// A refresh writes versions nobody was asked about, so what they say is the same for every one of
/// them rather than a message an editor would have written.
const MESSAGE: &str = "refresh entries";

/// What a refresh did.
#[derive(Debug, Clone, Default)]
pub struct Refreshed {
    /// The tree, as a person knows it, `.` when it is the Workspace root.
    pub tree: String,
    /// The positions it wrote, by their path in the tree.
    pub updated: Vec<String>,
    /// The positions whose work is modified here, left as they stand.
    pub blocked: Vec<String>,
    /// The positions the Vault's copy names no version for.
    pub unknown: Vec<String>,
}

impl Refreshed {
    /// Whether every position was already at the version the Vault holds.
    #[must_use]
    pub const fn current(&self) -> bool {
        self.updated.is_empty() && self.blocked.is_empty() && self.unknown.is_empty()
    }
}

/// The parts a refresh reads and writes through, opened once for every tree a run brings forward.
///
/// A sync that brings entries down moves the Layout and not the trees holding them, so it
/// refreshes each tree the Layout names afterwards. Opening the Workspace, the Layout, the index,
/// the store, the Vault's copy, the sources and one runtime for the whole run is what keeps a
/// Layout with many trees from paying that fixed cost once per tree.
pub struct RefreshParts<'a> {
    /// The Workspace the trees stand in.
    pub workspace: &'a Workspace,
    /// The Layout the run is about.
    pub layout: &'a Layout,
    /// The index the versions are read through.
    pub index: &'a VCSIndex,
    /// The store the content and the tree nodes are read from.
    pub store: &'a StorageSet,
    /// The copy of the Vault's Layout the versions are read from.
    pub copy: &'a Layout,
    /// The account a version is made as, when the run acts as one.
    pub account: Option<&'a Account>,
    /// The Vaults a version or its content may be asked of, when a run can reach one.
    pub sources: Option<&'a Sources<'a>>,
    /// The runtime the asynchronous reads and exchanges wait on.
    pub runtime: &'a tokio::runtime::Runtime,
    /// The fields every write request carries, for the exchange that brings a version here.
    pub common: &'a Common,
    /// What the exchanges say about themselves while they run.
    pub progress: &'a Progress,
}

/// Refreshes every tree at `trees`, answering what each came to.
///
/// `trees` are absolute paths to tree directories, the Workspace root for the root tree. A tree
/// whose positions all already stand at the versions the copy holds is answered with an empty
/// report without a work-tree scan; only a tree with a position to bring forward reads the work
/// modified here.
///
/// # Errors
///
/// Each result is [`WriteError::NotATree`] when the path names no tree, and otherwise what a tree
/// that cannot be read or written fails with, see [`RefreshRequest::run`]. Cancellation stops a
/// tree between two positions, which leaves a [`WriteError::Cancelled`] in its place.
pub fn refresh_many(
    parts: &RefreshParts<'_>,
    trees: &[PathBuf],
    cancellation: &crate::write::Cancellation,
) -> Vec<Result<Refreshed, WriteError>> {
    let root = normalize(parts.workspace.get_root());

    trees
        .iter()
        .map(|at| {
            let tree = Tree::locate(&root, at).map_err(|_| WriteError::NotATree {
                path: at.display().to_string(),
            })?;

            refresh_tree(parts, &tree, cancellation)
        })
        .collect()
}

/// Refreshes one located tree against the copy and answers what it wrote and left alone.
fn refresh_tree(
    parts: &RefreshParts<'_>,
    tree: &Tree,
    cancellation: &crate::write::Cancellation,
) -> Result<Refreshed, WriteError> {
    // A stop that arrived before the tree was reached leaves it unread, as the position walk would
    // have: the fast path below returns before that walk, so the check cannot live only there.
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    let scope = Scope {
        workspace: parts.workspace,
        layout: parts.layout,
        index: parts.index,
        store: parts.store,
        runtime: parts.runtime,
    };
    let mut report = Refreshed {
        tree: shown(tree),
        ..Refreshed::default()
    };
    let structure = entry::base_structure(&scope, tree)?;

    // A tree whose positions all stand at the copy's versions has nothing to write, and the work
    // scan `tree.status` pays for is only needed to tell which differing positions are modified.
    // The probe carries no modified paths because the fast path never asks about one.
    let probe = Ctx {
        scope: &scope,
        copy: parts.copy,
        tree,
        common: parts.common,
        account: parts.account,
        sources: parts.sources,
        modified: &[],
        progress: parts.progress,
    };
    let mut seen = Vec::new();
    if current(&probe, &structure, &mut seen) {
        // A stop that arrived while the positions were compared must not read as a clean run.
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        return Ok(report);
    }

    // A path of the tree whose work differs from what the tree staged is one the refresh leaves
    // as it stands: what was written there is the person's, not the Vault's.
    let status = parts
        .runtime
        .block_on(tree.status(
            parts.layout,
            parts.index,
            parts.store,
            IgnoreRuleSet::empty(),
            false,
        ))
        .map_err(|error| tree_failure(&error))?;
    let modified: Vec<String> = status
        .unstaged
        .iter()
        .map(|change| change.path.clone())
        .collect();

    let ctx = Ctx {
        modified: &modified,
        ..probe
    };
    let mut walk = Walk {
        ctx: &ctx,
        report: &mut report,
        seen: Vec::new(),
        cancellation,
    };
    refresh_structure(&mut walk, &structure, "", true)?;

    Ok(report)
}

/// The head version a position is refreshed to: the entry the local Layout names at a path, or the
/// fetched copy of the Vault's Layout when the local Layout names no path for the `Uuid`.
fn wanted_of(ctx: &Ctx<'_, '_>, id: Uuid) -> Option<MutableData> {
    if ctx.scope.layout.path_of(id).is_some() {
        ctx.scope.layout.entry(id)
    } else {
        ctx.copy.entry(id)
    }
}

/// Whether every position `structure` holds stands at the version the copy holds, and everything a
/// position pinning a tree projects to does too.
///
/// This is what lets a refresh of a tree with nothing to bring forward skip the work-tree scan:
/// only a tree with a position that differs needs to know which work was changed here. A position
/// the copy names nothing for, a projection that cannot be read, or a walk that would revisit a
/// projection or pass `MAX_DEPTH` is answered as not current, so the full refresh reports the
/// `unknown` or `blocked` position it has a word for rather than this check swallowing it.
fn current(ctx: &Ctx<'_, '_>, structure: &TreeStructure, seen: &mut Vec<Key>) -> bool {
    for entry in structure.entries() {
        let Some(record) = entry.record() else {
            continue;
        };
        let Some(wanted) = wanted_of(ctx, record.id()) else {
            return false;
        };

        if record.is_tree() {
            let projection = *record.projection();
            if seen.contains(&projection) || seen.len() >= MAX_DEPTH {
                return false;
            }

            let Ok(inner) = read_structure(ctx, projection) else {
                return false;
            };
            seen.push(projection);
            let inside = current(ctx, &inner, seen);
            seen.pop();
            if !inside {
                return false;
            }
        }

        if wanted.version() != record.version() {
            return false;
        }
    }

    true
}

/// A tree whose entries are brought to the versions the Vault holds.
#[derive(Debug, Clone)]
pub struct RefreshRequest {
    /// The fields every write request carries.
    common: Common,
    /// The tree as a path, absolute or relative to the Workspace root; empty for the root itself.
    tree: String,
}

impl RefreshRequest {
    /// The request a run makes for the tree at `tree`.
    #[must_use]
    pub const fn new(common: Common, tree: String) -> Self {
        Self { common, tree }
    }

    /// Refreshes the tree, answering what it wrote and what it left alone.
    ///
    /// The tree's own version is not committed here: what a commit records is still the run that
    /// names the tree's root. A position inside a tree a version pins is written as a version of
    /// that structure, which is what makes refreshing one take an account.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::NoWorkspace`], [`WriteError::NoLayout`] or [`WriteError::NoIndex`] when
    /// the request names none, [`WriteError::NotATree`] when the tree is not one,
    /// [`WriteError::NoTrack`] when the Layout tracks no Vault, [`WriteError::NotCached`] when the
    /// Vault's Layout was never fetched here, [`WriteError::NoAccount`] when a version has to be
    /// asked for or made and the run acts as none, and [`WriteError::Tree`], [`WriteError::Storage`],
    /// [`WriteError::Index`], [`WriteError::Layout`], [`WriteError::Action`] or [`WriteError::Io`]
    /// when a structure, a node, a version, a staging area, an exchange or a file cannot be read or
    /// written.
    pub fn run(
        &self,
        progress: &Progress,
        cancellation: &crate::write::Cancellation,
    ) -> Result<Refreshed, WriteError> {
        let workspace = self.common.workspace()?;
        let layout = self.common.layout(&workspace)?;
        let index = self.common.index(&workspace)?;
        let store = self.common.store(&workspace)?;
        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        let root = normalize(workspace.get_root());
        let given = Path::new(&self.tree);
        let at = if self.tree.is_empty() {
            root.clone()
        } else if given.is_absolute() {
            given.to_path_buf()
        } else {
            normalize(&root.join(given))
        };

        // The tree is named before the Vault's copy is opened: a path that names no tree is a
        // failure about the path, and a Workspace whose copy is not here is not what makes it one.
        Tree::locate(&root, &at).map_err(|_| WriteError::NotATree {
            path: at.display().to_string(),
        })?;

        // What a refresh reads the versions out of: the copy of the Vault's own Layout a fetch left
        // here. A Workspace that tracks nothing, or was never fetched, has nothing to read against.
        let vault = workspace
            .layout_track()
            .map_err(|error| WriteError::Layout {
                reason: error.to_string(),
            })?
            .ok_or(WriteError::NoTrack)?;
        let copy = cached_copy(&workspace, &vault)
            .map_err(|error| layout_failure(&error))?
            .ok_or(WriteError::NotCached)?;

        let account = self.common.account(&workspace).ok();
        let candidates = self.common.candidates(&workspace).unwrap_or_default();
        let sources = account.as_ref().and_then(|account| {
            Sources::new(&workspace, account, candidates, self.common.offline)
                .ok()
                .map(|sources| sources.with_concurrency(self.common.concurrency))
        });

        let parts = RefreshParts {
            workspace: &workspace,
            layout: &layout,
            index: &index,
            store: &store,
            copy: &copy,
            account: account.as_ref(),
            sources: sources.as_ref(),
            runtime: &runtime,
            common: &self.common,
            progress,
        };
        let mut results = refresh_many(&parts, std::slice::from_ref(&at), cancellation);

        results.pop().unwrap_or_else(|| {
            Err(WriteError::Internal {
                reason: "the refresh answered for no tree".to_owned(),
            })
        })
    }
}

/// What every step of a refresh works with.
struct Ctx<'s, 'a> {
    /// The reads a position is written through.
    scope: &'s Scope<'a>,
    /// The copy of the Vault's Layout the versions are read from.
    copy: &'s Layout,
    /// The tree whose positions are refreshed.
    tree: &'s Tree,
    /// The fields every write request carries, for the exchange that brings a version here.
    common: &'s Common,
    /// The account a version is made as, when the run acts as one.
    account: Option<&'a Account>,
    /// The Vaults a version or its content may be asked of.
    sources: Option<&'s Sources<'a>>,
    /// The paths of the tree whose work is modified, tree-root relative.
    modified: &'s [String],
    /// What the exchanges say about themselves while they run.
    progress: &'s Progress,
}

/// The state a walk of one tree's structure carries while it runs.
struct Walk<'s, 'a, 'r> {
    /// The reads, the copy and the words every step shares.
    ctx: &'s Ctx<'a, 'r>,
    /// What was written and what was left alone so far.
    report: &'s mut Refreshed,
    /// The projections on the way down, so a version that pins itself is not followed twice.
    seen: Vec<Key>,
    /// Whether the run was asked to stop.
    cancellation: &'s crate::write::Cancellation,
}

/// Refreshes every position `structure` holds, `direct` when the tree's own structure holds them.
///
/// What a position pinning a tree holds is refreshed first: an entry written there makes a version of
/// that structure, and the version re-pins the position holding it, so the copy's own version is not
/// what it moves to once something inside it moved.
fn refresh_structure(
    walk: &mut Walk<'_, '_, '_>,
    structure: &TreeStructure,
    prefix: &str,
    direct: bool,
) -> Result<bool, WriteError> {
    let mut wrote = false;

    for entry in structure.entries() {
        if walk.cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let Some(record) = entry.record() else {
            continue;
        };
        let at = at_of(prefix, entry.path());

        if record.is_tree() {
            let wanted = wanted_of(walk.ctx, record.id());
            wrote |= refresh_target(walk, record, &at, wanted.as_ref(), direct)?;
            continue;
        }

        let Some(wanted) = wanted_of(walk.ctx, record.id()) else {
            walk.report.unknown.push(at);
            continue;
        };

        if wanted.version() == record.version() {
            continue;
        }
        if modified(walk.ctx, &at) {
            walk.report.blocked.push(at);
            continue;
        }

        let key = ensure(walk.ctx, wanted.version())?;

        // A Vault's Layout can move ahead of what a plain fetch brought into the local store, so the
        // content a position moves to is brought in before it is written over the work.
        if let Some(sources) = walk.ctx.sources {
            let _ = sources.bring(walk.ctx.scope.store, &[key]);
        }

        // The record is written after the content, so a run that cannot write one stops before it
        // changes the work: a file whose position was not re-pinned would read as modified.
        maker(walk.ctx, direct)?;

        let disk = disk_of(walk.ctx.tree.root(), &at);
        if let Some(parent) = disk.parent() {
            fs::create_dir_all(parent).map_err(|error| WriteError::Io {
                path: parent.display().to_string(),
                reason: error.to_string(),
            })?;
        }
        walk.ctx
            .scope
            .runtime
            .block_on(extract_file(walk.ctx.scope.store, &key, &disk))?;

        write_record(walk.ctx, &at, record.id(), &wanted, direct)?;
        walk.report.updated.push(at);
        wrote = true;
    }

    Ok(wrote)
}

/// Refreshes the position `record` at `at` that pins a tree.
///
/// What the version holds is refreshed first, and a position re-pinned by a version made there is not
/// moved to the copy's version: what is here is newer than what the Vault holds.
fn refresh_target(
    walk: &mut Walk<'_, '_, '_>,
    record: &EntryRecord,
    at: &str,
    wanted: Option<&MutableData>,
    direct: bool,
) -> Result<bool, WriteError> {
    let projection = *record.projection();

    // A version that pins itself is one this build did not write, and a chain deeper than the
    // reading goes is not followed: what is inside it is left as it stands.
    if walk.seen.contains(&projection) || walk.seen.len() >= MAX_DEPTH {
        walk.report.blocked.push(at.to_owned());

        return Ok(false);
    }

    walk.seen.push(projection);
    let inside = read_structure(walk.ctx, projection)
        .and_then(|inner| refresh_structure(walk, &inner, at, false));
    walk.seen.pop();

    if inside? {
        return Ok(true);
    }

    let Some(wanted) = wanted else {
        walk.report.unknown.push(at.to_owned());

        return Ok(false);
    };

    if wanted.version() == record.version() {
        return Ok(false);
    }
    if modified(walk.ctx, at) {
        walk.report.blocked.push(at.to_owned());

        return Ok(false);
    }

    // The Vault moved the subtree this position pins: what it holds now is what comes down. Every
    // content it names goes with it, including what a position inside the subtree projects to.
    let key = ensure(walk.ctx, wanted.version())?;
    let structure = read_structure(walk.ctx, key)?;
    maker(walk.ctx, direct)?;

    if let Some(sources) = walk.ctx.sources {
        sources.bring_structure(walk.ctx.scope.store, &structure);
    }

    let disk = disk_of(walk.ctx.tree.root(), at);
    fs::create_dir_all(&disk).map_err(|error| WriteError::Io {
        path: disk.display().to_string(),
        reason: error.to_string(),
    })?;
    write_worktree(
        &disk,
        &structure,
        walk.ctx.scope.store,
        walk.ctx.scope.runtime,
    )
    .map_err(|reason| WriteError::Storage { reason })?;

    write_record(walk.ctx, at, record.id(), wanted, direct)?;
    walk.report.updated.push(at.to_owned());

    Ok(true)
}

/// The name a version this run makes is written with.
///
/// A position the tree's own structure holds is written without one, since no version is made; one
/// inside a position that pins a tree is a version of that structure, and a version names its maker.
fn maker(ctx: &Ctx<'_, '_>, direct: bool) -> Result<Option<String>, WriteError> {
    if direct {
        return Ok(None);
    }

    ctx.account
        .map(rorolala_auth::Account::name)
        .ok_or(WriteError::NoAccount)
        .map(Some)
}

/// Writes `data` at the position `at`, `direct` when the tree's own structure holds it.
///
/// A position the tree holds outright is written into its staging area; one inside a position that
/// pins a tree is written as the versions that hold it, which names the run as their maker.
fn write_record(
    ctx: &Ctx<'_, '_>,
    at: &str,
    id: Uuid,
    data: &MutableData,
    direct: bool,
) -> Result<(), WriteError> {
    if !direct {
        let Some(name) = maker(ctx, direct)? else {
            return Err(WriteError::NoAccount);
        };

        return entry::write_position(ctx.scope, ctx.tree, at, id, data, &name, MESSAGE);
    }

    let located = Located {
        id,
        data: data.clone(),
        position: Position::Entry {
            tree: ctx.tree.clone(),
            path: at.to_owned(),
        },
    };

    entry::write_back(ctx.scope, &located, data)
}

/// The structure the version `projection` is read through, brought here when it is not.
fn read_structure(ctx: &Ctx<'_, '_>, projection: Key) -> Result<TreeStructure, WriteError> {
    if let Ok(structure) = ctx
        .scope
        .runtime
        .block_on(TreeReader::new(ctx.scope.store, projection).structure())
    {
        return Ok(structure);
    }

    let Some(sources) = ctx.sources else {
        return Err(WriteError::NoAccount);
    };

    sources
        .bring_tree(ctx.scope.store, projection)
        .ok()
        .flatten()
        .ok_or_else(|| WriteError::Storage {
            reason: "the tree version pinned here could not be brought in".to_owned(),
        })
}

/// The key a version projects to, with the version's objects brought here when they are not.
///
/// The index holds a version and its variant, and a store holds what the variant names; either may
/// be a place this run never asked for, so each is asked for when the read says it is not here.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the version cannot be read even after the Vault was asked, and
/// [`WriteError::NoAccount`] when it is not here and no Vault can be asked.
fn ensure(ctx: &Ctx<'_, '_>, version: Blake3Hash) -> Result<Key, WriteError> {
    let key = if let Some(key) = read_key(ctx, version) {
        key
    } else {
        pull_index(
            ctx.scope.workspace,
            ctx.common,
            ctx.scope.runtime,
            ctx.progress,
        )?;

        read_key(ctx, version).ok_or_else(|| WriteError::Tree {
            reason: "the version an entry is at could not be read".to_owned(),
        })?
    };

    Ok(key)
}

/// The key the version `version` projects to, when the index holds it.
fn read_key(ctx: &Ctx<'_, '_>, version: Blake3Hash) -> Option<Key> {
    ctx.scope
        .runtime
        .block_on(read_storage(ctx.scope.index, &version))
        .ok()
}

/// Whether the work at `at`, anywhere under it, or at a position holding it is modified here.
///
/// A reading reports a position inside a pinned tree at the outermost position it moves: work
/// changed inside the pinned tree makes the tree target itself modified. Every position under
/// that path is therefore treated as modified too, so a refresh never writes over work the
/// person changed inside a pinned tree.
fn modified(ctx: &Ctx<'_, '_>, at: &str) -> bool {
    ctx.modified.iter().any(|path| {
        path == at
            || path
                .strip_prefix(at)
                .is_some_and(|rest| rest.starts_with('/'))
            || at
                .strip_prefix(path)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The path `path` is at when it is under `prefix`, or `path` itself when the prefix names nothing.
fn at_of(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        path.to_owned()
    } else {
        format!("{prefix}/{path}")
    }
}

/// The place a path inside the tree at `root` is on disk.
fn disk_of(root: &Path, at: &str) -> PathBuf {
    at.split('/')
        .fold(root.to_path_buf(), |disk, part| disk.join(part))
}

/// The name a tree is shown by: its Layout path, with the Workspace root shown as `.`.
fn shown(tree: &Tree) -> String {
    tree.layout_path().map_or_else(
        |_| ".".to_owned(),
        |path| {
            if path.is_root() {
                ".".to_owned()
            } else {
                path.as_str().to_owned()
            }
        },
    )
}

/// A tree failure, as a write failure.
fn tree_failure(error: &rorolala_tree::TreeError) -> WriteError {
    WriteError::Tree {
        reason: error.to_string(),
    }
}

/// A Layout failure, as a write failure.
fn layout_failure(error: &rorolala_layout::LayoutError) -> WriteError {
    WriteError::Layout {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::{Codec, Key, StorageSet};
    use rorolala_tree::{EntryRecord, Staging, TreeEntry, TreeNodes, TreeStructure};
    use rorolala_utils_constants::VAULT_LAYOUT_NAME;
    use rorolala_utils_location::Locate as _;
    use rorolala_vcs::{ROOT_VERSION, VCSIndex};
    use rorolala_workspace::Workspace;
    use uuid::Uuid;

    use super::{RefreshParts, RefreshRequest, Refreshed, refresh_many};
    use crate::write::index::write_file_version;
    use crate::write::progress::{WriteProgress, watching};
    use crate::write::request::{Common, Target};
    use crate::write::{Cancellation, Labels, WriteError};

    /// A Workspace with the parts a refresh reads and writes through.
    struct Held {
        dir: PathBuf,
        workspace: Workspace,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
    }

    fn held(label: &str) -> Held {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-refresh-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let store = workspace.storage_set().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();

        Held {
            dir,
            workspace,
            index,
            store,
            runtime,
        }
    }

    /// A file version of `content`, with the key it projects to.
    fn file_version(held: &Held, content: &[u8]) -> ([u8; 32], Key) {
        let written = held
            .runtime
            .block_on(held.store.write_object(content, Codec::Raw))
            .unwrap();
        let version = write_file_version(
            &held.index,
            &written,
            &[0; 32],
            ROOT_VERSION,
            None,
            "alice",
            "a version",
        )
        .unwrap();

        (*version.version.digest(), written)
    }

    /// A tree version of `structure`, with the key it projects to.
    fn tree_version(held: &Held, structure: &TreeStructure, text: &str) -> ([u8; 32], Key) {
        let description = held
            .runtime
            .block_on(held.store.write_object(text.as_bytes(), Codec::Raw))
            .unwrap();
        let nodes =
            TreeNodes::from_structure(&structure.clone().with_description(Some(description)))
                .unwrap();

        for (_, bytes) in nodes.encoded() {
            held.runtime
                .block_on(held.store.write_tree(&bytes))
                .unwrap();
        }

        let root = nodes.root();
        let version = write_file_version(
            &held.index,
            &root,
            &[0; 32],
            ROOT_VERSION,
            None,
            "alice",
            text,
        )
        .unwrap();

        (*version.version.digest(), root)
    }

    /// The record of `id` at `version`, projecting to `projection`.
    fn record(id: u128, version: [u8; 32], projection: Key) -> EntryRecord {
        EntryRecord::of(
            Uuid::from_u128(id),
            &MutableData::new(None, version, String::new()),
            projection,
        )
        .unwrap()
    }

    /// The record of a position that pins a tree.
    fn tree_record(id: u128, version: [u8; 32], projection: Key) -> EntryRecord {
        EntryRecord::of(
            Uuid::from_u128(id),
            &MutableData::new(None, version, String::new()).with_kind(EntryKind::Tree),
            projection,
        )
        .unwrap()
    }

    /// The record of a position pinning a tree version whose root says `text`.
    fn tree_record_described(
        held: &Held,
        id: u128,
        version: [u8; 32],
        projection: Key,
        text: &str,
    ) -> EntryRecord {
        let description = held
            .runtime
            .block_on(held.store.write_object(text.as_bytes(), Codec::Raw))
            .unwrap();

        tree_record(id, version, projection).with_pinned_description(Some(description))
    }

    /// A tree at `at` holding what `entries` says, with no version of its own.
    fn tree(held: &Held, at: &str, entries: Vec<TreeEntry>) {
        let staging = Staging::new(&held.dir.join(at));
        staging.ensure_store().unwrap();
        staging
            .write_structure(&TreeStructure::build(None, entries).unwrap())
            .unwrap();
    }

    /// The copy of the Vault's Layout a refresh reads, naming what `entries` says.
    fn copy(held: &Held, entries: &[(u128, [u8; 32])]) {
        let dir = held
            .workspace
            .readonly_layouts_dir("studio", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&dir).unwrap();

        let copy = Layout::open(&dir).unwrap();
        for (id, version) in entries {
            copy.create_entry(
                Uuid::from_u128(*id),
                MutableData::new(None, *version, String::new()),
            )
            .unwrap();
        }

        held.workspace.set_layout_track("studio").unwrap();
    }

    /// Records the tree at `at` in the Layout at its version, so a refresh stages against it.
    fn layout_tree(held: &Held, structure: &TreeStructure, at: &str) {
        let (version, _) = tree_version(held, structure, "the tree");
        let layout = held.workspace.layout().unwrap();
        layout
            .create_entry(
                Uuid::from_u128(99),
                MutableData::new(Some("alice".to_owned()), version, String::new())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(at).unwrap(), Uuid::from_u128(99))
            .unwrap();
    }

    /// The request a run makes for the tree at `at`, acting as no account.
    fn request(held: &Held, at: &str) -> RefreshRequest {
        RefreshRequest::new(
            Common {
                workspace: held.dir.clone(),
                account: String::new(),
                target: Target::Tracked,
                offline: true,
                force: false,
                concurrency: 1,
                labels: Labels::default(),
            },
            at.to_owned(),
        )
    }

    /// The staged structure of the tree at `at`.
    fn staged(held: &Held, at: &str) -> TreeStructure {
        Staging::new(&held.dir.join(at))
            .structure()
            .unwrap()
            .unwrap()
    }

    /// What the staging area of the tree at `at` names beside its structure.
    fn updates(held: &Held, at: &str) -> String {
        fs::read_to_string(held.dir.join(at).join(".rola-tree/staging/entries")).unwrap_or_default()
    }

    /// A conflict list that does not read, which makes `tree.status` fail before it compares any
    /// position: a refresh that succeeds with it held did not run the work scan.
    fn unreadable_conflicts(held: &Held, at: &str) {
        fs::write(
            held.dir.join(at).join(".rola-tree/conflicts"),
            [0xff_u8, 0xfe],
        )
        .unwrap();
    }

    /// A tree whose positions all stand at the copy's versions is answered without a work scan.
    #[test]
    fn a_tree_whose_positions_all_match_the_copy_is_not_scanned() {
        let held = held("current");
        let (version, key) = file_version(&held, b"same");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry("a.psd", record(1, version, key))],
        );
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"same").unwrap();
        copy(&held, &[(1, version)]);
        unreadable_conflicts(&held, "art");

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert!(done.current());
        assert_eq!(done.tree, "art");
        assert_eq!(done.updated, Vec::<String>::new());
    }

    /// A cancelled refresh of a tree with nothing to move still answers that it was stopped: the
    /// fast path must not return a clean report for a run the caller already stopped.
    #[test]
    fn a_cancelled_refresh_does_not_answer_an_unchanged_tree_as_done() {
        let held = held("cancelled-current");
        let (version, key) = file_version(&held, b"same");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry("a.psd", record(1, version, key))],
        );
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"same").unwrap();
        copy(&held, &[(1, version)]);
        let stopped = Cancellation::default();
        stopped.cancel();

        let error = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &stopped)
            .unwrap_err();

        assert!(
            matches!(error, WriteError::Cancelled),
            "the stopped run answered {error:?}"
        );
    }

    /// A tree with a position to bring forward still reads the work: the scan is what tells a
    /// modified position from a clean one, and it runs before any position is written.
    #[test]
    fn a_tree_with_a_position_to_move_still_scans_the_work() {
        let held = held("moving-scan");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry("a.psd", record(1, old, old_key))],
        );
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"old").unwrap();
        copy(&held, &[(1, new)]);
        unreadable_conflicts(&held, "art");

        let error = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap_err();

        assert!(
            matches!(error, WriteError::Tree { .. }),
            "the work scan ran and refused the conflict list: {error:?}"
        );
    }

    /// A difference inside a position that pins a tree is not hidden by the outer position already
    /// standing at the copy's version.
    #[test]
    fn a_pinned_tree_whose_inside_moved_is_not_current() {
        let held = held("nested-current");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");
        let inner =
            TreeStructure::build(None, [TreeEntry::entry("x.psd", record(8, old, old_key))])
                .unwrap();
        let (sub, sub_key) = tree_version(&held, &inner, "the subtree");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry(
                "sub",
                tree_record_described(&held, 7, sub, sub_key, "the subtree"),
            )],
        );
        fs::create_dir_all(held.dir.join("art/sub")).unwrap();
        fs::write(held.dir.join("art/sub/x.psd"), b"old").unwrap();
        // The outer position already stands at the copy's version; only the position inside the
        // pinned tree moved.
        copy(&held, &[(7, sub), (8, new)]);
        unreadable_conflicts(&held, "art");

        let error = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap_err();

        assert!(
            matches!(error, WriteError::Tree { .. }),
            "the inside was compared and the work scan reached: {error:?}"
        );
    }

    /// One set of opened parts brings every tree the Layout names forward: each tree is refreshed
    /// from the same copy, index, store and runtime.
    #[test]
    fn refresh_many_refreshes_every_tree_from_one_set_of_parts() {
        let held = held("many");
        let (old_one, key_one) = file_version(&held, b"old one");
        let (new_one, _) = file_version(&held, b"new one");
        let (old_two, key_two) = file_version(&held, b"old two");
        let (new_two, _) = file_version(&held, b"new two");
        let one = TreeStructure::build(
            None,
            [TreeEntry::entry("a.psd", record(1, old_one, key_one))],
        )
        .unwrap();
        let two = TreeStructure::build(
            None,
            [TreeEntry::entry("b.psd", record(2, old_two, key_two))],
        )
        .unwrap();
        tree(&held, "one", one.entries().to_vec());
        tree(&held, "two", two.entries().to_vec());
        fs::create_dir_all(held.dir.join("one")).unwrap();
        fs::create_dir_all(held.dir.join("two")).unwrap();
        fs::write(held.dir.join("one/a.psd"), b"old one").unwrap();
        fs::write(held.dir.join("two/b.psd"), b"old two").unwrap();
        copy(&held, &[(1, new_one), (2, new_two)]);

        let layout = held.workspace.layout().unwrap();
        let copy_dir = held
            .workspace
            .readonly_layouts_dir("studio", VAULT_LAYOUT_NAME);
        let copy_layout = Layout::open(copy_dir).unwrap();
        let common = Common {
            workspace: held.dir.clone(),
            account: String::new(),
            target: Target::Tracked,
            offline: true,
            force: false,
            concurrency: 1,
            labels: Labels::default(),
        };
        let quiet = watching(&WriteProgress::new());
        let parts = RefreshParts {
            workspace: &held.workspace,
            layout: &layout,
            index: &held.index,
            store: &held.store,
            copy: &copy_layout,
            account: None,
            sources: None,
            runtime: &held.runtime,
            common: &common,
            progress: &quiet,
        };
        let trees = [held.dir.join("one"), held.dir.join("two")];

        let results = refresh_many(&parts, &trees, &Cancellation::default());

        assert_eq!(results.len(), 2);
        for (result, expected) in results.into_iter().zip(["one", "two"]) {
            let done = result.unwrap();
            assert_eq!(done.tree, expected);
            assert_eq!(done.updated.len(), 1);
            assert!(!done.current());
        }
        assert_eq!(fs::read(held.dir.join("one/a.psd")).unwrap(), b"new one");
        assert_eq!(fs::read(held.dir.join("two/b.psd")).unwrap(), b"new two");
    }

    #[test]
    fn a_position_moves_to_the_version_the_copy_holds() {
        let held = held("moves");
        let (old, old_key) = file_version(&held, b"old");
        let (new, new_key) = file_version(&held, b"new");
        let structure =
            TreeStructure::build(None, [TreeEntry::entry("a.psd", record(1, old, old_key))])
                .unwrap();
        tree(&held, "art", structure.entries().to_vec());

        // The tree has a version of its own, which is what makes a change a version change rather
        // than a position appearing.
        let (version, root) = tree_version(&held, &structure, "the tree");
        let layout = held.workspace.layout().unwrap();
        layout
            .create_entry(
                Uuid::from_u128(99),
                MutableData::new(Some("alice".to_owned()), version, String::new())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art").unwrap(), Uuid::from_u128(99))
            .unwrap();
        let _ = root;

        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"old").unwrap();
        copy(&held, &[(1, new)]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.tree, "art");
        assert_eq!(done.updated, vec!["a.psd".to_owned()]);
        assert!(!done.current());
        assert_eq!(fs::read(held.dir.join("art/a.psd")).unwrap(), b"new");

        let pinned = staged(&held, "art")
            .entry("a.psd")
            .unwrap()
            .record()
            .unwrap()
            .clone();
        assert_eq!(pinned.version(), new);
        assert_eq!(pinned.projection(), &new_key);

        let staged_changes = updates(&held, "art");
        assert!(
            staged_changes.contains("V\ta.psd\t"),
            "the change is not staged as a version change: {staged_changes}"
        );
    }

    #[test]
    fn a_position_whose_work_is_modified_is_left_alone() {
        let held = held("modified");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry("a.psd", record(1, old, old_key))],
        );
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"mine").unwrap();
        copy(&held, &[(1, new)]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.blocked, vec!["a.psd".to_owned()]);
        assert_eq!(fs::read(held.dir.join("art/a.psd")).unwrap(), b"mine");

        let pinned = staged(&held, "art")
            .entry("a.psd")
            .unwrap()
            .record()
            .unwrap()
            .clone();
        assert_eq!(pinned.version(), old);
    }

    /// A position inside a position pinning a tree is a version of that structure, which names its
    /// maker: a run that acts as no account cannot make one, and says so before it changes the work.
    #[test]
    fn a_position_inside_a_pinned_tree_is_refused_without_an_account() {
        let held = held("nested");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");

        let inner =
            TreeStructure::build(None, [TreeEntry::entry("x.psd", record(8, old, old_key))])
                .unwrap();
        let (sub, sub_key) = tree_version(&held, &inner, "the subtree");

        tree(
            &held,
            "art",
            vec![TreeEntry::entry(
                "sub",
                tree_record_described(&held, 7, sub, sub_key, "the subtree"),
            )],
        );
        fs::create_dir_all(held.dir.join("art/sub")).unwrap();
        fs::write(held.dir.join("art/sub/x.psd"), b"old").unwrap();
        copy(&held, &[(7, sub), (8, new)]);

        let refused =
            request(&held, "art").run(&watching(&WriteProgress::new()), &Cancellation::default());

        assert!(
            matches!(refused, Err(WriteError::NoAccount)),
            "the run answered {refused:?}"
        );
        assert_eq!(fs::read(held.dir.join("art/sub/x.psd")).unwrap(), b"old");
    }

    /// A position inside a pinned tree whose work was changed here is reported and left as it stands.
    #[test]
    fn a_nested_position_whose_work_is_modified_is_left_alone() {
        let held = held("nested-modified");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");

        let inner =
            TreeStructure::build(None, [TreeEntry::entry("x.psd", record(8, old, old_key))])
                .unwrap();
        let (sub, sub_key) = tree_version(&held, &inner, "the subtree");

        tree(
            &held,
            "art",
            vec![TreeEntry::entry(
                "sub",
                tree_record_described(&held, 7, sub, sub_key, "the subtree"),
            )],
        );
        fs::create_dir_all(held.dir.join("art/sub")).unwrap();
        fs::write(held.dir.join("art/sub/x.psd"), b"mine").unwrap();
        copy(&held, &[(7, sub), (8, new)]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.blocked, vec!["sub/x.psd".to_owned()]);
        assert_eq!(done.updated, Vec::<String>::new());
        assert_eq!(fs::read(held.dir.join("art/sub/x.psd")).unwrap(), b"mine");
    }

    #[test]
    fn a_tree_the_copy_names_nothing_for_is_reported() {
        let held = held("unknown");
        let (old, old_key) = file_version(&held, b"old");
        tree(
            &held,
            "art",
            vec![TreeEntry::entry("a.psd", record(1, old, old_key))],
        );
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"old").unwrap();
        copy(&held, &[]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.unknown, vec!["a.psd".to_owned()]);
        assert_eq!(done.tree, "art");
        assert_eq!(Refreshed::default().tree, String::new());
    }

    /// A tree target the copy names nothing for still refreshes the positions it pins, and the
    /// version made inside re-pins the parent position.
    #[test]
    fn a_tree_target_absent_from_the_copy_still_refreshes_inside() {
        let held = held("nested-absent");
        let (old, old_key) = file_version(&held, b"old");
        let (new, _) = file_version(&held, b"new");
        let inner =
            TreeStructure::build(None, [TreeEntry::entry("x.psd", record(8, old, old_key))])
                .unwrap();
        let (sub, sub_key) = tree_version(&held, &inner, "the subtree");
        let outer = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "sub",
                tree_record_described(&held, 7, sub, sub_key, "the subtree"),
            )],
        )
        .unwrap();
        tree(&held, "art", outer.entries().to_vec());
        let (version, _) = tree_version(&held, &outer, "the tree");
        let layout = held.workspace.layout().unwrap();
        layout
            .create_entry(
                Uuid::from_u128(99),
                MutableData::new(Some("alice".to_owned()), version, String::new())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art").unwrap(), Uuid::from_u128(99))
            .unwrap();
        fs::create_dir_all(held.dir.join("art/sub")).unwrap();
        fs::write(held.dir.join("art/sub/x.psd"), b"old").unwrap();
        copy(&held, &[(8, new)]);

        let copy_dir = held
            .workspace
            .readonly_layouts_dir("studio", VAULT_LAYOUT_NAME);
        let copy_layout = Layout::open(copy_dir).unwrap();
        let common = Common {
            workspace: held.dir.clone(),
            account: String::new(),
            target: Target::Tracked,
            offline: true,
            force: false,
            concurrency: 1,
            labels: Labels::default(),
        };
        let quiet = watching(&WriteProgress::new());
        let account = rorolala_auth::Account::from_key_path("alice", "alice.pem");
        let parts = RefreshParts {
            workspace: &held.workspace,
            layout: &layout,
            index: &held.index,
            store: &held.store,
            copy: &copy_layout,
            account: Some(&account),
            sources: None,
            runtime: &held.runtime,
            common: &common,
            progress: &quiet,
        };
        let results = refresh_many(&parts, &[held.dir.join("art")], &Cancellation::default());
        let done = results.into_iter().next().unwrap().unwrap();

        assert_eq!(done.updated, vec!["sub/x.psd".to_owned()]);
        assert_eq!(done.unknown, Vec::<String>::new());
        assert_eq!(fs::read(held.dir.join("art/sub/x.psd")).unwrap(), b"new");
        let pinned = staged(&held, "art")
            .entry("sub")
            .unwrap()
            .record()
            .unwrap()
            .clone();
        assert_ne!(pinned.version(), sub);
        let staged_changes = updates(&held, "art");
        assert!(
            staged_changes.contains("V\tsub\t"),
            "the moved parent is not staged as a version change: {staged_changes}"
        );
    }

    /// A tree target the copy names nothing for, with nothing inside it moved either, is reported
    /// as unknown.
    #[test]
    fn a_tree_target_absent_from_the_copy_with_no_inside_change_is_unknown() {
        let held = held("nested-absent-unchanged");
        let (old, old_key) = file_version(&held, b"old");
        let inner =
            TreeStructure::build(None, [TreeEntry::entry("x.psd", record(8, old, old_key))])
                .unwrap();
        let (sub, sub_key) = tree_version(&held, &inner, "the subtree");
        let outer = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "sub",
                tree_record_described(&held, 7, sub, sub_key, "the subtree"),
            )],
        )
        .unwrap();
        tree(&held, "art", outer.entries().to_vec());
        fs::create_dir_all(held.dir.join("art/sub")).unwrap();
        fs::write(held.dir.join("art/sub/x.psd"), b"old").unwrap();
        copy(&held, &[]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert!(done.unknown.contains(&"sub".to_owned()));
        assert_eq!(done.updated, Vec::<String>::new());
        assert_eq!(fs::read(held.dir.join("art/sub/x.psd")).unwrap(), b"old");
    }

    /// A `Uuid` the local Layout names at a path is refreshed to that local head, not to the copy.
    #[test]
    fn a_local_layout_head_is_preferred_over_the_copy() {
        let held = held("local-head");
        let (old, old_key) = file_version(&held, b"old");
        let (local, local_key) = file_version(&held, b"local");
        let (copied, _) = file_version(&held, b"copy");
        let structure =
            TreeStructure::build(None, [TreeEntry::entry("a.psd", record(1, old, old_key))])
                .unwrap();
        tree(&held, "art", structure.entries().to_vec());
        layout_tree(&held, &structure, "art");
        let layout = held.workspace.layout().unwrap();
        layout
            .create_entry(
                Uuid::from_u128(1),
                MutableData::new(None, local, String::new()),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("a.psd").unwrap(), Uuid::from_u128(1))
            .unwrap();
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"old").unwrap();
        copy(&held, &[(1, copied)]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.updated, vec!["a.psd".to_owned()]);
        assert_eq!(fs::read(held.dir.join("art/a.psd")).unwrap(), b"local");
        let pinned = staged(&held, "art")
            .entry("a.psd")
            .unwrap()
            .record()
            .unwrap()
            .clone();
        assert_eq!(pinned.version(), local);
        assert_eq!(pinned.projection(), &local_key);
    }

    /// A local entry the Layout still holds without a path does not stand for a head: the copy is
    /// read instead.
    #[test]
    fn an_unbound_local_entry_falls_back_to_the_copy_version() {
        let held = held("unbound-local");
        let (old, old_key) = file_version(&held, b"old");
        let (local, _) = file_version(&held, b"local");
        let (copied, copied_key) = file_version(&held, b"copy");
        let structure =
            TreeStructure::build(None, [TreeEntry::entry("a.psd", record(1, old, old_key))])
                .unwrap();
        tree(&held, "art", structure.entries().to_vec());
        layout_tree(&held, &structure, "art");
        let layout = held.workspace.layout().unwrap();
        layout
            .create_entry(
                Uuid::from_u128(1),
                MutableData::new(None, local, String::new()),
            )
            .unwrap();
        fs::create_dir_all(held.dir.join("art")).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"old").unwrap();
        copy(&held, &[(1, copied)]);

        let done = request(&held, "art")
            .run(&watching(&WriteProgress::new()), &Cancellation::default())
            .unwrap();

        assert_eq!(done.updated, vec!["a.psd".to_owned()]);
        assert_eq!(fs::read(held.dir.join("art/a.psd")).unwrap(), b"copy");
        let pinned = staged(&held, "art")
            .entry("a.psd")
            .unwrap()
            .record()
            .unwrap()
            .clone();
        assert_eq!(pinned.version(), copied);
        assert_eq!(pinned.projection(), &copied_key);
    }
}
