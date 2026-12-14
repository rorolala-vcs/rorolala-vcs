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

use rorolala_storage::{Blake3Hash, Key};
use rorolala_tree::{EntryRecord, MAX_DEPTH, Tree, TreeReader, TreeStructure, read_storage};
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_utils_progress::Progress;
use uuid::Uuid;

use crate::auth::Account;
use crate::fetch::Sources;
use crate::ignore::IgnoreRuleSet;
use crate::layout::{Layout, MutableData};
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
        let tree = Tree::locate(&root, &at).map_err(|_| WriteError::NotATree {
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

        let scope = Scope {
            workspace: &workspace,
            layout: &layout,
            index: &index,
            store: &store,
            runtime: &runtime,
        };

        // A path of the tree whose work differs from what the tree staged is one the refresh leaves
        // as it stands: what was written there is the person's, not the Vault's.
        let status = runtime
            .block_on(tree.status(&layout, &index, &store, IgnoreRuleSet::empty(), false))
            .map_err(|error| tree_failure(&error))?;
        let modified: Vec<String> = status
            .unstaged
            .iter()
            .map(|change| change.path.clone())
            .collect();

        let mut report = Refreshed {
            tree: shown(&tree),
            ..Refreshed::default()
        };
        let ctx = Ctx {
            scope: &scope,
            copy: &copy,
            tree: &tree,
            common: &self.common,
            account: account.as_ref(),
            sources: sources.as_ref(),
            modified: &modified,
            progress,
        };

        let structure = entry::base_structure(&scope, &tree)?;
        {
            let mut walk = Walk {
                ctx: &ctx,
                report: &mut report,
                seen: Vec::new(),
                cancellation,
            };
            refresh_structure(&mut walk, &structure, "", true)?;
        }

        Ok(report)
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

        let Some(wanted) = walk.ctx.copy.entry(record.id()) else {
            walk.report.unknown.push(at);
            continue;
        };

        if record.is_tree() {
            wrote |= refresh_target(walk, record, &at, &wanted, direct)?;
            continue;
        }

        if wanted.version() == record.version() {
            continue;
        }
        if modified(walk.ctx, &at) {
            walk.report.blocked.push(at);
            continue;
        }

        let key = ensure(walk.ctx, wanted.version())?;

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
    wanted: &MutableData,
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

    use super::{RefreshRequest, Refreshed};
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
}
