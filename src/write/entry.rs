//! Reading a path as a position, and writing one back.
//!
//! A version command takes a path of the work. What that path means is not always a Layout entry:
//! inside a tree it may be a position, a place that pins one version of one `Uuid` and carries the
//! record of it. This module answers which of the two a path is, and how the answer is written back.
//!
//! A position lives in the tree's structure rather than in the Layout, so writing one back is
//! writing the tree's staging area: the version a tree is at is still committed by a run that names
//! the tree's root. A position held inside a tree that is itself pinned is another version's
//! structure, which only a run that makes a sub-version can write, and this module refuses rather
//! than writing half of it.

use std::path::Path;

use rorolala_errors::Failure as _;
use rorolala_layout::{EntryKind as TargetKind, Layout, LayoutPath, MutableData};
use rorolala_storage::{Blake3Hash, Codec, Key, Lockable as _, StorageSet};
use rorolala_tree::{
    EntryKind, EntryRecord, MAX_DEPTH, NodeSource as _, Staging, Tree, TreeEntry, TreeNodes,
    TreeReader, TreeStructure, consts::MARK, read_structure,
};
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use uuid::Uuid;

use crate::write::WriteError;
use crate::write::index::write_file_version;

/// Where the path a version command names leads.
#[derive(Debug, Clone)]
pub enum Position {
    /// A position of the Layout, named by the Workspace's own path.
    Layout(LayoutPath),
    /// A position of a tree, at a path relative to that tree's root.
    Entry {
        /// The tree the position is held by.
        tree: Tree,
        /// The path, tree-root relative and `/` separated.
        path: String,
    },
}

/// What one path names: the entry it follows, the record a version command starts from, and where
/// the result goes back to.
#[derive(Debug, Clone)]
pub struct Located {
    /// The entry identity the path follows.
    pub id: Uuid,
    /// The record the entry is at.
    pub data: MutableData,
    /// Where the path is.
    pub position: Position,
}

impl Located {
    /// The place a path of the Layout names, when the Layout holds it.
    ///
    /// It reads no tree: a path the Layout names is an entry of its own even when a tree stands over
    /// the directory.
    #[must_use]
    pub fn of_layout(layout: &Layout, path: &LayoutPath) -> Option<Self> {
        let id = layout.id_of(path)?;
        let data = layout.entry(id)?;

        Some(Self {
            id,
            data,
            position: Position::Layout(path.clone()),
        })
    }
}

/// The reads a path resolution makes.
///
/// It is one value rather than five arguments because every step of a resolution asks the same
/// questions, and a caller that can name the Workspace it works in can name all of them.
pub struct Scope<'a> {
    /// The Workspace the path is read in.
    pub workspace: &'a Workspace,
    /// The Layout the Workspace works in.
    pub layout: &'a Layout,
    /// The index the versions are read from.
    pub index: &'a VCSIndex,
    /// The store the content and the nodes are read from.
    pub store: &'a StorageSet,
    /// The runtime the asynchronous reads run on.
    pub runtime: &'a tokio::runtime::Runtime,
}

/// One place a `Uuid` is pinned at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// The path, tree-root relative and `/` separated.
    pub path: String,
    /// What the place records about the version it pins.
    pub record: EntryRecord,
}

/// The content key `version` projects to: a file's content, or a tree's root node.
///
/// It is what a position stores so that reaching the content needs no index read of its own: the
/// version names its variant, and the variant names what the version holds.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the version or its variant cannot be read, or does not name
/// what a variant names.
pub fn projection_of(scope: &Scope<'_>, version: Blake3Hash) -> Result<Key, WriteError> {
    scope
        .runtime
        .block_on(rorolala_tree::read_storage(scope.index, &version))
        .map_err(tree_failure)
}

/// The whole record `id` at `data` makes, projecting to `projection`.
///
/// It is [`EntryRecord::of`] with the description object a pinned tree version names kept beside
/// the projection, which is what a caller that places a position without going through
/// [`write_back`] needs.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the version is the root version or the key is absent, or
/// when the node a tree projection names cannot be read.
pub fn record_for(
    scope: &Scope<'_>,
    id: Uuid,
    data: &MutableData,
    projection: Key,
) -> Result<EntryRecord, WriteError> {
    record_of(scope, id, data, projection)
}

/// The record `id` at `data` makes, projecting to `projection`, with the pinned description a
/// tree target keeps beside it.
///
/// Every path that builds a position record goes through here so a nested tree target written by
/// [`write_position`] keeps the description key the same way [`record_for`] and [`write_back`] do.
fn record_of(
    scope: &Scope<'_>,
    id: Uuid,
    data: &MutableData,
    projection: Key,
) -> Result<EntryRecord, WriteError> {
    let pinned = if data.kind() == TargetKind::Tree {
        pinned_description(scope, &projection)?
    } else {
        None
    };

    EntryRecord::of(id, data, projection)
        .map(|record| record.with_pinned_description(pinned))
        .map_err(tree_failure)
}

/// The structure a tree works from: what is staged when anything is, what it records otherwise.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when either structure cannot be read.
pub fn base_structure(scope: &Scope<'_>, tree: &Tree) -> Result<TreeStructure, WriteError> {
    if let Some(staged) = tree.staging().structure().map_err(tree_failure)? {
        return Ok(staged);
    }

    scope
        .runtime
        .block_on(tree.recorded_structure(scope.layout, scope.index, scope.store))
        .map_err(tree_failure)
}

/// The position `structure` holds at `relative`, directly or inside a tree target on the way.
///
/// It answers the record the structure carries, which is what a caller preserving a position
/// across a move, or resolving one apart from where the work stands, needs.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when a structure or a node it pins cannot be read.
pub fn record_at(
    scope: &Scope<'_>,
    structure: &TreeStructure,
    relative: &str,
) -> Result<Option<EntryRecord>, WriteError> {
    inside(scope, structure, relative, &mut Vec::new())
}

/// What `path` names: a position of the Layout, a position of a tree, or nothing this build reads
/// as a position.
///
/// The Layout is read first, because a path it names is an entry of its own even when a tree stands
/// over the directory. A path inside a tree is read against the tree's staged structure, or what the
/// tree records when nothing is staged, and a path inside a tree a position pins is read against
/// that version's own structure, as deep as the positions go.
///
/// # Errors
///
/// Returns [`WriteError::Layout`] when the Layout cannot be read, and [`WriteError::Tree`] or
/// [`WriteError::Storage`] when a structure or a node cannot be.
pub fn locate(scope: &Scope<'_>, path: &LayoutPath) -> Result<Option<Located>, WriteError> {
    if let Some(id) = scope.layout.id_of(path)
        && let Some(data) = scope.layout.entry(id)
    {
        return Ok(Some(Located {
            id,
            data,
            position: Position::Layout(path.clone()),
        }));
    }

    let disk = scope.workspace.get_root().join(path.to_path_buf());
    let Ok(tree) = Tree::locate(scope.workspace.get_root(), &disk) else {
        return Ok(None);
    };

    let relative = relative_in(&tree, path)?;
    if relative.is_empty() {
        return Ok(None);
    }

    let structure = base_structure(scope, &tree)?;
    let Some(record) = inside(scope, &structure, &relative, &mut Vec::new())? else {
        return Ok(None);
    };

    Ok(Some(Located {
        id: record.id(),
        data: record.data(),
        position: Position::Entry {
            tree,
            path: relative,
        },
    }))
}

