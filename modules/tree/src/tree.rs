//! A tree as the rest of Rola meets it: a directory with a version of its own.

use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use rorolala_errors::Failure as _;
use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{EntryKind, Layout, LayoutPath};
use rorolala_storage::{Key, StorageSet};
use rorolala_utils_location::normalize;
use rorolala_vcs::VCSIndex;
use uuid::Uuid;

use crate::TreeError;
use crate::baseline::Baseline;
use crate::consts::{CONFLICT_MARK, DATA, ENTRY_ID, MARK};
use crate::files;
use crate::node::TreeReader;
use crate::rules::TreeRules;
use crate::scan::{Positions, Scanned, pinned_positions, scan, scan_positions};
use crate::staging::Staging;
use crate::status::{TreeStatus, compare};
use crate::structure::TreeStructure;

/// One recorded version of a tree: its version hash, and the structure that version names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The hash of the version the Layout names.
    pub version: [u8; 32],

    /// The structure that version names.
    pub structure: TreeStructure,
}

/// A directory versioned as one file.
#[derive(Debug, Clone)]
pub struct Tree {
    /// The root of the Workspace the tree sits in.
    workspace_root: PathBuf,

    /// The directory that is the tree.
    root: PathBuf,
}

impl Tree {
    /// The tree that holds `target`, inside the Workspace at `workspace_root`.
    ///
    /// `target` may be the tree's root, a directory or file inside it, or a path that is gone; the
    /// nearest directory above it that carries a tree mark is the tree. A path with no tree above
    /// it, or one outside the Workspace, is refused rather than answered with nothing.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::NotATree`] when nothing above `target` is a tree, and
    /// [`TreeError::OutsideWorkspace`] when the tree found is not inside `workspace_root`.
    pub fn locate(workspace_root: &Path, target: &Path) -> Result<Self, TreeError> {
        let workspace_root = normalize(workspace_root);
        let target = normalize(target);

        let mut at = if target.is_dir() {
            target.clone()
        } else {
            target
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| TreeError::NotATree(target.clone()))?
        };

