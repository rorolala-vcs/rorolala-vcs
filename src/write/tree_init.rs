//! Making a directory a tree, and taking what it held into its first staged structure.

use std::fs;
use std::path::{Path, PathBuf};

use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
use rorolala_storage::StorageSet;
use rorolala_tree::{
    EntryRecord, NodeSource as _, Staging, TreeEntry, TreeStructure, read_storage,
};
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use uuid::Uuid;

use crate::write::WriteError;
use crate::write::entry::unmark_tree;

/// What making a tree at a directory would do.
#[derive(Debug, Clone)]
pub struct TreePlan {
    /// The tree's root, which is the directory itself.
    pub root: PathBuf,
    /// The Layout path of the tree, or nothing when it is the Workspace root.
    pub prefix: Option<LayoutPath>,
    /// Whether the tree is the Workspace root.
    pub is_root: bool,
    /// The entries that stop being files or trees, with the record each keeps.
    pub collapse: Vec<(Uuid, LayoutPath, MutableData)>,
    /// The tree the collapse would take in that has work staged, when one has.
    ///
    /// Taking the mark off such a tree would drop what its staging area holds, since nothing else
    /// keeps that work, so a run that wants to make the directory a tree has the subtree committed
    /// first.
    pub staged: Option<LayoutPath>,
}

/// What making a tree did.
#[derive(Debug, Clone)]
pub struct TreeInit {
    /// The tree's path, or `.` for the Workspace root.
    pub path: String,
    /// How many entries stopped being files.
    pub collapsed: usize,
    /// Whether the tree is the Workspace root.
    pub is_root: bool,
}

/// What making a tree did, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTreeInit *` the caller releases with `free_rola_write_tree_init`. `_path` returns a
/// `char *` the caller releases with `free_string`; `_collapsed` is how many entries stopped being
/// files, and `_is_root` says whether the tree is the Workspace root.
#[lazyffi(export = RolaWriteTreeInit)]
#[derive(Debug, Clone, Default)]
pub struct WriteTreeInit {
    /// The tree's path, or `.` for the Workspace root.
    path: String,
    /// How many entries stopped being files.
    collapsed: u64,
    /// Whether the tree is the Workspace root.
    is_root: bool,
}