/// Writes the position `located` is at as `data` says, at the version `data` names.
///
/// A Layout entry is updated where it is. A position of a tree replaces the record the tree's staging
/// area holds for it, or adds one where the path holds no position yet, and writes the staging
/// structure with the entry change a commit would name, all under the lock the staging area is
/// changed under. The tree's version is not committed here: a run that names the tree's root does
/// that.
///
/// # Errors
///
/// Returns [`WriteError::Layout`] when the Layout cannot be written, [`WriteError::Tree`] when the
/// version or a structure cannot be read or the staging area cannot be written, and
/// [`WriteError::Precondition`] when the tree does not hold the position outright: one held inside a
/// tree that is itself pinned is another version's structure, and writing it takes a run that makes
/// that version.
pub fn write_back(
    scope: &Scope<'_>,
    located: &Located,
    data: &MutableData,
) -> Result<(), WriteError> {
    match &located.position {
        Position::Layout(_) => write_back_projecting(scope, located, data, None),
        Position::Entry { .. } => {
            let projection = projection_of(scope, data.version())?;

            write_back_projecting(scope, located, data, Some(projection))
        }
    }
}

/// Writes the position `located` is at as `data` says, projecting to what the caller already read.
///
/// It is [`write_back`] with the store key in hand: a run that brought a version's content in knows
/// what that version holds, and the record it writes names the key the content came out of rather
/// than one read again from the version. `None` reads the key, which is what a run that only holds
/// the version does; a position of the Layout is written without it either way.
///
/// # Errors
///
/// Returns what [`write_back`] does.
pub fn write_back_projecting(
    scope: &Scope<'_>,
    located: &Located,
    data: &MutableData,
    projection: Option<Key>,
) -> Result<(), WriteError> {
    match &located.position {
        Position::Layout(_) => {
            scope
                .layout
                .update_entry(located.id, data.clone())
                .map_err(|error| WriteError::Layout {
                    reason: error.to_string(),
                })
        }
        Position::Entry { tree, path } => {
            let projection = match projection {
                Some(projection) => projection,
                None => projection_of(scope, data.version())?,
            };
            let record = record_of(scope, located.id, data, projection)?;

            store(scope, tree, path, record)
        }
    }
}

/// Writes the version `data` names at `path` of `tree`, as the run that recorded it sees it.
///
/// A path the tree's own structure holds, or holds as a plain file, is written by [`write_back`],
/// which replaces the position there or adds one. A path inside a tree the structure pins is a place
/// of that version, so it is written by [`write_inside`]: the run makes a version of the pinned
/// structure with the words it was given, then each structure that pins it outward.
///
/// # Errors
///
/// Returns what [`write_back`] and [`write_inside`] do.
pub fn write_position(
    scope: &Scope<'_>,
    tree: &Tree,
    at: &str,
    id: Uuid,
    data: &MutableData,
    creator: &str,
    message: &str,
) -> Result<(), WriteError> {
    let structure = base_structure(scope, tree)?;
    let (links, _) = links_of(scope, &structure, at)?;

    if links.is_empty() {
        let located = Located {
            id,
            data: data.clone(),
            position: Position::Entry {
                tree: tree.clone(),
                path: at.to_owned(),
            },
        };

        return write_back(scope, &located, data);
    }

    let projection = projection_of(scope, data.version())?;
    let record = record_of(scope, id, data, projection)?;

    write_inside(scope, tree, at, &record, creator, message)
}

/// Writes `data` at the place `located` names, with the words a version made inside a pinned tree
/// says.
///
/// A Layout entry is updated where it is. A place of a tree is written by [`write_position`], which
/// makes the versions a place held inside a pinned tree needs.
///
/// # Errors
///
/// Returns what [`write_back`] and [`write_position`] do.
pub fn write_located(
    scope: &Scope<'_>,
    located: &Located,
    data: &MutableData,
    creator: &str,
    message: &str,
) -> Result<(), WriteError> {
    match &located.position {
        Position::Layout(_) => write_back(scope, located, data),
        Position::Entry { tree, path } => {
            write_position(scope, tree, path, located.id, data, creator, message)
        }
    }
}

/// A tree a place is inside, and the path from that tree's root.
///
/// It is the answer a run that puts something somewhere asks first: a place inside a tree is held by
/// that tree's staging area rather than by the Layout, and one at a tree's own root is the tree
/// itself rather than a place of it.
#[derive(Debug, Clone)]
pub struct InsideTree {
    /// The tree that holds the place.
    pub tree: Tree,
    /// The path from the tree's root, `/` separated.
    pub path: String,
}

/// The tree a place at `path` is inside, with the path from its root, when a tree holds the place.
///
/// A place at a tree's own root is not inside it: that is where the tree itself goes.
#[must_use]
pub fn tree_of(root: &Path, path: &LayoutPath) -> Option<InsideTree> {
    let disk = normalize(&root.join(path.to_path_buf()));
    let tree = Tree::locate(root, &disk).ok()?;
    let relative = relative_in(&tree, path).ok()?;

    (!relative.is_empty()).then_some(InsideTree {
        tree,
        path: relative,
    })
}

/// The position a place at `path` is written as: inside a tree when one holds it, else the Layout.
#[must_use]
pub fn place_at(root: &Path, path: &LayoutPath) -> Position {
    tree_of(root, path).map_or_else(
        || Position::Layout(path.clone()),
        |inside| Position::Entry {
            tree: inside.tree,
            path: inside.path,
        },
    )
}

/// Where the two paths a filesystem operation names sit.
///
/// An operation that moves or copies something usually moves a path of the Layout, but a path inside
/// a tree is a place the tree's staging area holds, and the same operation has to write that instead.
/// The source is what it names, which may be nothing the records hold, and the destination is where a
/// place would be written, whether or not anything is there yet.
#[derive(Debug, Clone)]
pub struct Places {
    /// What the source names, or nothing when it names no place this Workspace holds.
    pub from: Option<Located>,
    /// Where the destination lands.
    pub to: Position,
    /// The path of the source, from the Workspace root.
    pub from_path: LayoutPath,
    /// The path of the destination, from the Workspace root.
    pub to_path: LayoutPath,
}

impl Places {
    /// Whether a tree holds either end, which is what makes the operation the tree's to record.
    ///
    /// A pair of paths the Layout names both is left to the Layout, which has its own plan for it.
    #[must_use]
    pub fn involves_tree(&self) -> bool {
        matches!(self.to, Position::Entry { .. })
            || matches!(
                self.from.as_ref().map(|located| &located.position),
                Some(Position::Entry { .. })
            )
    }
}

/// One Workspace's records, owned together: the Layout, the index, the store and the runtime a run
/// reads and writes them with.
///
/// A filesystem operation resolves its Workspace from the paths it was given rather than from where
/// the run was made, so it cannot take the resources a command is handed; this opens the four from
/// the Workspace itself.
pub struct Records {
    /// The Workspace the records belong to.
    held: Workspace,
    /// The Layout the Workspace works in.
    layout: Layout,
    /// The index the versions are read from.
    index: VCSIndex,
    /// The store the content and the nodes are read from.
    store: StorageSet,
    /// The runtime the asynchronous reads run on.
    runtime: tokio::runtime::Runtime,
}