        loop {
            if at.join(MARK).is_dir() {
                if !at.starts_with(&workspace_root) {
                    return Err(TreeError::OutsideWorkspace(at));
                }

                return Self::open(&workspace_root, &at);
            }

            if at == workspace_root {
                return Err(TreeError::NotATree(target));
            }

            match at.parent() {
                Some(parent) => at = parent.to_path_buf(),
                None => return Err(TreeError::NotATree(target)),
            }

            if !at.starts_with(&workspace_root) {
                return Err(TreeError::OutsideWorkspace(target));
            }
        }
    }

    /// The tree rooted at `root`, which must carry a tree mark.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::NotATree`] when `root` is not a tree, and
    /// [`TreeError::OutsideWorkspace`] when it is not inside the Workspace.
    pub fn open(workspace_root: &Path, root: &Path) -> Result<Self, TreeError> {
        let workspace_root = normalize(workspace_root);
        let root = normalize(root);

        if !root.join(MARK).is_dir() {
            return Err(TreeError::NotATree(root));
        }
        if !root.starts_with(&workspace_root) {
            return Err(TreeError::OutsideWorkspace(root));
        }

        Ok(Self {
            workspace_root,
            root,
        })
    }

    /// The directory that is the tree.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.root.as_path()
    }

    /// The root of the Workspace the tree sits in.
    #[must_use]
    pub fn workspace_root(&self) -> &Path {
        self.workspace_root.as_path()
    }

    /// The path the tree is recorded at in the Layout.
    ///
    /// A tree at the Workspace root is at the reserved root path; every other tree is at the path
    /// from the Workspace root.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::OutsideWorkspace`] when the tree is not under its Workspace.
    pub fn layout_path(&self) -> Result<LayoutPath, TreeError> {
        let relative = self
            .root
            .strip_prefix(&self.workspace_root)
            .map_err(|_| TreeError::OutsideWorkspace(self.root.clone()))?;

        if relative.as_os_str().is_empty() {
            return Ok(LayoutPath::root());
        }

        LayoutPath::from_relative(relative).map_err(|error| TreeError::Layout(error.to_string()))
    }

    /// The `Uuid` the tree is recorded by, when the Layout records one.
    ///
    /// # Errors
    ///
    /// Returns what [`layout_path`](Self::layout_path) does.
    pub fn recorded_id(&self, layout: &Layout) -> Result<Option<Uuid>, TreeError> {
        let path = self.layout_path()?;

        Ok(layout.id_of(&path))
    }

    /// The recorded version and structure of the tree, when the Layout records one.
    ///
    /// The baseline record is read first: when it holds the version the Layout names, its structure
    /// answers without the store being opened. What is not there is read from the version the Layout
    /// names, through the variant it holds, and the reading is written into the record for the next
    /// time.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Layout`] when the Layout names a file rather than a tree,
    /// [`TreeError::Index`] when the version cannot be read, [`TreeError::Store`] when its content
    /// cannot be read, and [`TreeError::Malformed`] when that content is not a structure.
    pub async fn recorded(
        &self,
        layout: &Layout,
        index: &VCSIndex,
        store: &StorageSet,
    ) -> Result<Option<Recorded>, TreeError> {
        let path = self.layout_path()?;
        let Some(id) = layout.id_of(&path) else {
            return Ok(None);
        };

        self.recorded_of(layout, id, index, store).await
    }

    /// The recorded version and structure of the entry `id`.
    ///
    /// # Errors
    ///
    /// Returns what [`recorded`](Self::recorded) does.
    pub async fn recorded_of(
        &self,
        layout: &Layout,
        id: Uuid,
        index: &VCSIndex,
        store: &StorageSet,
    ) -> Result<Option<Recorded>, TreeError> {
        let Some(data) = layout.entry(id) else {
            return Ok(None);
        };

        if data.kind() != EntryKind::Tree {
            return Err(TreeError::Layout(format!(
                "{} is recorded as a file rather than as a tree",
                self.root.display()
            )));
        }

        let version = data.version();
        if version == [0; 32] {
            return Ok(None);
        }

        let baseline = self.baseline();
        if baseline.fresh_for(&version)
            && let Some(structure) = baseline.structure(store).await?
        {
            return Ok(Some(Recorded { version, structure }));
        }

        let structure = read_structure(index, store, &version).await?;

        // A record that could not be written is one the next reading makes again, which costs a
        // store read rather than changing the answer.
        let _ = baseline.write_structure(&structure, &version);

        Ok(Some(Recorded { version, structure }))
    }

    /// The structure the tree records: the baseline copy of it when that is what the Layout names,
    /// the recorded structure otherwise, and nothing when the tree is not recorded yet.
    ///
    /// # Errors
    ///
    /// Returns what [`recorded`](Self::recorded) does, and [`TreeError::Io`] when the baseline
    /// cannot be read.
    pub async fn recorded_structure(
        &self,
        layout: &Layout,
        index: &VCSIndex,
        store: &StorageSet,
    ) -> Result<TreeStructure, TreeError> {
        let recorded = self.recorded(layout, index, store).await?;

        if let Some(recorded) = &recorded {
            return Ok(recorded.structure.clone());
        }

        Ok(self
            .baseline()
            .structure(store)
            .await?
            .unwrap_or_else(TreeStructure::empty))
    }

    /// The staging area of the tree.
    #[must_use]
    pub fn staging(&self) -> Staging {
        Staging::new(&self.root)
    }

    /// Whether the tree holds work a commit would record.
    ///
    /// What makes a version is a staged structure, a staged description or a conflict settled by the
    /// commit's refusal. It is what a sync plan asks before it sends a tree: a tree with nothing
    /// pending has nothing a commit would make.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Staging`] when the staging area cannot be read.
    pub fn pending(&self) -> Result<bool, TreeError> {
        let staging = self.staging();

        Ok(staging.structure()?.is_some()
            || staging.description()?.is_some()
            || !staging.conflicts()?.is_empty())
    }

    /// The baseline of the tree.
    #[must_use]
    pub fn baseline(&self) -> Baseline {
        Baseline::new(&self.root)
    }

    /// The Layout entry id the tree keeps in its mark, when one is written there and reads.
    ///
    /// The id is the one the Layout names the tree by, written down locally when the tree is
    /// recorded. A file that does not read as a `Uuid` is answered as none rather than as a
    /// failure: it is a local note, and a reading that cannot use it still has the tree.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file is there and cannot be read.
    pub fn local_id(&self) -> Result<Option<Uuid>, TreeError> {
        let Some(text) = files::read_text(&self.local_id_path())? else {
            return Ok(None);
        };

        Ok(Uuid::parse_str(text.trim()).ok())
    }

    /// Writes `id` down in the tree's mark as the Layout entry it is recorded at.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be written.
    pub fn write_local_id(&self, id: Uuid) -> Result<(), TreeError> {
        files::write(&self.local_id_path(), id.to_string().as_bytes())
    }

    /// The rules the tree's work is read by.
    ///
    /// A reading that walks the tree for its work uses a workspace-mode set instead, see
    /// [`TreeRules::workspace`], so one traversal finds both the rules and the work they govern.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the tree's own rules file cannot be read.
    pub fn rules(&self, workspace: IgnoreRuleSet) -> Result<TreeRules, TreeError> {
        TreeRules::load(&self.root, workspace)
    }

    /// Reads the work the tree holds, as the structure it would be recorded as.
    ///
    /// The positions are the staged structure's: what a commit would record is the base the work is
    /// read against, and a reader whose base is another structure asks [`scan_pinned`](Self::scan_pinned).
    /// Positions inside a pinned tree are read as ordinary work here; a reader that has the store asks
    /// [`pinned_positions`](crate::pinned_positions) and [`scan_positions`](Self::scan_positions).
    ///
    /// # Errors
    ///
    /// Returns what [`scan_pinned`](Self::scan_pinned) does, and [`TreeError::Malformed`] or
    /// [`TreeError::Io`] when the staged structure cannot be read.
    pub fn scan(&self, rules: &TreeRules, include_ignored: bool) -> Result<Scanned, TreeError> {
        let pinned = self
            .staging()
            .structure()?
            .unwrap_or_else(TreeStructure::empty);

        self.scan_pinned(&pinned, rules, include_ignored)
    }

    /// Reads the work the tree holds against the positions `pinned` holds.
    ///
    /// # Errors
    ///
    /// Returns what [`scan`] does.
    pub fn scan_pinned(
        &self,
        pinned: &TreeStructure,
        rules: &TreeRules,
        include_ignored: bool,
    ) -> Result<Scanned, TreeError> {
        let previous = self.baseline().entries();

        scan(&self.root, rules, &previous, pinned, include_ignored)
    }

    /// Reads the work the tree holds against `positions`, positions inside pinned trees included.
    ///
    /// A workspace-mode `rules` reads each directory's rules as the walk enters it; rules from
    /// [`rules`](Self::rules) are used as they are.
    ///
    /// # Errors
    ///
    /// Returns what [`crate::scan_positions`] does.
    pub fn scan_positions(
        &self,
        positions: &Positions,
        rules: &TreeRules,
        include_ignored: bool,
    ) -> Result<Scanned, TreeError> {
        let previous = self.baseline().entries();

        scan_positions(&self.root, rules, &previous, positions, include_ignored)
    }

    /// How the tree stands: what is staged, what changed and was not staged, and what is in conflict.
    ///
    /// # Errors
    ///
    /// Returns what [`recorded`](Self::recorded) and [`scan`](Self::scan) do, and
    /// [`TreeError::Staging`] when the staging area cannot be read.
    pub async fn status(
        &self,
        layout: &Layout,
        index: &VCSIndex,
        store: &StorageSet,
        workspace: IgnoreRuleSet,
        include_ignored: bool,
    ) -> Result<TreeStatus, TreeError> {
        let recorded = self.recorded_structure(layout, index, store).await?;

        let staging = self.staging();
        let staged = staging.structure()?.unwrap_or_else(|| recorded.clone());
        let conflicts = staging.conflicts()?;

        let rules = if include_ignored {
            TreeRules::empty(workspace)
        } else {
            TreeRules::workspace(&self.root, workspace)
        };
        let positions = pinned_positions(store, &staged).await;
        let scanned = self.scan_positions(&positions, &rules, include_ignored)?;

        // The digest cache is the reading's memory rather than a record of the work, so a cache
        // that cannot be written leaves the reading it came from standing.
        if scanned.cache_changed {
            let _ = self.baseline().write_entries(&scanned.cache);
        }

        Ok(compare(&recorded, &staged, &scanned.structure, &conflicts))
    }

    /// Whether `path` is a conflict copy rather than work.
    #[must_use]
    pub fn is_conflict_copy(path: &Path) -> bool {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(CONFLICT_MARK))
    }

    /// The file the tree's Layout entry id is kept in.
    fn local_id_path(&self) -> PathBuf {
        self.root.join(MARK).join(ENTRY_ID)
    }

    /// Whether `path` is the Workspace's own data rather than work.
    #[must_use]
    pub fn is_data_dir(path: &Path) -> bool {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == DATA || name == MARK)
    }
}

