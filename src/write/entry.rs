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

use rorolala_layout::{EntryKind as TargetKind, Layout, LayoutPath, MutableData};
use rorolala_storage::{Blake3Hash, Key, Lockable as _, StorageSet};
use rorolala_tree::{
    EntryKind, EntryRecord, MAX_DEPTH, NodeSource as _, Tree, TreeEntry, TreeReader, TreeStructure,
};
use rorolala_utils_location::Locate as _;
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use uuid::Uuid;

use crate::write::WriteError;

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
/// area holds for it, and writes the staging structure with the entry change a commit would name,
/// all under the lock the staging area is changed under. The tree's version is not committed here: a
/// run that names the tree's root does that.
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
        Position::Layout(_) => {
            scope
                .layout
                .update_entry(located.id, data.clone())
                .map_err(|error| WriteError::Layout {
                    reason: error.to_string(),
                })
        }
        Position::Entry { tree, path } => {
            let projection = projection_of(scope, data.version())?;
            let pinned = if data.kind() == TargetKind::Tree {
                pinned_description(scope, &projection)?
            } else {
                None
            };
            let record = EntryRecord::of(located.id, data, projection)
                .map_err(tree_failure)?
                .with_pinned_description(pinned);

            let staging = tree.staging();
            let guard = scope.runtime.block_on(staging.lock()).map_err(|error| {
                WriteError::Precondition {
                    what: path.clone(),
                    reason: error.to_string(),
                }
            })?;

            let written = replace(scope, tree, path, located.id, record);

            drop(guard);

            written
        }
    }
}

/// Replaces the record the position at `path` is held by, with the staging area already held.
fn replace(
    scope: &Scope<'_>,
    tree: &Tree,
    path: &str,
    id: Uuid,
    record: EntryRecord,
) -> Result<(), WriteError> {
    let recorded = scope
        .runtime
        .block_on(tree.recorded_structure(scope.layout, scope.index, scope.store))
        .map_err(tree_failure)?;

    let staging = tree.staging();
    let staged = staging
        .structure()
        .map_err(tree_failure)?
        .unwrap_or_else(|| recorded.clone());

    let Some(at) = staged.entries().iter().position(|entry| {
        entry.path() == path
            && entry.kind() == EntryKind::Entry
            && entry.record().is_some_and(|held| held.id() == id)
    }) else {
        return Err(WriteError::Precondition {
            what: path.to_owned(),
            reason: "the position is held inside a tree this run does not make a version of"
                .to_owned(),
        });
    };

    let mut entries = staged.entries().to_vec();
    entries[at] = TreeEntry::entry(path, record);

    let staged =
        TreeStructure::build(staged.description().copied(), entries).map_err(tree_failure)?;

    staging
        .write_staged(&recorded, &staged)
        .map_err(tree_failure)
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::{EntryKind as TargetKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::{Key, RorolalaStorage, StorageSet};
    use rorolala_tree::{EntryRecord, EntryUpdate, Tree, TreeEntry, TreeNodes, TreeStructure};
    use rorolala_utils_location::Locate as _;
    use rorolala_vcs::{ComputeBlake3, Creator, Message, VCSIndex, Version};
    use rorolala_workspace::Workspace;
    use uuid::Uuid;

    use super::{Position, Scope, locate, occurrences, projection_of, write_back};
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
        held.runtime
            .block_on(held.index.write(version.clone()))
            .unwrap();

        version.compute_blake3()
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
}