impl Records {
    /// The records of `held`, when it works in a Layout of its own.
    ///
    /// A Workspace with no Layout is a directory a filesystem operation is the filesystem's alone
    /// for, which is what `None` says.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::NoIndex`] when the Workspace has no index, [`WriteError::Storage`] when
    /// its store cannot be opened, and [`WriteError::Internal`] when the runtime cannot be made.
    pub fn open(held: Workspace) -> Result<Option<Self>, WriteError> {
        let Some(layout) = held.layout_if_there().ok().flatten() else {
            return Ok(None);
        };
        let index = VCSIndex::locate(held.get_root()).ok_or(WriteError::NoIndex)?;
        let store = held.storage_set()?;
        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        Ok(Some(Self {
            held,
            layout,
            index,
            store,
            runtime,
        }))
    }

    /// The reads a resolution makes.
    #[must_use]
    pub const fn scope(&self) -> Scope<'_> {
        Scope {
            workspace: &self.held,
            layout: &self.layout,
            index: &self.index,
            store: &self.store,
            runtime: &self.runtime,
        }
    }

    /// The Layout the Workspace works in.
    #[must_use]
    pub const fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The directory the Workspace is rooted at.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.held.get_root()
    }

    /// The path `disk` is at, from the Workspace root, when it is inside it.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::InvalidPath`] when a component of the path names no Layout path, such
    /// as a file name holding a backslash.
    pub fn path_of(&self, disk: &Path) -> Result<Option<LayoutPath>, WriteError> {
        let root = normalize(self.held.get_root());
        let absolute = normalize(disk);
        let Ok(relative) = absolute.strip_prefix(&root) else {
            return Ok(None);
        };
        if relative.as_os_str().is_empty() {
            return Ok(None);
        }

        LayoutPath::from_relative(relative)
            .map(Some)
            .map_err(|error| WriteError::InvalidPath {
                path: disk.display().to_string(),
                reason: error.to_string(),
            })
    }
}

/// The positions `from` and `to` name, when both are paths this Workspace holds.
///
/// # Errors
///
/// Returns what [`locate`] does when the source cannot be read, and [`WriteError::InvalidPath`]
/// when either path names no Layout path.
pub fn places(records: &Records, from: &Path, to: &Path) -> Result<Option<Places>, WriteError> {
    let (Some(from_path), Some(to_path)) = (records.path_of(from)?, records.path_of(to)?) else {
        return Ok(None);
    };

    let scope = records.scope();

    Ok(Some(Places {
        from: locate(&scope, &from_path)?,
        to: place_at(records.root(), &to_path),
        from_path,
        to_path,
    }))
}

/// Takes the place `located` names out of what holds it.
///
/// A position of the Layout is an entry the Layout stops naming. A position of a tree leaves the
/// tree's staged structure, which is written with the entry change the removal leaves; the work is
/// not touched, since what happens to the content is the caller's to do. A tree's version is still
/// committed by a run that names its root.
///
/// # Errors
///
/// Returns [`WriteError::Layout`] when the Layout cannot be written, and [`WriteError::Tree`] when
/// the structure or the staging area cannot be read or written.
pub fn remove(scope: &Scope<'_>, located: &Located) -> Result<(), WriteError> {
    match &located.position {
        Position::Layout(_) => {
            scope
                .layout
                .remove_entry(located.id)
                .map_err(|error| WriteError::Layout {
                    reason: error.to_string(),
                })
        }
        Position::Entry { tree, path } => drop_at(scope, tree, path),
    }
}

/// Takes the position at `path` out of the tree's staged structure, keeping everything else.
///
/// A path the structure holds no position for is left alone rather than written over: a staging area
/// that was empty stays empty, so a tree with nothing staged does not become one with a structure it
/// would have to commit.
fn drop_at(scope: &Scope<'_>, tree: &Tree, path: &str) -> Result<(), WriteError> {
    let recorded = scope
        .runtime
        .block_on(tree.recorded_structure(scope.layout, scope.index, scope.store))
        .map_err(tree_failure)?;

    let staging = tree.staging();
    let guard =
        scope
            .runtime
            .block_on(staging.lock())
            .map_err(|error| WriteError::Precondition {
                what: path.to_owned(),
                reason: error.to_string(),
            })?;

    let staged = staging
        .structure()
        .map_err(tree_failure)?
        .unwrap_or_else(|| recorded.clone());

    if staged.entry(path).is_none() {
        drop(guard);

        return Ok(());
    }

    let entries: Vec<TreeEntry> = staged
        .entries()
        .iter()
        .filter(|entry| entry.path() != path)
        .cloned()
        .collect();

    let staged =
        TreeStructure::build(staged.description().copied(), entries).map_err(tree_failure)?;
    let written = staging
        .write_staged(&recorded, &staged)
        .map_err(tree_failure);

    drop(guard);

    written
}

/// Leaves the directory at `at` a tree of its own: a staging area, the baseline of the version
/// `data` names, and the `Uuid` the Layout will know it by.
///
/// It is what a place that pinned a tree leaves behind when it becomes a path of the Layout: the
/// directory holds the version's content, and the mark is what makes that content a tree the
/// Workspace works in rather than a directory of the tree it came from.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the mark, the version's structure or the baseline cannot be
/// written, and [`WriteError::Storage`] when the nodes cannot be read.
pub fn mark_tree(
    scope: &Scope<'_>,
    at: &Path,
    id: Uuid,
    data: &MutableData,
) -> Result<(), WriteError> {
    Staging::new(at).ensure_store().map_err(tree_failure)?;

    let tree = Tree::open(scope.workspace.get_root(), at).map_err(tree_failure)?;
    let version = data.version();
    let structure = scope
        .runtime
        .block_on(read_structure(scope.index, scope.store, &version))
        .map_err(tree_failure)?;

    tree.baseline()
        .write_structure(&structure, &version)
        .map_err(tree_failure)?;
    tree.write_local_id(id).map_err(tree_failure)
}

/// Takes the tree mark off the directory at `at`, with the staging area it held.
///
/// It is what a tree becomes when it stops being one: the directory is a place of another tree, or a
/// plain directory of the work, and a mark left behind would say it is a tree of its own.
///
/// # Errors
///
/// Returns [`WriteError::Io`] when the mark is there and cannot be removed.
pub fn unmark_tree(at: &Path) -> Result<(), WriteError> {
    let mark = at.join(MARK);

    // A file, a link or a directory that carries no mark is already what this leaves: only a mark
    // that is there is removed, so a place that never was a tree is not a failure.
    if !mark.is_dir() {
        return Ok(());
    }

    std::fs::remove_dir_all(&mark).map_err(|error| WriteError::Io {
        path: mark.display().to_string(),
        reason: error.to_string(),
    })
}

/// Writes the place `located` names, making it rather than changing what is there.
///
/// A path of the Layout gets the entry the place holds, whether or not one stood there before. A place
/// of a tree is written by [`write_back`], which replaces the record the tree staged for it or adds one
/// where the path holds none.
///
/// # Errors
///
/// Returns [`WriteError::Layout`] when the Layout cannot be written, and what [`write_back`] does for a
/// place of a tree.
pub fn create(scope: &Scope<'_>, located: &Located) -> Result<(), WriteError> {
    match &located.position {
        Position::Layout(path) => {
            let mut batch = scope.layout.batch();

            batch
                .create_file(located.id, located.data.clone(), path)
                .map_err(layout_failure)?;
            batch.commit().map_err(layout_failure)
        }
        Position::Entry { .. } => write_back(scope, located, &located.data),
    }
}

/// Places `record` at `path` in the tree's staged structure, replacing a position there or adding
/// one where the path holds none.
///
/// It is [`write_back`] with the record already built: a move carries the record it already had
/// rather than reading its projection and pinned description again.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the structure or the staging area cannot be read or written,
/// and [`WriteError::Precondition`] when the position lies inside a tree this run does not make a
/// version of.
pub fn place(
    scope: &Scope<'_>,
    tree: &Tree,
    path: &str,
    record: EntryRecord,
) -> Result<(), WriteError> {
    store(scope, tree, path, record)
}