/// The structure the version `version` names, read through its variant.
///
/// A version's variant names the key of the root node of the tree it holds, and the tree is read
/// from there one node at a time.
///
/// # Errors
///
/// Returns [`TreeError::Index`] when the version or its variant cannot be read, and
/// [`TreeError::Store`] when a node the root names cannot be, and [`TreeError::Malformed`] when a
/// node does not read.
pub async fn read_structure(
    index: &VCSIndex,
    store: &StorageSet,
    version: &[u8; 32],
) -> Result<TreeStructure, TreeError> {
    let root = read_storage(index, version).await?;

    TreeReader::new(store, root).structure().await
}

/// The content key the version `version` stands for, read through its variant.
///
/// It is what a tree built from already recorded files needs: the paths a Workspace recorded as
/// files keep the content they were recorded with when they become one tree's entries, and that is
/// the content key the version's variant names.
///
/// # Errors
///
/// Returns [`TreeError::Index`] when the version or its variant cannot be read.
pub async fn read_storage(index: &VCSIndex, version: &[u8; 32]) -> Result<Key, TreeError> {
    let object = index
        .read(Key::new(*version))
        .await
        .map_err(|error| TreeError::Index(error.reason()))?;
    let version = object
        .expect_version()
        .map_err(|error| TreeError::Index(error.to_string()))?;

    let object = index
        .read(Key::new(*version.variant()))
        .await
        .map_err(|error| TreeError::Index(error.reason()))?;
    let variant = object
        .expect_variant()
        .map_err(|error| TreeError::Index(error.to_string()))?;

    Ok(Key::new(*variant.storage_hash()))
}