impl WriteTreeInit {
    /// The answer a made tree is handed over as.
    fn of(init: &TreeInit) -> Self {
        Self {
            path: init.path.clone(),
            collapsed: u64::try_from(init.collapsed).unwrap_or(u64::MAX),
            is_root: init.is_root,
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTreeInit {
    /// The tree's path, or `.` for the Workspace root.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// How many entries stopped being files.
    #[must_use]
    pub const fn collapsed(&self) -> u64 {
        self.collapsed
    }

    /// Whether the tree is the Workspace root.
    #[must_use]
    pub const fn is_root(&self) -> bool {
        self.is_root
    }
}

/// What making a tree of `directory` would do, or nothing when it cannot be one.
///
/// The collapse is every entry the directory holds, and each keeps what the Layout says about it: a
/// file keeps the version it was recorded at, and a tree keeps the one it was committed at, which is
/// what the position pinning it stands for.
///
/// A tree the collapse takes in is asked whether it has work staged, because the mark is the only
/// place that work is held. One the Layout names no version for is left out of the collapse, and
/// what it holds stays its own: a position has to pin a version, and taking the mark off without one
/// would leave the work recorded nowhere.
#[must_use]
pub fn plan(workspace: &Workspace, layout: &Layout, directory: &Path) -> Option<TreePlan> {
    let workspace_root = normalize(workspace.get_root());
    let directory = normalize(directory);

    if !directory.is_dir() || !directory.starts_with(&workspace_root) {
        return None;
    }
    if directory.join(".rola-tree").is_dir() {
        return None;
    }

    let is_root = directory == workspace_root;
    let prefix = if is_root {
        None
    } else {
        LayoutPath::from_relative(directory.strip_prefix(&workspace_root).ok()?).ok()
    };

    let mut collapse = Vec::new();
    let mut staged = None;
    let mut trees: Vec<LayoutPath> = Vec::new();

    // The trees come first: what one holds is its own, so a path under it is not the tree being
    // made's to take in.
    for (id, data) in layout.entries() {
        if data.kind() != EntryKind::Tree {
            continue;
        }

        let Some(path) = layout.path_of(id) else {
            continue;
        };
        if !under(prefix.as_ref(), &path) {
            continue;
        }
        trees.push(path.clone());

        if data.version() == [0; 32] {
            continue;
        }
        if staged_at(&workspace_root.join(path.to_path_buf())) {
            staged = Some(path);
            continue;
        }

        collapse.push((id, path, data));
    }

    for (id, data) in layout.entries() {
        if data.kind() == EntryKind::Tree {
            continue;
        }

        let Some(path) = layout.path_of(id) else {
            continue;
        };
        if !held_by(prefix.as_ref(), &path) {
            continue;
        }
        if trees.iter().any(|tree| strictly_under(tree, &path)) {
            continue;
        }

        collapse.push((id, path, data));
    }

    Some(TreePlan {
        root: directory,
        prefix,
        is_root,
        collapse,
        staged,
    })
}

/// Whether `path` is under the directory `prefix` names.
///
/// The Workspace root names everything, which is why no prefix is every path.
fn under(prefix: Option<&LayoutPath>, path: &LayoutPath) -> bool {
    prefix.is_none_or(|prefix| strictly_under(prefix, path))
}

/// Whether `path` is the directory `prefix` names or under it.
fn held_by(prefix: Option<&LayoutPath>, path: &LayoutPath) -> bool {
    prefix.is_none_or(|prefix| path == prefix || strictly_under(prefix, path))
}

/// Whether `path` is under `prefix` rather than being it.
fn strictly_under(prefix: &LayoutPath, path: &LayoutPath) -> bool {
    path.as_str()
        .strip_prefix(prefix.as_str())
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether the tree at `disk` holds work its staging area has not committed.
///
/// A staging area this run cannot read is answered as one holding work: the run may not drop what it
/// cannot see.
fn staged_at(disk: &Path) -> bool {
    let staging = Staging::new(disk);

    match (
        staging.structure(),
        staging.description(),
        staging.conflicts(),
    ) {
        (Ok(structure), Ok(description), Ok(conflicts)) => {
            structure.is_some() || description.is_some() || !conflicts.is_empty()
        }
        _ => true,
    }
}

/// The path `path` is at, from the root of the tree `prefix` names.
fn relative(prefix: Option<&LayoutPath>, path: &LayoutPath) -> String {
    prefix.map_or_else(
        || path.as_str().to_owned(),
        |prefix| {
            path.as_str()
                .strip_prefix(prefix.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or_default()
                .to_owned()
        },
    )
}

/// What making a tree at a target would do, or an error when it cannot be one.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when the directory cannot be a tree, and
/// [`WriteError::Layout`] when the Layout cannot be read.
pub fn plan_at(workspace: &Workspace, cwd: &Path, target: &str) -> Result<TreePlan, WriteError> {
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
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

    plan(workspace, &layout, &at).ok_or_else(|| WriteError::InvalidPath {
        path: at.display().to_string(),
        reason: "the directory cannot be a tree".to_owned(),
    })
}

/// Makes the tree a plan describes, taking what the directory held into its staged structure.
///
/// `force` says the caller has already agreed to the collapse, or that no entries are collapsing.
///
/// # Errors
///
/// Returns [`WriteError::Precondition`] when a tree the collapse would take in has work staged, or
/// when entries would collapse and `force` is false; [`WriteError::Tree`], [`WriteError::Layout`] or
/// [`WriteError::Storage`] when the staging area, the Layout or the store cannot be written.
pub fn init(
    workspace: &Workspace,
    cwd: &Path,
    target: &str,
    force: bool,
) -> Result<TreeInit, WriteError> {
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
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
    let plan = plan(workspace, &layout, &at).ok_or_else(|| WriteError::InvalidPath {
        path: at.display().to_string(),
        reason: "the directory cannot be a tree".to_owned(),
    })?;

    // A tree whose staging area holds work is one the collapse would leave nothing of: the mark is
    // where that work is kept, and the run that made it is the one that commits it.
    if let Some(staged) = &plan.staged {
        return Err(WriteError::Precondition {
            what: staged.as_str().to_owned(),
            reason: "the tree has work staged".to_owned(),
        });
    }

    if (plan.is_root || !plan.collapse.is_empty()) && !force {
        return Err(WriteError::Precondition {
            what: "tree".to_owned(),
            reason: "confirmation needed".to_owned(),
        });
    }

    let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;
    let root = normalize(workspace.get_root());

    // Only a tree target is read through the store: what a file position projects to is the key the
    // version's variant already names.
    let store = if plan
        .collapse
        .iter()
        .any(|(_, _, data)| data.kind() == EntryKind::Tree)
    {
        Some(
            workspace
                .storage_set()
                .map_err(|error| WriteError::Storage {
                    reason: error.to_string(),
                })?,
        )
    } else {
        None
    };

    let folded = fold(&plan, &root, &index, store.as_ref(), &runtime)?;

    let staging = Staging::new(&plan.root);
    staging.ensure_store().map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;

    if !folded.entries.is_empty() {
        let staged =
            TreeStructure::build(None, folded.entries).map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
        // A tree being made records nothing yet, so every position the collapse writes is one that
        // appeared, which is what the staging area names beside the structure.
        let recorded =
            TreeStructure::build(None, Vec::new()).map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
        staging
            .write_staged(&recorded, &staged)
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
    }

    // The marks come off once the structure that stands for them is written: a failure here leaves
    // trees the new structure pins and that still say they are trees, which a later run can read.
    for disk in &folded.unmarked {
        unmark_tree(disk)?;
    }

    if !folded.removed.is_empty() {
        let mut batch = layout.batch();
        for id in &folded.removed {
            batch
                .remove_entry(*id)
                .map_err(|error| WriteError::Layout {
                    reason: error.to_string(),
                })?;
        }
        batch.commit().map_err(|error| WriteError::Layout {
            reason: error.to_string(),
        })?;
    }

    Ok(TreeInit {
        path: plan
            .prefix
            .as_ref()
            .map_or_else(|| ".".to_owned(), |prefix| prefix.as_str().to_owned()),
        collapsed: folded.removed.len(),
        is_root: plan.is_root,
    })
}

/// What a collapse turns the entries the directory holds into.
struct Folded {
    /// The positions the tree's first structure holds.
    entries: Vec<TreeEntry>,
    /// The `Uuid`s the Layout stops naming.
    removed: Vec<Uuid>,
    /// The directories a mark comes off, since the position that stands for each pins what its mark
    /// stood for.
    unmarked: Vec<PathBuf>,
}

/// The positions `plan`'s collapse makes, in the order the plan named them.
///
/// An entry the Layout names no version for is one no position can pin, so the run stops naming its
/// path without taking it in: what it held was never recorded, and the work is left as it stands.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when a version cannot be read, and [`WriteError::Storage`] when a
/// tree version's root node cannot be.
fn fold(
    plan: &TreePlan,
    root: &Path,
    index: &VCSIndex,
    store: Option<&StorageSet>,
    runtime: &tokio::runtime::Runtime,
) -> Result<Folded, WriteError> {
    let mut folded = Folded {
        entries: Vec::new(),
        removed: Vec::new(),
        unmarked: Vec::new(),
    };

    for (id, path, data) in &plan.collapse {
        let version = data.version();
        if version == [0; 32] {
            folded.removed.push(*id);
            continue;
        }

        let projection = runtime
            .block_on(read_storage(index, &version))
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
        let record = EntryRecord::of(*id, data, projection).map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

        // A tree the collapse takes in stops being one: the position pins the version its mark stood
        // for, and keeping the mark with the staging area beside it would say the directory is still
        // a tree of its own. What that version says is part of its root node, so it travels with the
        // record the way a position written by a run carries it.
        let record = match (store, data.kind()) {
            (Some(store), EntryKind::Tree) => {
                let node = runtime.block_on(store.node(&projection)).map_err(|error| {
                    WriteError::Storage {
                        reason: error.to_string(),
                    }
                })?;
                folded.unmarked.push(root.join(path.to_path_buf()));

                record.with_pinned_description(node.description().copied())
            }
            _ => record,
        };

        folded.entries.push(TreeEntry::entry(
            relative(plan.prefix.as_ref(), path),
            record,
        ));
        folded.removed.push(*id);
    }

    Ok(folded)
}

/// Deletes everything under the Workspace root except the Workspace's data and the tree marker,
/// and clears the Layout.
///
/// It is the first half of taking a Workspace root over as a tree: what is left is an empty
/// directory with a fresh staging area, and every record of the work that was there is gone with
/// the files. Nothing here is reversible, since an unrecorded file has no content in the store to
/// put back.
///
/// Returns how many entries under the root were deleted, one for each top-level path.
///
/// # Errors
///
/// Returns [`WriteError::Io`] when an entry cannot be read or deleted, and [`WriteError::Layout`]
/// when the Layout cannot be cleared.
pub fn clear_root(workspace: &Workspace, layout: &Layout) -> Result<usize, WriteError> {
    let root = normalize(workspace.get_root());
    let mut cleared = 0;

    let entries = fs::read_dir(&root).map_err(|error| WriteError::Io {
        path: root.display().to_string(),
        reason: error.to_string(),
    })?;

    for entry in entries {
        let entry = entry.map_err(|error| WriteError::Io {
            path: root.display().to_string(),
            reason: error.to_string(),
        })?;
        let path = entry.path();
        let kept = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == ".rola" || name == ".rola-tree");
        if kept {
            continue;
        }

        let metadata = fs::symlink_metadata(&path).map_err(|error| WriteError::Io {
            path: path.display().to_string(),
            reason: error.to_string(),
        })?;
        let removed = if metadata.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        removed.map_err(|error| WriteError::Io {
            path: path.display().to_string(),
            reason: error.to_string(),
        })?;
        cleared += 1;
    }

    let ids: Vec<Uuid> = layout.entries().into_iter().map(|(id, _)| id).collect();
    if !ids.is_empty() {
        let mut batch = layout.batch();
        for id in ids {
            batch.remove_entry(id).map_err(|error| WriteError::Layout {
                reason: error.to_string(),
            })?;
        }
        batch.commit().map_err(|error| WriteError::Layout {
            reason: error.to_string(),
        })?;
    }

    Ok(cleared)
}

/// Makes the tree a directory is in.
///
/// # FFI
///
/// A `RolaWriteTreeInit *` the caller releases with `free_rola_write_tree_init`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `target` is the tree's
/// path, empty for the directory itself, and `force` says the caller has agreed to the collapse.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and the failures
/// [`init`] names.
#[lazyffi(export = rola_write_tree_init)]
pub fn init_at(directory: &Path, target: &str, force: bool) -> Result<WriteTreeInit, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let init = init(&workspace, directory, target, force)?;

    Ok(WriteTreeInit::of(&init))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_utils_location::Locate as _;
    use rorolala_workspace::Workspace;

    use super::{WriteTreeInit, init_at, plan, plan_at};
    use crate::write::WriteError;
    use crate::write::index::write_file_version;
    use rorolala_layout::{EntryKind, LayoutPath, MutableData};
    use rorolala_storage::{Codec, Key, RorolalaStorage, StorageSet};
    use rorolala_tree::{EntryUpdate, FileMode, Staging, TreeEntry, TreeNodes, TreeStructure};
    use rorolala_vcs::{ComputeBlake3, Creator, Message, ROOT_VERSION, VCSIndex, Version};
    use uuid::Uuid;

    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-tree-init-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    #[test]
    fn a_directory_inside_the_workspace_can_be_a_tree() {
        let dir = scratch("plan");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let tree = dir.join("renders");
        fs::create_dir_all(&tree).unwrap();

        let placed = plan(&workspace, &layout, &tree).unwrap();
        assert!(!placed.is_root);
        assert_eq!(placed.prefix.as_ref().unwrap().as_str(), "renders");
        assert_eq!(placed.collapse, Vec::new());

        let root = plan(&workspace, &layout, &dir).unwrap();
        assert!(root.is_root);
        assert!(root.prefix.is_none());

        fs::create_dir_all(tree.join(".rola-tree")).unwrap();
        assert!(plan(&workspace, &layout, &tree).is_none());

        let file = dir.join("a.txt");
        fs::write(&file, b"one").unwrap();
        assert!(plan(&workspace, &layout, &file).is_none());

        let outside = scratch("outside");
        assert!(plan(&workspace, &layout, &outside).is_none());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn a_relative_target_is_read_from_the_run_directory() {
        let dir = scratch("plan-at");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::create_dir_all(dir.join("renders")).unwrap();

        let planned = plan_at(&workspace, &dir, "renders").unwrap();
        assert_eq!(planned.prefix.as_ref().unwrap().as_str(), "renders");

        assert!(plan_at(&workspace, &dir, "missing").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tree_answer_hands_over_what_it_found() {
        let answer = WriteTreeInit {
            path: "renders".to_owned(),
            collapsed: 2,
            is_root: false,
        };

        assert_eq!(answer.path(), "renders");
        assert_eq!(answer.collapsed(), 2);
        assert!(!answer.is_root());
    }

    #[test]
    fn a_directory_outside_every_workspace_makes_no_tree() {
        let dir = scratch("no-workspace");

        assert!(matches!(
            init_at(&dir, "", false),
            Err(WriteError::NoWorkspace)
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_forced_init_makes_a_tree_and_takes_the_files_in() {
        let dir = scratch("init");
        Workspace::create(&dir).unwrap();
        fs::create_dir_all(dir.join("renders")).unwrap();
        fs::write(dir.join("renders/a.psd"), b"one").unwrap();

        let made = init_at(&dir, "renders", true).unwrap();

        assert_eq!(made.path(), "renders");
        assert!(!made.is_root());
        assert!(dir.join("renders/.rola-tree").is_dir());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unforced_init_of_a_root_or_a_collapse_needs_confirmation() {
        let dir = scratch("unforced");
        Workspace::create(&dir).unwrap();

        assert!(matches!(
            init_at(&dir, "", false),
            Err(WriteError::Precondition { .. })
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_forced_init_takes_a_recorded_file_into_the_tree() {
        let dir = scratch("collapse");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let store = RorolalaStorage::at(dir.join(".rola/storage")).unwrap();
        let content = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(store.write_object(b"one", Codec::Raw))
            .unwrap();
        let written = write_file_version(
            &index,
            &content,
            &[0; 32],
            ROOT_VERSION,
            None,
            "alice",
            "first",
        )
        .unwrap();
        layout
            .create_entry(
                Uuid::from_u128(1),
                MutableData::new(None, *written.version.digest(), ""),
            )
            .unwrap();
        layout
            .create_path(
                &LayoutPath::new("renders/a.psd").unwrap(),
                Uuid::from_u128(1),
            )
            .unwrap();
        fs::create_dir_all(dir.join("renders")).unwrap();
        fs::write(dir.join("renders/a.psd"), b"one").unwrap();
        fs::write(dir.join("renders/b.psd"), b"two").unwrap();

        let made = init_at(&dir, "renders", true).unwrap();

        assert_eq!(made.collapsed(), 1);
        assert_eq!(made.path(), "renders");
        assert!(dir.join("renders/.rola-tree").is_dir());

        // What the file was recorded at is a position now, and the change that says it appeared is
        // what a commit names beside the structure.
        let staged = Staging::new(&dir.join("renders"))
            .structure()
            .unwrap()
            .unwrap();
        let record = staged.entry("a.psd").unwrap().record().unwrap();
        assert_eq!(record.id(), Uuid::from_u128(1));
        assert_eq!(record.version(), *written.version.digest());
        assert_eq!(record.projection(), &content);
        assert!(!record.is_tree());
        assert_eq!(
            Staging::new(&dir.join("renders")).entry_updates().unwrap(),
            [EntryUpdate::Uuid {
                path: "a.psd".to_owned(),
                old: None,
                new: Uuid::from_u128(1),
            }]
        );

        // The path stopped being one the Layout names, and what it held is the same content.
        let layout = workspace.layout().unwrap();
        assert!(
            layout
                .id_of(&LayoutPath::new("renders/a.psd").unwrap())
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A version of `structure`, written into the store and the index, with `text` as what it says.
    ///
    /// It answers the version, and the key of the description object its root node names.
    fn tree_version(
        store: &StorageSet,
        index: &VCSIndex,
        structure: &TreeStructure,
        text: &str,
    ) -> ([u8; 32], Key) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let description = runtime
            .block_on(store.write_object(text.as_bytes(), Codec::Raw))
            .unwrap();
        let nodes =
            TreeNodes::from_structure(&structure.clone().with_description(Some(description)))
                .unwrap();

        let mut root = None;
        for (key, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
            root = Some(key);
        }
        let root = root.unwrap();

        let creator = Creator::try_from("alice").unwrap();
        let message = Message::try_from("first").unwrap();
        runtime.block_on(index.write(Version::root())).unwrap();
        let variant = Version::root().new_variant(
            *root.digest(),
            creator.compute_blake3(),
            message.compute_blake3(),
        );
        runtime.block_on(index.write(creator)).unwrap();
        runtime.block_on(index.write(message)).unwrap();
        runtime.block_on(index.write(variant.clone())).unwrap();
        let version = variant.new_version();
        let key = runtime.block_on(index.write(version)).unwrap();

        (*key.digest(), description)
    }

    /// The tree under the directory stops being a tree of its own: the position pins the version its
    /// mark stood for, and the mark with the staging area beside it comes off.
    #[test]
    fn a_forced_init_takes_a_tree_in_as_a_target() {
        let dir = scratch("collapse-tree");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let store = workspace.storage_set().unwrap();

        let subtree = dir.join("art/renders");
        fs::create_dir_all(&subtree).unwrap();
        let inside = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([1; 32]),
            )],
        )
        .unwrap();
        let (version, description) = tree_version(&store, &index, &inside, "the first");
        Staging::new(&subtree).ensure_store().unwrap();

        layout
            .create_entry(
                Uuid::from_u128(7),
                MutableData::new(Some("alice".to_owned()), version, String::new())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art/renders").unwrap(), Uuid::from_u128(7))
            .unwrap();

        let made = init_at(&dir, "art", true).unwrap();

        assert_eq!(made.collapsed(), 1);
        assert!(!subtree.join(".rola-tree").exists(), "the mark came off");

        let staged = Staging::new(&dir.join("art")).structure().unwrap().unwrap();
        let record = staged.entry("renders").unwrap().record().unwrap();
        assert_eq!(record.id(), Uuid::from_u128(7));
        assert_eq!(record.version(), version);
        assert!(record.is_tree());
        assert_eq!(record.pinned_description(), Some(&description));

        let layout = workspace.layout().unwrap();
        assert!(
            layout
                .id_of(&LayoutPath::new("art/renders").unwrap())
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree whose staging area holds work stops the collapse: taking the mark off would drop it.
    #[test]
    fn a_tree_with_work_staged_stops_the_collapse() {
        let dir = scratch("collapse-staged");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();

        let subtree = dir.join("art/renders");
        fs::create_dir_all(&subtree).unwrap();
        Staging::new(&subtree).ensure_store().unwrap();
        Staging::new(&subtree)
            .write_structure(
                &TreeStructure::build(
                    None,
                    [TreeEntry::file(
                        "b.psd",
                        FileMode::Regular,
                        Key::new([2; 32]),
                    )],
                )
                .unwrap(),
            )
            .unwrap();
        layout
            .create_entry(
                Uuid::from_u128(7),
                MutableData::new(Some("alice".to_owned()), [5; 32], String::new())
                    .with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art/renders").unwrap(), Uuid::from_u128(7))
            .unwrap();

        assert!(matches!(
            init_at(&dir, "art", true),
            Err(WriteError::Precondition { .. })
        ));
        assert!(subtree.join(".rola-tree").is_dir(), "the mark stayed");
        assert!(!dir.join("art/.rola-tree").exists(), "no tree was made");

        let _ = fs::remove_dir_all(&dir);
    }

    /// What a tree inside the directory holds is that tree's, so the collapse leaves it where it is.
    #[test]
    fn a_tree_takes_what_it_holds_and_leaves_what_a_tree_inside_holds() {
        let dir = scratch("collapse-under-tree");
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        fs::create_dir_all(dir.join("art/renders")).unwrap();

        layout
            .create_entry(
                Uuid::from_u128(7),
                MutableData::new(None, [5; 32], String::new()).with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art/renders").unwrap(), Uuid::from_u128(7))
            .unwrap();
        layout
            .create_entry(
                Uuid::from_u128(8),
                MutableData::new(None, [3; 32], String::new()),
            )
            .unwrap();
        layout
            .create_path(
                &LayoutPath::new("art/renders/a.psd").unwrap(),
                Uuid::from_u128(8),
            )
            .unwrap();
        layout
            .create_entry(
                Uuid::from_u128(9),
                MutableData::new(None, [4; 32], String::new()),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new("art/top.psd").unwrap(), Uuid::from_u128(9))
            .unwrap();

        let planned = plan(&workspace, &layout, &dir.join("art")).unwrap();

        let paths: Vec<&str> = planned
            .collapse
            .iter()
            .map(|(_, path, _)| path.as_str())
            .collect();
        assert_eq!(paths, ["art/renders", "art/top.psd"]);
        assert!(planned.staged.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