/// Writes `record` at `path` in the staging area, taking the lock the staging area is changed
/// under.
///
/// A path the staged structure holds is replaced where it is, and one it holds as a plain file, or
/// not at all, is given a position of its own. A path the structure holds no position for, but that
/// is inside a position pinning a tree, is another version's structure: this build does not write it,
/// and refuses rather than writing half of it.
fn store(
    scope: &Scope<'_>,
    tree: &Tree,
    path: &str,
    record: EntryRecord,
) -> Result<(), WriteError> {
    let recorded = scope
        .runtime
        .block_on(tree.recorded_structure(scope.layout, scope.index, scope.store))
        .map_err(tree_failure)?;

    let staging = tree.staging();
    let guard =
        scope
            .runtime
            .block_on(staging.lock())
            .map_err(|error| WriteError::Precondition {
                what: path.to_owned(),
                reason: error.to_string(),
            })?;

    let staged = staging
        .structure()
        .map_err(tree_failure)?
        .unwrap_or_else(|| recorded.clone());

    let held = staged
        .entries()
        .iter()
        .position(|entry| entry.path() == path);

    if held.is_none() && pinned_prefix(&staged, path).is_some() {
        return Err(WriteError::Precondition {
            what: path.to_owned(),
            reason: "the position is held inside a tree this run does not make a version of"
                .to_owned(),
        });
    }

    let mut entries = staged.entries().to_vec();
    match held {
        Some(at) => entries[at] = TreeEntry::entry(path, record),
        None => entries.push(TreeEntry::entry(path, record)),
    }

    let staged =
        TreeStructure::build(staged.description().copied(), entries).map_err(tree_failure)?;

    let written = staging
        .write_staged(&recorded, &staged)
        .map_err(tree_failure);

    drop(guard);

    written
}

/// Whether `tree` holds the position at `path` outright, rather than inside a tree it pins.
///
/// It is the question a run asks before writing: an outright position is replaced in the tree's own
/// structure, and one held inside a pinned tree is written by [`write_inside`].
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the structure cannot be read.
pub fn holds(scope: &Scope<'_>, tree: &Tree, path: &str) -> Result<bool, WriteError> {
    let structure = base_structure(scope, tree)?;

    Ok(structure
        .entry(path)
        .is_some_and(|entry| entry.kind() == EntryKind::Entry))
}

/// Where a position at a path would be held once placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    /// In the tree's own structure.
    Direct,
    /// Inside a tree a position pins, which placing one there makes a version of.
    Nested,
}

/// Whether a position may be placed at `path` in `tree`, and where it would be held.
///
/// A path that already holds a position, file, link or directory is taken, and so is a path under a
/// file or a link. A path under a tree a position pins is free when the pinned structure holds
/// nothing there.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the structure or a pinned structure cannot be read.
pub fn place_free(
    scope: &Scope<'_>,
    tree: &Tree,
    path: &str,
) -> Result<Option<PlaceKind>, WriteError> {
    let mut structure = base_structure(scope, tree)?;
    let parts: Vec<&str> = path.split('/').collect();
    let mut nested = false;
    let mut seen: Vec<Key> = Vec::new();
    let mut prefix = String::new();

    for (index, part) in parts.iter().enumerate() {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        let leaf = index + 1 == parts.len();

        let Some(entry) = structure.entry(&prefix).cloned() else {
            return Ok(Some(if nested {
                PlaceKind::Nested
            } else {
                PlaceKind::Direct
            }));
        };

        if leaf {
            return Ok(None);
        }

        match entry.kind() {
            EntryKind::Directory => {}
            EntryKind::Entry => {
                let Some(record) = entry.record() else {
                    return Ok(None);
                };
                if !record.is_tree() {
                    return Ok(None);
                }

                let projection = *record.projection();
                if seen.contains(&projection) || seen.len() >= MAX_DEPTH {
                    return Ok(None);
                }
                seen.push(projection);
                structure = scope
                    .runtime
                    .block_on(TreeReader::new(scope.store, projection).structure())
                    .map_err(tree_failure)?;
                nested = true;
            }
            EntryKind::File | EntryKind::Symlink => return Ok(None),
        }
    }

    Ok(Some(if nested {
        PlaceKind::Nested
    } else {
        PlaceKind::Direct
    }))
}

/// Writes a position held inside a tree that is itself pinned, as a version of that tree.
///
/// A path inside a position that pins a tree is not a place the tree's own structure holds: it is a
/// place of the version the outer position pins, so writing it makes a version of that structure,
/// then a version of the structure that pins it, outward, each written with the run's message. The
/// outermost position is what the tree's staging area holds, and only its record is written there,
/// under the staging lock; a failure before that leaves the staging area as it was.
///
/// `record` is what the path is written as, its version already made: this writes the versions the
/// structure needs to hold it, not the content it names.
///
/// # Errors
///
/// Returns [`WriteError::Precondition`] when `at` is held by the tree outright, which is a position
/// [`write_back`] writes, or when a version on the way cannot be read; and
/// [`WriteError::Tree`], [`WriteError::Storage`], [`WriteError::Index`] or [`WriteError::Layout`]
/// when a structure, a node, a version or the staging area cannot be written.
pub fn write_inside(
    scope: &Scope<'_>,
    tree: &Tree,
    at: &str,
    record: &EntryRecord,
    creator: &str,
    message: &str,
) -> Result<(), WriteError> {
    let structure = base_structure(scope, tree)?;
    let (links, leaf) = links_of(scope, &structure, at)?;

    let Some(outer) = links.first() else {
        return Err(WriteError::Precondition {
            what: at.to_owned(),
            reason: "the position is held by this tree outright".to_owned(),
        });
    };
    let outer = outer.clone();

    let written = write_level(
        scope,
        &links,
        0,
        &leaf,
        LeafEdit::Place(record),
        creator,
        message,
    )?;

    let data = outer
        .record
        .data()
        .renewed(outer.record.owner().map(str::to_owned), written.version);
    let pinned = EntryRecord::of(outer.record.id(), &data, written.root)
        .map_err(tree_failure)?
        .with_pinned_description(Some(written.description));

    write_back(
        scope,
        &Located {
            id: outer.record.id(),
            data: pinned.data(),
            position: Position::Entry {
                tree: tree.clone(),
                path: outer.at,
            },
        },
        &pinned.data(),
    )
}

/// Takes a position held inside a tree a pinned position names out of it, as a version of that tree.
///
/// It is the removal half of [`write_inside`]: the innermost structure is written without the
/// position, each structure pinning it moves to the new version, and the outermost record is
/// written into the tree's staging area. A position the tree holds outright is taken out by
/// [`remove`], which writes no version.
///
/// # Errors
///
/// Returns [`WriteError::Precondition`] when `at` is held outright or the positions on the way
/// name each other, and what [`write_inside`] names for the writes.
pub fn remove_position(
    scope: &Scope<'_>,
    tree: &Tree,
    at: &str,
    creator: &str,
    message: &str,
) -> Result<(), WriteError> {
    let structure = base_structure(scope, tree)?;
    let (links, leaf) = links_of(scope, &structure, at)?;

    let Some(outer) = links.first() else {
        return Err(WriteError::Precondition {
            what: at.to_owned(),
            reason: "the position is held by this tree outright".to_owned(),
        });
    };
    let outer = outer.clone();

    let written = write_level(scope, &links, 0, &leaf, LeafEdit::Remove, creator, message)?;

    let data = outer
        .record
        .data()
        .renewed(outer.record.owner().map(str::to_owned), written.version);
    let pinned = EntryRecord::of(outer.record.id(), &data, written.root)
        .map_err(tree_failure)?
        .with_pinned_description(Some(written.description));

    write_back(
        scope,
        &Located {
            id: outer.record.id(),
            data: pinned.data(),
            position: Position::Entry {
                tree: tree.clone(),
                path: outer.at,
            },
        },
        &pinned.data(),
    )
}