/// The description object a version's structure names, if it names one.
///
/// # Errors
///
/// Returns [`TreeError::Store`] when the description content cannot be read, and
/// [`TreeError::Malformed`] when it is not UTF-8.
pub async fn read_description(
    store: &StorageSet,
    structure: &TreeStructure,
) -> Result<Option<String>, TreeError> {
    let Some(key) = structure.description() else {
        return Ok(None);
    };

    let bytes = store
        .read_object(key)
        .await
        .map_err(|error| TreeError::Store(error.to_string()))?;

    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| TreeError::Malformed)
}

/// The version hash a hex name stands for, for a target a person wrote.
///
/// # Errors
///
/// Returns [`TreeError::Layout`] when the text is not a hash.
pub fn version_of(text: &str) -> Result<[u8; 32], TreeError> {
    let key = Key::from_str(text).map_err(|error| TreeError::Layout(error.to_string()))?;

    Ok(*key.digest())
}

/// Whether there is a tree at `directory`.
#[must_use]
pub fn marked(directory: &Path) -> bool {
    directory.join(MARK).is_dir()
}

/// Writes `id` into the mark of the tree rooted at `root`, creating the mark's id file when it is
/// not there.
///
/// A copy of a tree is another tree rather than the same one named twice, so the copy is given an
/// id of its own: a reading pairs a lost tree with a gained one by this id, and two directories
/// carrying one id would be paired wrongly. It reads no Workspace, because a copied tree may sit
/// outside one and still carry a mark whose id must not be shared with the original.
///
/// # Errors
///
/// Returns [`TreeError::Io`] when the file cannot be written.
pub fn rekey(root: &Path, id: Uuid) -> Result<(), TreeError> {
    files::write(&root.join(MARK).join(ENTRY_ID), id.to_string().as_bytes())
}