/// One position pinned on the way to a place, and the structure it pins.
#[derive(Debug, Clone)]
struct Link {
    /// The path of the position, relative to the structure that holds it.
    at: String,
    /// What the position records.
    record: EntryRecord,
    /// The structure the record pins.
    structure: TreeStructure,
}

/// The versions made on the way down, innermost first.
#[derive(Debug, Clone, Copy)]
struct Written {
    /// The version the structure became.
    version: Blake3Hash,
    /// The key of the root node of that version.
    root: Key,
    /// The key of the description object that version names.
    description: Key,
}

/// The positions `at` is held under, outermost first, and the place of it in the innermost
/// structure.
fn links_of(
    scope: &Scope<'_>,
    structure: &TreeStructure,
    at: &str,
) -> Result<(Vec<Link>, String), WriteError> {
    let mut links: Vec<Link> = Vec::new();
    let mut level = structure.clone();
    let mut remaining = at.to_owned();
    let mut seen: Vec<Key> = Vec::new();

    while let Some((prefix, record)) = pinned_prefix(&level, &remaining) {
        let projection = *record.projection();
        if seen.contains(&projection) || links.len() >= MAX_DEPTH {
            return Err(WriteError::Precondition {
                what: at.to_owned(),
                reason: "the positions on the way down name each other".to_owned(),
            });
        }
        seen.push(projection);

        let inner = scope
            .runtime
            .block_on(TreeReader::new(scope.store, projection).structure())
            .map_err(tree_failure)?;

        remaining.drain(..=prefix.len());
        links.push(Link {
            at: prefix,
            record: record.clone(),
            structure: inner.clone(),
        });
        level = inner;
    }

    Ok((links, remaining))
}

/// The first position of `structure` that `at` is inside and that pins a tree.
fn pinned_prefix<'a>(structure: &'a TreeStructure, at: &str) -> Option<(String, &'a EntryRecord)> {
    let mut prefix = String::new();
    for part in at.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);

        if prefix.len() >= at.len() {
            return None;
        }

        let held = structure
            .entry(&prefix)
            .and_then(TreeEntry::record)
            .filter(|record| record.is_tree());
        if let Some(record) = held {
            return Some((prefix, record));
        }
    }

    None
}

/// The version of the structure `links[i]` holds, with the change applied.
///
/// The change is the leaf when this is the innermost structure, and the new version of the position
/// below it otherwise: a structure is written only once what it holds is written.
#[derive(Clone, Copy)]
enum LeafEdit<'a> {
    /// Replace or add the leaf with the record.
    Place(&'a EntryRecord),
    /// Take the leaf out, leaving everything else the structure holds.
    Remove,
}

fn write_level(
    scope: &Scope<'_>,
    links: &[Link],
    at: usize,
    leaf: &str,
    edit: LeafEdit<'_>,
    creator: &str,
    message: &str,
) -> Result<Written, WriteError> {
    let link = &links[at];
    let mut entries = link.structure.entries().to_vec();

    if at + 1 == links.len() {
        match edit {
            LeafEdit::Place(record) => {
                match entries.iter().position(|entry| entry.path() == leaf) {
                    Some(position) => {
                        entries[position] = TreeEntry::entry(leaf.to_owned(), record.clone());
                    }
                    None => entries.push(TreeEntry::entry(leaf.to_owned(), record.clone())),
                }
            }
            LeafEdit::Remove => {
                if let Some(position) = entries.iter().position(|entry| entry.path() == leaf) {
                    entries.remove(position);
                }
            }
        }
    } else {
        let written = write_level(scope, links, at + 1, leaf, edit, creator, message)?;
        let below = &links[at + 1];

        let Some(position) = entries.iter().position(|entry| entry.path() == below.at) else {
            return Err(WriteError::Precondition {
                what: below.at.clone(),
                reason: "the position the tree is read through is not here".to_owned(),
            });
        };

        let data = below
            .record
            .data()
            .renewed(below.record.owner().map(str::to_owned), written.version);
        let pinned = EntryRecord::of(below.record.id(), &data, written.root)
            .map_err(tree_failure)?
            .with_pinned_description(Some(written.description));

        entries[position] = TreeEntry::entry(below.at.clone(), pinned);
    }

    let structure = TreeStructure::build(None, entries).map_err(tree_failure)?;

    version_of_structure(scope, &structure, link.record.version(), creator, message)
}

/// Writes `structure` as the version after `base`, with `message` as what the version says.
///
/// The message is content of its own: a version's words are a description object the root node
/// names, which is why the record that pins this version keeps the key beside the projection.
fn version_of_structure(
    scope: &Scope<'_>,
    structure: &TreeStructure,
    base: Blake3Hash,
    creator: &str,
    message: &str,
) -> Result<Written, WriteError> {
    let description = scope
        .runtime
        .block_on(scope.store.write_object(message.as_bytes(), Codec::Raw))
        .map_err(|error| WriteError::Storage {
            reason: error.to_string(),
        })?;

    let rooted = structure.clone().with_description(Some(description));
    let nodes = TreeNodes::from_structure(&rooted).map_err(tree_failure)?;

    for (_, bytes) in nodes.encoded() {
        scope
            .runtime
            .block_on(scope.store.write_tree(&bytes))
            .map_err(|error| WriteError::Storage {
                reason: error.to_string(),
            })?;
    }

    let root = nodes.root();
    let number = version_number(scope, base)?;
    let written = write_file_version(scope.index, &root, &base, number, None, creator, message)?;

    Ok(Written {
        version: *written.version.digest(),
        root,
        description,
    })
}

/// The number of the version `base` on its chain.
fn version_number(scope: &Scope<'_>, base: Blake3Hash) -> Result<u64, WriteError> {
    let object = scope
        .runtime
        .block_on(scope.index.read(Key::new(base)))
        .map_err(|error| WriteError::Index {
            reason: error.reason(),
        })?;
    let version = object.expect_version().map_err(|error| WriteError::Index {
        reason: error.to_string(),
    })?;

    scope
        .runtime
        .block_on(scope.index.version_num(&version))
        .map_err(|error| WriteError::Index {
            reason: format!("{error:?}"),
        })
}

/// Every position `structure` holds, the ones inside pinned trees included.
///
/// A position pinning a tree holds another structure, so what it leads to is read the way a tree is.
/// A projection already on the way down is a cycle this build did not write and is not followed
/// twice; a chain deeper than [`MAX_DEPTH`] is not followed either.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when a structure or a node cannot be read.
pub fn occurrences(
    scope: &Scope<'_>,
    structure: &TreeStructure,
) -> Result<Vec<Occurrence>, WriteError> {
    let mut found = Vec::new();
    collect(scope, structure, "", &mut Vec::new(), &mut found)?;

    Ok(found)
}

/// Adds every position of `structure` to `found`, and what each pinned tree holds.
fn collect(
    scope: &Scope<'_>,
    structure: &TreeStructure,
    prefix: &str,
    seen: &mut Vec<Key>,
    found: &mut Vec<Occurrence>,
) -> Result<(), WriteError> {
    for entry in structure.entries() {
        let Some(record) = entry.record() else {
            continue;
        };

        let at = if prefix.is_empty() {
            entry.path().to_owned()
        } else {
            format!("{prefix}/{}", entry.path())
        };
        found.push(Occurrence {
            path: at.clone(),
            record: record.clone(),
        });

        if !record.is_tree() || seen.len() >= MAX_DEPTH {
            continue;
        }

        let projection = *record.projection();
        if seen.contains(&projection) {
            continue;
        }

        let inner = scope
            .runtime
            .block_on(TreeReader::new(scope.store, projection).structure())
            .map_err(tree_failure)?;

        seen.push(projection);
        collect(scope, &inner, &at, seen, found)?;
        seen.pop();
    }

    Ok(())
}

/// The record `structure` holds at `relative`, or inside a pinned tree on the way to it.
///
/// A path that names a position is that position, and a path under a position is none: what a
/// position stands for is the version it pins, not directories of its own. A prefix that names a
/// pinned tree is followed into that version's structure, so a path inside one reads the way a path
/// of the tree itself does.
fn inside(
    scope: &Scope<'_>,
    structure: &TreeStructure,
    relative: &str,
    seen: &mut Vec<Key>,
) -> Result<Option<EntryRecord>, WriteError> {
    if let Some(record) = structure.entry(relative).and_then(TreeEntry::record) {
        return Ok(Some(record.clone()));
    }

    let mut prefix = String::new();
    for part in relative.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);

        if prefix.len() >= relative.len() {
            break;
        }

        let pinned = structure
            .entry(&prefix)
            .and_then(TreeEntry::record)
            .filter(|record| record.is_tree());
        let Some(record) = pinned else {
            continue;
        };

        let projection = *record.projection();
        if seen.contains(&projection) || seen.len() >= MAX_DEPTH {
            return Ok(None);
        }

        let inner = scope
            .runtime
            .block_on(TreeReader::new(scope.store, projection).structure())
            .map_err(tree_failure)?;

        seen.push(projection);
        let found = inside(scope, &inner, &relative[prefix.len() + 1..], seen)?;
        seen.pop();

        return Ok(found);
    }

    Ok(None)
}

/// The description the root node of the tree `projection` names carries, when it carries one.
///
/// What a tree version says is part of its root node, so a position pinning a tree keeps the key
/// beside the projection: a reading of the work builds the root the version names with it.
fn pinned_description(scope: &Scope<'_>, projection: &Key) -> Result<Option<Key>, WriteError> {
    let node = scope
        .runtime
        .block_on(scope.store.node(projection))
        .map_err(|error| WriteError::Storage {
            reason: error.to_string(),
        })?;

    Ok(node.description().copied())
}

/// The path of `layout_path` from the root of `tree`.
fn relative_in(tree: &Tree, layout_path: &LayoutPath) -> Result<String, WriteError> {
    let at = tree
        .layout_path()
        .map_err(tree_failure)?
        .as_str()
        .to_owned();
    if at.is_empty() {
        return Ok(layout_path.as_str().to_owned());
    }

    Ok(layout_path
        .as_str()
        .strip_prefix(&format!("{at}/"))
        .unwrap_or_default()
        .to_owned())
}

/// A tree failure as the write reports it.
// `map_err` hands the error over rather than borrowing it, which is the signature this fits.
#[allow(
    clippy::needless_pass_by_value,
    reason = "`map_err` passes the error by value, and the write reports what it says"
)]
fn tree_failure(error: rorolala_tree::TreeError) -> WriteError {
    WriteError::Tree {
        reason: error.to_string(),
    }
}