/// The files a tree keeps for itself that a caller may need to leave out of a loop.
#[must_use]
pub fn is_control_file(path: &Path) -> bool {
    Tree::is_data_dir(path) || Tree::is_conflict_copy(path)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::MutableData;
    use rorolala_storage::{Codec, RorolalaStorage};
    use rorolala_vcs::{ComputeBlake3, Creator, Message, Version};

    use super::*;
    use crate::node::TreeNodes;
    use crate::structure::{FileMode, TreeEntry};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rola-tree-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");

        dir
    }

    /// The id a tree keeps is the Layout entry's, and a file that is not one is no id.
    #[test]
    fn a_tree_keeps_the_id_of_the_entry_it_is_recorded_at() {
        let root = scratch("id");
        fs::create_dir_all(root.join(crate::consts::MARK)).expect("a mark");
        let tree = Tree::open(&root, &root).expect("a tree");

        assert_eq!(tree.local_id().expect("a reading"), None);
        tree.write_local_id(Uuid::from_u128(7)).expect("an id");
        assert_eq!(
            tree.local_id().expect("a reading"),
            Some(Uuid::from_u128(7))
        );

        fs::write(
            root.join(crate::consts::MARK).join(crate::consts::ENTRY_ID),
            "not an id",
        )
        .expect("a file that is not an id");
        assert_eq!(tree.local_id().expect("a reading"), None);

        let _ = fs::remove_dir_all(&root);
    }

    /// A copied tree can be given an id of its own, whether or not the mark held one.
    #[test]
    fn a_copied_tree_can_be_given_an_id_of_its_own() {
        let root = scratch("rekey");
        fs::create_dir_all(root.join(crate::consts::MARK)).expect("a mark");
        let file = root.join(crate::consts::MARK).join(crate::consts::ENTRY_ID);

        rekey(&root, Uuid::from_u128(11)).expect("an id");
        assert_eq!(
            fs::read_to_string(&file).expect("the id file").trim(),
            Uuid::from_u128(11).to_string()
        );

        rekey(&root, Uuid::from_u128(12)).expect("another id");
        assert_eq!(
            fs::read_to_string(&file).expect("the id file").trim(),
            Uuid::from_u128(12).to_string()
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// A tree with nothing staged has nothing a commit would record.
    #[test]
    fn a_new_tree_has_nothing_pending() {
        let root = scratch("pending");
        fs::create_dir_all(root.join(crate::consts::MARK)).expect("a mark");

        let tree = Tree::open(&root, &root).expect("a tree");
        assert!(!tree.pending().expect("a reading"));

        let structure = TreeStructure::build(None, Vec::new()).expect("an empty structure");
        tree.staging()
            .write_structure(&structure)
            .expect("a staged structure");
        assert!(tree.pending().expect("a reading"));

        tree.staging().clear().expect("a cleared staging area");
        assert!(!tree.pending().expect("a reading"));

        let _ = fs::remove_dir_all(&root);
    }

    /// A tree must carry its mark and sit inside the Workspace it is opened for.
    #[test]
    fn a_tree_must_carry_its_mark_and_sit_inside_the_workspace() {
        let root = scratch("open");

        assert!(matches!(
            Tree::open(&root, &root),
            Err(TreeError::NotATree(_))
        ));

        let tree = root.join("tree");
        fs::create_dir_all(tree.join(crate::consts::MARK)).expect("a mark");
        assert!(matches!(
            Tree::open(&root.join("elsewhere"), &tree),
            Err(TreeError::OutsideWorkspace(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }

    /// A tree at the Workspace root and one below it each name the path the Layout records them at.
    #[test]
    fn a_tree_names_its_path_and_tells_control_files_from_work() {
        let root = scratch("paths");
        fs::create_dir_all(root.join(crate::consts::MARK)).expect("a mark");

        let tree = Tree::open(&root, &root).expect("a tree");
        assert_eq!(tree.root(), root.as_path());
        assert_eq!(tree.workspace_root(), root.as_path());
        assert_eq!(tree.layout_path().expect("a path"), LayoutPath::root());

        let nested = root.join("art");
        fs::create_dir_all(nested.join(crate::consts::MARK)).expect("a mark");
        let inner = Tree::open(&root, &nested).expect("a tree");
        assert_eq!(inner.layout_path().expect("a path").as_str(), "art");

        // The Layout records a tree by its path, so the id is read only where it names one.
        let layout = Layout::open(&root).expect("a layout");
        assert_eq!(inner.recorded_id(&layout).expect("a reading"), None);
        layout
            .create_entry(
                Uuid::from_u128(3),
                MutableData::new(None, [1_u8; 32], "art".to_owned()).with_kind(EntryKind::Tree),
            )
            .expect("an entry");
        layout
            .create_path(&LayoutPath::new("art").expect("a path"), Uuid::from_u128(3))
            .expect("a path");
        assert_eq!(
            inner.recorded_id(&layout).expect("a reading"),
            Some(Uuid::from_u128(3))
        );

        assert!(marked(&root));
        assert!(!marked(&root.join("absent")));

        // The Workspace's own data and a conflict copy are the tree's, not the work's.
        let conflicted = format!("art{}.psd", crate::consts::CONFLICT_MARK);
        assert!(Tree::is_data_dir(Path::new(crate::consts::DATA)));
        assert!(Tree::is_data_dir(Path::new(crate::consts::MARK)));
        assert!(!Tree::is_data_dir(Path::new("art.psd")));
        assert!(Tree::is_conflict_copy(Path::new(&conflicted)));
        assert!(!Tree::is_conflict_copy(Path::new("art.psd")));
        assert!(is_control_file(Path::new(&conflicted)));
        assert!(is_control_file(Path::new(crate::consts::DATA)));
        assert!(!is_control_file(Path::new("art.psd")));

        let hex = Key::new([2_u8; 32]).hex();
        assert_eq!(version_of(&hex).expect("a version"), [2_u8; 32]);
        assert!(matches!(
            version_of("not a hash"),
            Err(TreeError::Layout(_))
        ));

        let _ = fs::remove_dir_all(&root);
    }

    /// A tree recorded in the Layout, its structure stored and named by its version.
    struct RecordedTree {
        dir: PathBuf,
        tree: Tree,
        layout: Layout,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
        structure: TreeStructure,
        content: Key,
        version: Version,
    }

    fn recorded_tree(label: &str) -> RecordedTree {
        let dir = scratch(label);
        let root = dir.join("art");
        fs::create_dir_all(root.join(crate::consts::MARK)).expect("a mark");
        let tree = Tree::open(&dir, &root).expect("a tree");

        let layout = Layout::open(&dir).expect("a layout");
        let index = VCSIndex::create(dir.join(".rola/index"));
        let store = StorageSet::sole(RorolalaStorage::create(dir.join(".rola/storage")));
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");

        let sentence = runtime
            .block_on(store.write_object(b"what it says", Codec::Raw))
            .expect("a description");
        let structure = TreeStructure::build(Some(sentence), Vec::new()).expect("a structure");
        let nodes = TreeNodes::from_structure(&structure).expect("the nodes of the structure");
        let mut content = None;
        for (key, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).expect("a node");
            content = Some(key);
        }
        let content = content.expect("the root node");

        let creator = Creator::try_from("me").expect("a creator");
        let message = Message::try_from("did").expect("a message");
        runtime
            .block_on(index.write(creator.clone()))
            .expect("a creator");
        runtime
            .block_on(index.write(message.clone()))
            .expect("a message");
        let variant = Version::root().new_variant(
            *content.digest(),
            creator.compute_blake3(),
            message.compute_blake3(),
        );
        runtime
            .block_on(index.write(variant.clone()))
            .expect("a variant");
        let version = variant.new_version();
        runtime
            .block_on(index.write(version.clone()))
            .expect("a version");

        layout
            .create_entry(
                Uuid::from_u128(4),
                MutableData::new(None, version.compute_blake3(), "art".to_owned())
                    .with_kind(EntryKind::Tree),
            )
            .expect("an entry");
        layout
            .create_path(&LayoutPath::new("art").expect("a path"), Uuid::from_u128(4))
            .expect("a path");

        RecordedTree {
            dir,
            tree,
            layout,
            index,
            store,
            runtime,
            structure,
            content,
            version,
        }
    }

    #[test]
    fn a_recorded_tree_reads_its_version_and_structure() {
        let held = recorded_tree("recorded");
        let hash = held.version.compute_blake3();

        assert_eq!(
            held.runtime
                .block_on(read_storage(&held.index, &hash))
                .unwrap(),
            held.content
        );
        assert_eq!(
            held.runtime
                .block_on(read_structure(&held.index, &held.store, &hash))
                .unwrap(),
            held.structure
        );

        let recorded = held
            .runtime
            .block_on(held.tree.recorded(&held.layout, &held.index, &held.store))
            .unwrap()
            .expect("a recorded tree");
        assert_eq!(recorded.version, hash);
        assert_eq!(recorded.structure, held.structure);

        assert_eq!(
            held.runtime
                .block_on(
                    held.tree
                        .recorded_structure(&held.layout, &held.index, &held.store)
                )
                .unwrap(),
            held.structure
        );

        assert_eq!(
            held.runtime
                .block_on(read_description(&held.store, &held.structure))
                .unwrap(),
            Some("what it says".to_owned())
        );
        assert_eq!(
            held.runtime
                .block_on(read_description(&held.store, &TreeStructure::empty()))
                .unwrap(),
            None
        );

        // A description object that is not UTF-8 is malformed rather than missing.
        let bytes = held
            .runtime
            .block_on(held.store.write_object(&[0xff], Codec::Raw))
            .unwrap();
        let broken = TreeStructure::empty().with_description(Some(bytes));
        assert!(matches!(
            held.runtime
                .block_on(read_description(&held.store, &broken)),
            Err(TreeError::Malformed)
        ));

        let _ = fs::remove_dir_all(&held.dir);
    }

    #[test]
    fn a_tree_recorded_as_a_file_or_without_a_version_records_nothing() {
        let held = recorded_tree("unrecorded");

        assert!(
            held.runtime
                .block_on(held.tree.recorded_of(
                    &held.layout,
                    Uuid::from_u128(9),
                    &held.index,
                    &held.store
                ))
                .unwrap()
                .is_none()
        );

        held.layout
            .create_entry(
                Uuid::from_u128(5),
                MutableData::new(None, [1_u8; 32], "a file".to_owned()),
            )
            .unwrap();
        assert!(matches!(
            held.runtime.block_on(held.tree.recorded_of(
                &held.layout,
                Uuid::from_u128(5),
                &held.index,
                &held.store
            )),
            Err(TreeError::Layout(_))
        ));

        held.layout
            .create_entry(
                Uuid::from_u128(6),
                MutableData::new(None, [0_u8; 32], "never recorded".to_owned())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        assert!(
            held.runtime
                .block_on(held.tree.recorded_of(
                    &held.layout,
                    Uuid::from_u128(6),
                    &held.index,
                    &held.store
                ))
                .unwrap()
                .is_none()
        );

        // The rules are the tree's own unless the reading is asked for every path.
        let status = held
            .runtime
            .block_on(held.tree.status(
                &held.layout,
                &held.index,
                &held.store,
                IgnoreRuleSet::empty(),
                false,
            ))
            .unwrap();
        assert_eq!(status.staged.len(), 0);

        let all = held
            .runtime
            .block_on(held.tree.status(
                &held.layout,
                &held.index,
                &held.store,
                IgnoreRuleSet::empty(),
                true,
            ))
            .unwrap();
        assert_eq!(all.unstaged.len(), 0);

        let _ = fs::remove_dir_all(&held.dir);
    }

    /// Nodes written together as one batch read back through the store as the structure they were
    /// built from, and make the same root key again.
    #[tokio::test]
    async fn tree_nodes_written_in_one_batch_read_back_as_the_same_structure() {
        let dir = scratch("batch-nodes");
        let store = StorageSet::sole(RorolalaStorage::create(dir.join("store")));
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::directory("art"),
                TreeEntry::file("art/a.psd", FileMode::Regular, Key::new([1; 32])),
                TreeEntry::file("b.psd", FileMode::Regular, Key::new([2; 32])),
                TreeEntry::directory("empty"),
            ],
        )
        .expect("a structure");
        let nodes = TreeNodes::from_structure(&structure).expect("the nodes of the structure");

        store
            .write_trees(&nodes.encoded())
            .await
            .expect("the nodes written in one batch");

        let read = TreeReader::new(&store, nodes.root())
            .structure()
            .await
            .expect("the structure the batch wrote");
        assert_eq!(read, structure);
        assert_eq!(
            TreeNodes::from_structure(&read)
                .expect("the nodes read back")
                .root(),
            nodes.root()
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