/// A Layout failure as the write reports it.
// `map_err` hands the error over rather than borrowing it, which is the signature this fits.
#[allow(
    clippy::needless_pass_by_value,
    reason = "`map_err` passes the error by value, and the write reports what it says"
)]
fn layout_failure(error: rorolala_layout::LayoutError) -> WriteError {
    WriteError::Layout {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::{EntryKind as TargetKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::{Codec, Key, RorolalaStorage, StorageSet};
    use rorolala_tree::{
        EntryRecord, EntryUpdate, FileMode, Tree, TreeEntry, TreeNodes, TreeReader, TreeStructure,
    };
    use rorolala_utils_location::Locate as _;
    use rorolala_vcs::{ComputeBlake3, Creator, Message, VCSIndex, Version};
    use rorolala_workspace::Workspace;
    use uuid::Uuid;

    use super::{
        Position, Scope, locate, occurrences, projection_of, write_back, write_inside,
        write_position,
    };
    use crate::write::WriteError;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-entry-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// A Workspace with a tree at `art` inside it, and the reads a resolution makes.
    struct Held {
        dir: PathBuf,
        workspace: Workspace,
        layout: Layout,
        tree: Tree,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
    }

    fn held(label: &str) -> Held {
        let dir = scratch(label);
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = Layout::open(dir.join("layout")).unwrap();

        let root = dir.join("art");
        fs::create_dir_all(root.join(".rola-tree")).unwrap();
        let tree = Tree::open(&dir, &root).unwrap();

        let index = VCSIndex::create(dir.join(".rola/index"));
        let store = StorageSet::sole(RorolalaStorage::create(dir.join(".rola/storage")));
        let runtime = tokio::runtime::Runtime::new().unwrap();

        Held {
            dir,
            workspace,
            layout,
            tree,
            index,
            store,
            runtime,
        }
    }

    impl Held {
        fn scope(&self) -> Scope<'_> {
            Scope {
                workspace: &self.workspace,
                layout: &self.layout,
                index: &self.index,
                store: &self.store,
                runtime: &self.runtime,
            }
        }

        fn stage(&self, structure: &TreeStructure) {
            self.tree.staging().write_structure(structure).unwrap();
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// The Layout path `text` names.
    fn at(text: &str) -> LayoutPath {
        LayoutPath::new(text).unwrap()
    }

    /// The data a record of `id` at `version` carries.
    fn data(version: [u8; 32], target: TargetKind) -> MutableData {
        MutableData::new(Some("alice".to_owned()), version, "a scene".to_owned()).with_kind(target)
    }

    /// The data a test names a version of `seed` with.
    fn seed(seed: u8) -> [u8; 32] {
        [seed; 32]
    }

    /// A position at `path` pinning `id` at the version `version`, projecting to `projection`.
    fn position(
        path: &str,
        id: u128,
        version: [u8; 32],
        target: TargetKind,
        projection: Key,
    ) -> (String, EntryRecord) {
        let record =
            EntryRecord::of(Uuid::from_u128(id), &data(version, target), projection).unwrap();

        (path.to_owned(), record)
    }

    /// A structure holding the positions given.
    fn structure(entries: impl IntoIterator<Item = (String, EntryRecord)>) -> TreeStructure {
        TreeStructure::build(
            None,
            entries
                .into_iter()
                .map(|(path, record)| TreeEntry::entry(path, record)),
        )
        .unwrap()
    }

    /// Writes `structure` into the store as the nodes it is made of, answering its root key.
    fn hold_nodes(held: &Held, structure: &TreeStructure) -> Key {
        let nodes = TreeNodes::from_structure(structure).unwrap();
        let mut root = None;
        for (key, bytes) in nodes.encoded() {
            held.runtime
                .block_on(held.store.write_tree(&bytes))
                .unwrap();
            root = Some(key);
        }

        root.unwrap()
    }

    /// A version whose variant names `storage` as what the version holds.
    fn version_of(held: &Held, storage: [u8; 32]) -> [u8; 32] {
        let creator = Creator::try_from("me").unwrap();
        let message = Message::try_from("did").unwrap();
        held.runtime
            .block_on(held.index.write(Version::root()))
            .unwrap();
        let variant = Version::root().new_variant(
            storage,
            creator.compute_blake3(),
            message.compute_blake3(),
        );

        held.runtime.block_on(held.index.write(creator)).unwrap();
        held.runtime.block_on(held.index.write(message)).unwrap();
        held.runtime
            .block_on(held.index.write(variant.clone()))
            .unwrap();
        let version = variant.new_version();
        let key = held.runtime.block_on(held.index.write(version)).unwrap();

        *key.digest()
    }

    /// A version of `structure`, written into the store and the index, with `text` as what it says.
    ///
    /// It answers the version, the key of its root node, and the key of the description it names:
    /// what a position pinning the tree keeps.
    fn tree_version(held: &Held, structure: &TreeStructure, text: &str) -> ([u8; 32], Key, Key) {
        let description = held
            .runtime
            .block_on(held.store.write_object(text.as_bytes(), Codec::Raw))
            .unwrap();
        let rooted = structure.clone().with_description(Some(description));
        let nodes = TreeNodes::from_structure(&rooted).unwrap();

        let mut root = None;
        for (key, bytes) in nodes.encoded() {
            held.runtime
                .block_on(held.store.write_tree(&bytes))
                .unwrap();
            root = Some(key);
        }
        let root = root.unwrap();
        let version = version_of(held, *root.digest());

        (version, root, description)
    }

    /// A path the Layout names is a position of the Layout, whatever tree stands over it.
    #[test]
    fn a_path_of_the_layout_is_a_position_of_the_layout() {
        let held = held("layout");
        let id = Uuid::from_u128(1);
        held.layout
            .create_entry(id, data(seed(3), TargetKind::File))
            .unwrap();
        held.layout.create_path(&at("a.psd"), id).unwrap();

        let found = locate(&held.scope(), &at("a.psd")).unwrap().unwrap();

        assert_eq!(found.id, id);
        assert_eq!(found.data.version(), seed(3));
        assert!(matches!(found.position, Position::Layout(_)));
    }

    /// A path of a tree the Layout does not name is a position of that tree, at its own relative
    /// path.
    #[test]
    fn a_path_of_a_tree_is_a_position_of_the_tree() {
        let held = held("tree");
        held.stage(&structure([position(
            "scene.psd",
            2,
            seed(3),
            TargetKind::File,
            Key::new(seed(4)),
        )]));

        let found = locate(&held.scope(), &at("art/scene.psd"))
            .unwrap()
            .unwrap();

        assert_eq!(found.id, Uuid::from_u128(2));
        assert_eq!(found.data.version(), seed(3));
        match found.position {
            Position::Entry { tree, path } => {
                assert_eq!(tree.root(), held.tree.root());
                assert_eq!(path, "scene.psd");
            }
            // PANIC: the test staged a position of the tree, and the Layout names nothing here.
            Position::Layout(_) => panic!("a tree position"),
        }

        // A path of the tree that holds no position is nothing this build reads as one.
        assert!(
            locate(&held.scope(), &at("art/plain.psd"))
                .unwrap()
                .is_none()
        );
    }

    /// A path inside a tree a position pins is a position of that version, named by the path from
    /// the tree's root.
    #[test]
    fn a_path_inside_a_pinned_tree_is_a_position_of_that_version() {
        let held = held("nested");
        let inner = structure([position(
            "a.psd",
            9,
            seed(5),
            TargetKind::File,
            Key::new(seed(6)),
        )]);
        let projection = hold_nodes(&held, &inner);
        held.stage(&structure([(
            "inner".to_owned(),
            EntryRecord::of(
                Uuid::from_u128(8),
                &data(seed(5), TargetKind::Tree),
                projection,
            )
            .unwrap(),
        )]));

        let found = locate(&held.scope(), &at("art/inner/a.psd"))
            .unwrap()
            .unwrap();

        assert_eq!(found.id, Uuid::from_u128(9));
        assert_eq!(found.data.version(), seed(5));
        match found.position {
            Position::Entry { path, .. } => assert_eq!(path, "inner/a.psd"),
            // PANIC: the test reads a path inside a tree, which no Layout entry names.
            Position::Layout(_) => panic!("a tree position"),
        }
    }

    /// A version names what it holds, and that is what a position projects to.
    #[test]
    fn a_version_projects_to_what_its_variant_names() {
        let held = held("projection");
        let version = version_of(&held, seed(7));

        assert_eq!(
            projection_of(&held.scope(), version).unwrap(),
            Key::new(seed(7))
        );
    }

    /// Writing a position of a tree replaces the record the staging area holds and names the change
    /// a commit would carry, with the tree's version left for a run of its own.
    #[test]
    fn writing_a_position_of_a_tree_rewrites_its_staging() {
        let held = held("write-tree");
        held.stage(&structure([position(
            "scene.psd",
            2,
            seed(3),
            TargetKind::File,
            Key::new(seed(4)),
        )]));
        let found = locate(&held.scope(), &at("art/scene.psd"))
            .unwrap()
            .unwrap();

        let version = version_of(&held, seed(9));
        let next = data(version, TargetKind::File);
        write_back(&held.scope(), &found, &next).unwrap();

        let staged = held.tree.staging().structure().unwrap().unwrap();
        let written = staged.entry("scene.psd").unwrap().record().unwrap();
        assert_eq!(written.version(), version);
        assert_eq!(written.projection(), &Key::new(seed(9)));

        let updates = held.tree.staging().entry_updates().unwrap();
        assert_eq!(updates.len(), 1);
        // The tree records nothing yet, so the path came from no position: the change is a `Uuid`
        // that appeared rather than a version that moved.
        assert_eq!(
            updates[0],
            EntryUpdate::Uuid {
                path: "scene.psd".to_owned(),
                old: None,
                new: Uuid::from_u128(2),
            }
        );
    }

    /// Writing a position where the tree's structure holds a plain file turns the path into one.
    #[test]
    fn writing_a_position_over_a_plain_file_adds_one() {
        let held = held("write-add");
        held.stage(
            &TreeStructure::build(
                None,
                [TreeEntry::file(
                    "a.psd",
                    FileMode::Regular,
                    Key::new(seed(1)),
                )],
            )
            .unwrap(),
        );

        let version = version_of(&held, seed(9));
        let next = data(version, TargetKind::File);
        write_position(
            &held.scope(),
            &held.tree,
            "a.psd",
            Uuid::from_u128(4),
            &next,
            "me",
            "did",
        )
        .unwrap();

        let staged = held.tree.staging().structure().unwrap().unwrap();
        let written = staged.entry("a.psd").unwrap().record().unwrap();
        assert_eq!(written.id(), Uuid::from_u128(4));
        assert_eq!(written.version(), version);
        assert_eq!(written.projection(), &Key::new(seed(9)));

        let updates = held.tree.staging().entry_updates().unwrap();
        assert_eq!(
            updates,
            [EntryUpdate::Uuid {
                path: "a.psd".to_owned(),
                old: None,
                new: Uuid::from_u128(4),
            }]
        );
    }

    /// A position this tree does not hold outright is refused rather than half written.
    #[test]
    fn a_position_held_inside_a_pinned_tree_is_refused() {
        let held = held("write-nested");
        let inner = structure([position(
            "a.psd",
            9,
            seed(5),
            TargetKind::File,
            Key::new(seed(6)),
        )]);
        let projection = hold_nodes(&held, &inner);
        held.stage(&structure([(
            "inner".to_owned(),
            EntryRecord::of(
                Uuid::from_u128(8),
                &data(seed(5), TargetKind::Tree),
                projection,
            )
            .unwrap(),
        )]));

        let found = locate(&held.scope(), &at("art/inner/a.psd"))
            .unwrap()
            .unwrap();
        let version = version_of(&held, seed(9));

        assert!(matches!(
            write_back(&held.scope(), &found, &data(version, TargetKind::File)),
            Err(WriteError::Precondition { .. })
        ));
    }

    /// Writing a position of the Layout updates the Layout where it stands.
    #[test]
    fn writing_a_position_of_the_layout_updates_the_layout() {
        let held = held("write-layout");
        let id = Uuid::from_u128(3);
        held.layout
            .create_entry(id, data(seed(3), TargetKind::File))
            .unwrap();
        held.layout.create_path(&at("a.psd"), id).unwrap();
        let found = locate(&held.scope(), &at("a.psd")).unwrap().unwrap();

        write_back(&held.scope(), &found, &data(seed(4), TargetKind::File)).unwrap();

        assert_eq!(held.layout.entry(id).unwrap().version(), seed(4));
    }

    /// Every position a structure holds is found, the ones inside pinned trees included.
    #[test]
    fn every_position_a_structure_holds_is_found() {
        let held = held("occurrences");
        let inner = structure([position(
            "a.psd",
            9,
            seed(5),
            TargetKind::File,
            Key::new(seed(6)),
        )]);
        let projection = hold_nodes(&held, &inner);
        let outer = structure([
            (
                "inner".to_owned(),
                EntryRecord::of(
                    Uuid::from_u128(8),
                    &data(seed(5), TargetKind::Tree),
                    projection,
                )
                .unwrap(),
            ),
            position("scene.psd", 2, seed(3), TargetKind::File, Key::new(seed(4))),
        ]);

        let found = occurrences(&held.scope(), &outer).unwrap();

        let paths: Vec<&str> = found
            .iter()
            .map(|occurrence| occurrence.path.as_str())
            .collect();
        assert_eq!(paths, ["inner", "inner/a.psd", "scene.psd"]);

        // What the inner structure holds is the inner record, not the outer one that pins it.
        assert_eq!(found[1].record.id(), Uuid::from_u128(9));
        assert_eq!(found[1].record.version(), seed(5));
    }

    /// A place inside a pinned tree is written as a version of that tree, and the position pinning it
    /// moves to the version made.
    #[test]
    fn a_place_inside_a_pinned_tree_is_written_as_a_version_of_it() {
        let held = held("inside");

        let before = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                rorolala_tree::FileMode::Regular,
                Key::new(seed(1)),
            )],
        )
        .unwrap();
        let (version, root, description) = tree_version(&held, &before, "the first");
        let outer = structure([(
            "inner".to_owned(),
            EntryRecord::of(Uuid::from_u128(8), &data(version, TargetKind::Tree), root)
                .unwrap()
                .with_pinned_description(Some(description)),
        )]);
        held.stage(&outer);

        let leaf_version = version_of(&held, seed(9));
        let leaf = EntryRecord::of(
            Uuid::from_u128(9),
            &data(leaf_version, TargetKind::File),
            Key::new(seed(9)),
        )
        .unwrap();

        assert!(
            held.runtime
                .block_on(held.index.read(Key::new(version)))
                .is_ok(),
            "the tree version the record pins"
        );
        assert!(
            held.runtime
                .block_on(held.index.read(Key::new(leaf_version)))
                .is_ok(),
            "the leaf version"
        );
        write_inside(&held.scope(), &held.tree, "inner/a.psd", &leaf, "me", "did").unwrap();

        let staged = held.tree.staging().structure().unwrap().unwrap();
        let pinned = staged.entry("inner").unwrap().record().unwrap();
        assert_ne!(pinned.version(), version);
        assert_ne!(pinned.projection(), &root);
        // The version made says what this run said, and the record keeps that key so a reading of
        // the work can rebuild the root.
        assert!(pinned.pinned_description().is_some());
        assert_ne!(pinned.pinned_description(), Some(&description));

        // What the new version holds is the file the run recorded, at the version it was recorded at.
        let inside = held
            .runtime
            .block_on(TreeReader::new(&held.store, *pinned.projection()).structure())
            .unwrap();
        let written = inside.entry("a.psd").unwrap().record().unwrap();
        assert_eq!(written.id(), Uuid::from_u128(9));
        assert_eq!(written.version(), leaf_version);

        // The tree records no position at that path yet, so the staging area names the `Uuid` that
        // appeared rather than a version that moved.
        let updates = held.tree.staging().entry_updates().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].path(), "inner");
    }

    /// Writing a tree target inside a pinned tree keeps the pinned description the new inner
    /// version names, so the new outer version scans clean.
    #[test]
    fn a_nested_tree_target_keeps_its_pinned_description() {
        let held = held("nested-tree-target");
        let inner = TreeStructure::empty();
        let (old_inner_version, old_inner_root, old_inner_description) =
            tree_version(&held, &inner, "old inner");
        let middle = structure([(
            "inner".to_owned(),
            EntryRecord::of(
                Uuid::from_u128(8),
                &data(old_inner_version, TargetKind::Tree),
                old_inner_root,
            )
            .unwrap()
            .with_pinned_description(Some(old_inner_description)),
        )]);
        let (outer_version, outer_root, outer_description) =
            tree_version(&held, &middle, "outer version");
        held.stage(&structure([(
            "outer".to_owned(),
            EntryRecord::of(
                Uuid::from_u128(7),
                &data(outer_version, TargetKind::Tree),
                outer_root,
            )
            .unwrap()
            .with_pinned_description(Some(outer_description)),
        )]));

        fs::create_dir_all(held.dir.join("art/outer/inner")).unwrap();
        let (new_version, _, new_description) = tree_version(&held, &inner, "new inner");
        let next = MutableData::new(
            Some("alice".to_owned()),
            new_version,
            "moved inner".to_owned(),
        )
        .with_kind(TargetKind::Tree);

        write_position(
            &held.scope(),
            &held.tree,
            "outer/inner",
            Uuid::from_u128(8),
            &next,
            "me",
            "did",
        )
        .unwrap();

        let staged = held.tree.staging().structure().unwrap().unwrap();
        let outer = staged.entry("outer").unwrap().record().unwrap();
        assert!(outer.pinned_description().is_some());
        let outer_inner = held
            .runtime
            .block_on(TreeReader::new(&held.store, *outer.projection()).structure())
            .unwrap();
        let inner_record = outer_inner.entry("inner").unwrap().record().unwrap();
        assert_eq!(inner_record.id(), Uuid::from_u128(8));
        assert_eq!(inner_record.version(), new_version);
        assert_eq!(inner_record.pinned_description(), Some(&new_description));

        let positions = held
            .runtime
            .block_on(rorolala_tree::pinned_positions(&held.store, &staged));
        let rules = rorolala_tree::TreeRules::workspace(
            held.tree.root(),
            rorolala_ignore::IgnoreRuleSet::empty(),
        );
        let scanned = held.tree.scan_positions(&positions, &rules, false).unwrap();
        assert_eq!(scanned.structure.entries(), staged.entries());
    }
}
