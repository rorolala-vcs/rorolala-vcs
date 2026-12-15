//! Reading a Workspace's tree against the Layout it works from.
//!
//! A Layout names the paths a Workspace works with; the tree is what those paths hold now. Reading
//! the two together answers what changed between them: a path the Layout names that the tree no
//! longer holds ([`TreeDiff::lost`]), a path the tree holds that the Layout does not name
//! ([`TreeDiff::untagged`]), a path that moved ([`TreeDiff::renamed`]), and a path that stayed
//! where it was and whose content changed ([`TreeDiff::modified`]).
//!
//! # How a move is told from a loss and a gain
//!
//! A path that moved is a path that is gone and another that appeared, holding what the first one
//! held. Telling the two apart costs reading content, so it is done in two passes: a file whose
//! digest is one a lost path was last seen with has moved unchanged, and a text file that is alike
//! enough has moved and been edited. The likeness is git's, see [`crate::fingerprint`], and how
//! alike is alike enough is the caller's to say.
//!
//! A file that moved and was edited is counted as a move *and* as a change: what it holds is not
//! what the Layout names, so it is [`TreeDiff::modified`] as well as [`TreeDiff::renamed`].
//!
//! A tree has no content of its own to compare: its structure is the version's, and the work under
//! it is the tree's own reading. What a tree does carry is the id of the Layout entry it is
//! recorded at, written into its `.rola-tree` mark, so a lost tree and a marked directory elsewhere
//! holding the same id are one tree moved. A tree whose id cannot be matched stays a loss and a
//! gain, which is what a reader that shows the two can settle by hand.
//!
//! # What it remembers
//!
//! A move is worked out from what a lost path held, which is not on disk any more, so the reading
//! keeps what it found: see [`crate::Cache`]. A file whose time and length have not changed is not
//! read again, and a lost path is recognised by what the last reading wrote down about it. A
//! reading of a tree that has never been read has no such memory, so a move that happened before
//! the first reading is seen as a loss and a gain rather than as a move.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{EntryKind, Layout, LayoutPath};
use rorolala_utils_constants::{TREE_ENTRY_ID_FILE, WORKSPACE_CACHE_DIR};
use rorolala_utils_location::Locate as _;
use rorolala_workspace::{Merging, Workspace};
use uuid::Uuid;

use crate::cache::{Cache, Entry};
use crate::error::TreeDiffError;
use crate::scan::TREE_MARK;
use crate::{fingerprint, scan};

/// A path that moved: where the Layout named it, and where the tree holds it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRename {
    /// The path the Layout named it by.
    pub from: LayoutPath,

    /// The path the tree holds it at now.
    pub to: LayoutPath,

    /// Whether the move is one the two being the same bytes makes, a strong move, rather than one
    /// only their likeness suggests, which is a weak move and may be taken back.
    ///
    /// It is the whole of what a caller can tell about a move: a strong one is a fact to be
    /// confirmed, and a weak one is a guess to be confirmed or taken back.
    pub strong: bool,
}

/// One change to a position of a tree, as a Workspace reading says it.
///
/// A position is a path inside a tree that pins one version of one `Uuid`. The walk that reads a
/// Workspace against its Layout does not read inside a tree, so a change to one is what the reading
/// that has the tree crate beside it fills in, the way [`TreeDiff::trees_modified`] is filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryChange {
    /// Where the position sits in the Workspace: the tree's path, and the position's path under it.
    pub path: String,

    /// Whether the change is between the recorded version and what is staged (`true`), or between
    /// what is staged and the work on disk (`false`).
    pub staged: bool,

    /// What happened to it: `added`, `modified`, `deleted`, `metadata`, `type_changed` or
    /// `renamed`.
    pub change: String,

    /// The identity the position follows, as `Uuid` names it.
    pub uuid: uuid::Uuid,

    /// The version it pins, as every other key is written: `blake3:<hex>`.
    pub version: String,

    /// What the position projects to: `file` or `tree`.
    pub target_kind: String,

    /// What moved at the position, as a staging area writes it: `U` for a `Uuid` that changed and
    /// `V` for a version that moved, with what it was and what it is now.
    pub update: Option<EntryMove>,
}

/// What moved at a position, as a staging area writes it down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryMove {
    /// `U` for a `Uuid` that changed, `V` for a version that moved.
    pub kind: String,

    /// What it was before, as a key or a `Uuid` writes it, or `-` for a path that held no position.
    pub old: String,

    /// What it is now.
    pub new: String,
}

/// A path the reading could not look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedPath {
    /// The path as it was seen, which may be one a Layout could not name.
    pub path: String,

    /// Why it could not be looked at.
    pub reason: String,
}

impl FailedPath {
    /// A path that could not be looked at, and why.
    #[must_use]
    pub const fn new(path: String, reason: String) -> Self {
        Self { path, reason }
    }
}

/// How a Workspace's tree stands beside the Layout it works from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeDiff {
    /// Paths the Layout names that the tree no longer holds.
    pub lost: Vec<LayoutPath>,

    /// Paths the tree holds that the Layout does not name.
    pub untagged: Vec<LayoutPath>,

    /// Paths the tree holds that the Layout does not name and the ignore rules govern.
    ///
    /// They are kept apart from [`untagged`](Self::untagged) rather than dropped, because a reader
    /// that wants to show what the rules cover, a browser switching them on, a person asking why a
    /// file is not there, needs to know which gains were left out and why. A path is only here when
    /// the reading left it out for the rules; a move's destination the reading found is in
    /// [`renamed`](Self::renamed) instead, whatever the rules say about where it went.
    pub ignored: Vec<LayoutPath>,

    /// Paths that moved.
    pub renamed: Vec<PathRename>,

    /// Paths that stayed where they were and whose content changed.
    pub modified: Vec<LayoutPath>,

    /// Tree entries whose own reading says the work in them has changed.
    ///
    /// The workspace reading does not read inside a tree: it asks the tree itself, and a reading
    /// that has no tree crate beside it leaves this empty. A tree with unrecorded work is then
    /// reported as itself rather than as a lost path or a gain.
    pub trees_modified: Vec<LayoutPath>,

    /// Changes to the positions the trees hold, each of them one place a `Uuid` is pinned at.
    ///
    /// The walk does not read inside a tree either, so this is what the reading that has the tree
    /// crate beside it fills: every change a tree's own reading finds at one of its positions, the
    /// ones inside a pinned tree included.
    pub entries: Vec<EntryChange>,

    /// Directories that are trees and that no Layout entry names.
    pub untagged_trees: Vec<LayoutPath>,

    /// Paths that could not be looked at.
    pub failed: Vec<FailedPath>,
}

/// How the tree under `workspace` stands beside `layout`, without writing anything.
///
/// Every list is in [`LayoutPath`] order, so the same tree answers the same way twice. `alike` is
/// how alike two text files have to be to count as the same file moved: `0.0` is any likeness,
/// `1.0` is no change at all, and anything past either end is taken as the end. It never touches a
/// binary file, which is the same file moved only when its digest is the one it had.
///
/// It reads the cache the last write left, and does not change it. What a change is told by is not
/// that cache, though, but the digest the Layout was last known to agree with: a file that changed
/// and stayed changed is reported as changed until something records it. A write that wants the
/// next reading to remember this one calls [`tree_diff_remembering`].
///
/// `rules` is the Workspace's ignore rule set, and it governs exactly one list: a path the tree
/// holds and the Layout does not name is left out of [`TreeDiff::untagged`] when the rules say so,
/// and kept in [`TreeDiff::ignored`] instead. A path the Layout names is the work's already,
/// however it was named, and a move the reading found is a fact about it, so neither `lost`,
/// `modified` nor `renamed` is the rules' to touch. The filtering happens after the moves are
/// paired, which is what keeps a file moved into an ignored place a move rather than a loss beside
/// a hidden gain.
///
/// An untracked file is read only when there is something its content could answer: a loss to pair
/// it against, or a caller that asked for the readings, see [`tree_diff_entries`]. A read-only
/// reading with nothing lost leaves untracked files unopened, so an untracked file that cannot be
/// read is not recorded in [`TreeDiff::failed`] by this entry; a caller that must report those
/// failures asks [`tree_diff_entries`] and drops the readings, or remembers what it read.
///
/// # Errors
///
/// Returns [`TreeDiffError::Layout`] if the Layout cannot be read back, and [`TreeDiffError::Io`]
/// if the tree cannot be walked. A single file that cannot be read is not one of these: it is
/// recorded in [`TreeDiff::failed`].
pub fn tree_diff(
    layout: &Layout,
    workspace: &Workspace,
    alike: f32,
    rules: &IgnoreRuleSet,
) -> Result<TreeDiff, TreeDiffError> {
    tree_diff_with(layout, workspace, alike, rules, false, false).map(|(diff, _)| diff)
}

/// The same reading as [`tree_diff`], and it writes down what it read.
///
/// A move can be told from a loss and a gain next time, and a file moved after it changed is
/// recognised as the same file. Only a write flow calls it: `track`, `align`, `checkout` and
/// `retrack` are what have something new to remember.
///
/// # Errors
///
/// Returns what [`tree_diff`] does, and [`TreeDiffError::Io`] when the cache cannot be written.
pub fn tree_diff_remembering(
    layout: &Layout,
    workspace: &Workspace,
    alike: f32,
    rules: &IgnoreRuleSet,
) -> Result<TreeDiff, TreeDiffError> {
    tree_diff_with(layout, workspace, alike, rules, true, true).map(|(diff, _)| diff)
}

/// The same reading as [`tree_diff`], with the readings it kept, and it writes nothing.
///
/// A caller that is about to record work of its own, `track` above all, needs the stamps, digests
/// and spans the reading already found: hashing the same files again would pay for every byte
/// twice. Unlike [`tree_diff`], untracked files are read here even with no loss to pair them
/// against, since a caller that is about to record them needs their readings. The map also keeps
/// what the cache held for a path the Layout names and the tree no longer holds, which is all that
/// is left of it to recognise a move by.
///
/// # Errors
///
/// Returns what [`tree_diff`] does.
pub fn tree_diff_entries(
    layout: &Layout,
    workspace: &Workspace,
    alike: f32,
    rules: &IgnoreRuleSet,
) -> Result<(TreeDiff, BTreeMap<LayoutPath, Entry>), TreeDiffError> {
    tree_diff_with(layout, workspace, alike, rules, false, true)
}

/// Whether the file at `path`, which the Layout names, holds content the Layout does not agree with.
///
/// It answers the one question a single-path status asks about a tracked file without walking the
/// whole tree: the cache entry's stamp and digest are enough while the file has not changed, and
/// only this path is read and hashed when it has. A path the Layout does not name, names as a tree,
/// or whose file is gone or is not a regular file is not a modified file, which is what the
/// whole-tree reading answers as well.
///
/// # Errors
///
/// Returns [`TreeDiffError::Layout`] if the Layout cannot be read back, and [`TreeDiffError::Io`]
/// when a file whose stamp changed or that has no cache entry cannot be read.
pub fn modified_at(
    layout: &Layout,
    workspace: &Workspace,
    path: &LayoutPath,
) -> Result<bool, TreeDiffError> {
    layout.refresh()?;

    let root = workspace.get_root();

    // A variant file is content waiting to be joined rather than work of its own, so the tree
    // reading leaves it out and it is never a change.
    if Merging::read(root).ignored(layout).contains(path) {
        return Ok(false);
    }

    let tracked_file = layout.id_of(path).is_some_and(|id| {
        layout
            .entry(id)
            .is_some_and(|data| data.kind() == EntryKind::File)
    });
    if !tracked_file {
        return Ok(false);
    }

    let disk = root.join(path.to_path_buf());
    let Ok(meta) = fs::symlink_metadata(&disk) else {
        // A file that is gone is a loss rather than a change, and a directory in its place is not
        // the file the Layout names.
        return Ok(false);
    };
    if !meta.is_file() {
        return Ok(false);
    }

    let stamp = crate::scan::stamp(&disk, &meta);
    let previous = Cache::read(&cache_path(root, layout));
    let entry = match previous.get(path) {
        Some(was) if was.same_stamp(&stamp) => was.clone(),
        _ => {
            let read = entry_of(&disk)?;
            let agree = previous
                .get(path)
                .map_or_else(|| Some(read.digest()), Entry::agreed);

            read.with_agreed(agree)
        }
    };

    Ok(entry.agreed() != Some(entry.digest()))
}

/// The tracked files whose content the Layout does not agree with.
///
/// It is the tracked-file part of [`TreeDiff::modified`] in [`tree_diff`] for a caller that only
/// needs to know which tracked files changed: the tree is walked so what is there is known, but only
/// tracked files whose stamp changed or whose cache entry is missing are read and hashed. No
/// untracked file is read, no move or likeness is worked out, and a move's edited destination is not
/// in the answer. Nothing is written.
///
/// # Errors
///
/// Returns [`TreeDiffError::Layout`] if the Layout cannot be read back, and [`TreeDiffError::Io`]
/// if the tree cannot be walked.
pub fn tree_diff_modified(
    layout: &Layout,
    workspace: &Workspace,
) -> Result<Vec<LayoutPath>, TreeDiffError> {
    layout.refresh()?;

    let root = workspace.get_root();
    let (found, _failed) = scan::walk(root);
    let ignored = Merging::read(root).ignored(layout);
    let disk: BTreeMap<LayoutPath, scan::Found> = found
        .into_iter()
        .filter(|file| file.kind == EntryKind::File && !ignored.contains(&file.path))
        .map(|file| (file.path.clone(), file))
        .collect();

    let mut tracked_files: BTreeSet<LayoutPath> = BTreeSet::new();
    for (path, id) in layout.paths() {
        let tree = layout
            .entry(id)
            .is_some_and(|data| data.kind() == EntryKind::Tree);

        if !tree {
            tracked_files.insert(path);
        }
    }

    let previous = Cache::read(&cache_path(root, layout));
    let mut current: BTreeMap<LayoutPath, Entry> = BTreeMap::new();
    let mut unread: Vec<(&LayoutPath, &scan::Found)> = Vec::new();
    for (path, file) in &disk {
        if !tracked_files.contains(path) {
            continue;
        }

        match previous.get(path) {
            Some(was) if was.same_stamp(&file.stamp) => {
                current.insert(path.clone(), was.clone());
            }
            _ => unread.push((path, file)),
        }
    }

    for (path, result) in read_together(&unread) {
        let Ok(read) = result else {
            continue;
        };

        let agree = previous
            .get(path)
            .map_or_else(|| Some(read.digest()), Entry::agreed);

        current.insert(path.clone(), read.with_agreed(agree));
    }

    Ok(current
        .iter()
        .filter(|(_, entry)| entry.agreed() != Some(entry.digest()))
        .map(|(path, _)| path.clone())
        .collect())
}

/// The reading the public entries above make, writing the cache only when `remember` says so.
///
/// `want_untracked` is what [`tree_diff_entries`] sets when the caller needs the readings of
/// untracked files; otherwise a read-only reading without a loss leaves them unread.
// The whole scan is one pass: a split would have to re-establish the order its borrows are taken
// in, and the early returns the scan answers with would become a step's own.
#[allow(clippy::too_many_lines)]
fn tree_diff_with(
    layout: &Layout,
    workspace: &Workspace,
    alike: f32,
    rules: &IgnoreRuleSet,
    remember: bool,
    want_untracked: bool,
) -> Result<(TreeDiff, BTreeMap<LayoutPath, Entry>), TreeDiffError> {
    layout.refresh()?;

    let root = workspace.get_root();
    let (found, mut failed) = scan::walk(root);

    // A variant file is content waiting to be joined into a file the Layout names rather than work
    // of its own, so it is not read at all: what is not read is neither a change nor a gain, and it
    // is not written down for the next reading to mistake for one either.
    let ignored = Merging::read(root).ignored(layout);
    let found: Vec<scan::Found> = found
        .into_iter()
        .filter(|file| !ignored.contains(&file.path))
        .collect();

    // A tree is one entry of the work: the workspace reading compares it as a path, and what is in
    // it is the tree's own reading. So its directory is kept apart from the file map.
    let mut disk_trees: BTreeSet<LayoutPath> = BTreeSet::new();
    let mut disk_files: BTreeMap<LayoutPath, scan::Found> = BTreeMap::new();
    for file in found {
        match file.kind {
            EntryKind::Tree => {
                disk_trees.insert(file.path);
            }
            EntryKind::File => {
                disk_files.insert(file.path.clone(), file);
            }
        }
    }

    // Which entries are files and which are trees is a fact of the Layout, not of the disk.
    let mut tracked_files: BTreeSet<LayoutPath> = BTreeSet::new();
    let mut tracked_trees: BTreeSet<LayoutPath> = BTreeSet::new();
    for (path, id) in layout.paths() {
        let tree = layout
            .entry(id)
            .is_some_and(|data| data.kind() == EntryKind::Tree);

        if tree {
            tracked_trees.insert(path);
        } else {
            tracked_files.insert(path);
        }
    }

    let cache_path = cache_path(root, layout);
    let previous = Cache::read(&cache_path);

    let disk = disk_files;

    // What the Layout names and what the tree holds are told apart before any file is read, since
    // which readings are needed depends on whether anything is lost: a move can only be paired
    // against a loss, so a read-only reading with no loss has no use for an untracked file's digest.
    let mut lost: Vec<LayoutPath> = tracked_files
        .iter()
        .filter(|path| !disk.contains_key(*path))
        .cloned()
        .collect();
    let mut lost_trees: Vec<LayoutPath> = tracked_trees
        .iter()
        .filter(|path| !disk_trees.contains(*path))
        .cloned()
        .collect();
    let mut untagged: Vec<LayoutPath> = disk
        .keys()
        .filter(|path| !tracked_files.contains(*path))
        .cloned()
        .collect();
    let mut untagged_trees: Vec<LayoutPath> = disk_trees
        .iter()
        .filter(|path| !tracked_trees.contains(*path))
        .cloned()
        .collect();

    // An untracked file is read only when the reading has a use for what it holds: a cache to write,
    // a loss to pair it with, or a caller that asked for its reading. A read-only reading with no
    // loss leaves it unread and out of `current`, since nothing it could answer is asked.
    let read_untracked = remember || want_untracked || !lost.is_empty() || !lost_trees.is_empty();

    // What each file on disk holds now. A file whose time and length are what the last reading
    // wrote down is not read again; the rest are read together, since reading and hashing is where
    // the whole reading spends its time.
    let mut current: BTreeMap<LayoutPath, Entry> = BTreeMap::new();
    let mut unread: Vec<(&LayoutPath, &scan::Found)> = Vec::new();
    for (path, file) in &disk {
        if !tracked_files.contains(path) && !read_untracked {
            continue;
        }

        match previous.get(path) {
            Some(was) if was.same_stamp(&file.stamp) => {
                current.insert(path.clone(), was.clone());
            }
            _ => unread.push((path, file)),
        }
    }

    for (path, result) in read_together(&unread) {
        let read = match result {
            Ok(entry) => entry,
            Err(error) => {
                failed.push(FailedPath::new(path.as_str().to_owned(), error.to_string()));
                continue;
            }
        };

        // Reading a file again does not change what the Layout was last known to agree with: a file
        // never read before is one the Layout has not disagreed with, and one read before keeps the
        // agreement, or the disagreement, it had.
        let agree = previous
            .get(path)
            .map_or_else(|| Some(read.digest()), Entry::agreed);

        current.insert(path.clone(), read.with_agreed(agree));
    }

    // What changed is what no longer holds what the Layout agrees with, not what the last reading
    // wrote down, which the reading itself would overwrite. So a file that changed and stayed
    // changed is reported as changed until something records it.
    let mut modified: Vec<LayoutPath> = current
        .iter()
        .filter(|(path, entry)| {
            tracked_files.contains(*path) && entry.agreed() != Some(entry.digest())
        })
        .map(|(path, _)| path.clone())
        .collect();

    // No tree is read here, so no tree entry is a changed one: what a tree reports about its own
    // work is the tree crate's answer, and a reader that has it fills this list.
    let trees_modified: Vec<LayoutPath> = Vec::new();

    let mut renamed = Vec::new();
    let mut moved_from: BTreeSet<LayoutPath> = BTreeSet::new();
    let mut moved_to: BTreeSet<LayoutPath> = BTreeSet::new();

    // First pass: a lost path whose digest is the one an untagged file holds has moved unchanged.
    let mut by_digest: BTreeMap<[u8; 32], Vec<LayoutPath>> = BTreeMap::new();
    for path in &lost {
        if let Some(was) = previous.get(path) {
            by_digest
                .entry(was.digest())
                .or_default()
                .push(path.clone());
        }
    }
    for path in &untagged {
        let Some(entry) = current.get(path) else {
            continue;
        };
        if let Some(list) = by_digest.get_mut(&entry.digest())
            && let Some(from) = list.pop()
        {
            renamed.push(PathRename {
                from: from.clone(),
                to: path.clone(),
                strong: true,
            });
            moved_from.insert(from);
            moved_to.insert(path.clone());
        }
    }

    // Second pass: text a lost path was last seen holding, against text the tree holds now.
    let sources: Vec<&LayoutPath> = lost
        .iter()
        .filter(|path| !moved_from.contains(*path))
        .collect();
    let destinations: Vec<&LayoutPath> = untagged
        .iter()
        .filter(|path| !moved_to.contains(*path))
        .collect();
    for (from, to, _score) in likeness(&sources, &destinations, &previous, &current, alike) {
        renamed.push(PathRename {
            from: from.clone(),
            to: to.clone(),
            // The two are not the same bytes, that is the first pass's business, so the move is
            // one the likeness suggests rather than one the content makes.
            strong: false,
        });
        moved_from.insert(from);
        moved_to.insert(to);
    }

    // Third pass: a lost tree and a marked directory elsewhere keeping the same Layout entry id are
    // one tree moved. The id is the whole of what a tree has to recognise itself by: its structure
    // names paths under the tree, not where the tree itself sits.
    for to in &untagged_trees {
        if moved_to.contains(to) {
            continue;
        }
        let Some(id) = local_id(root, to) else {
            continue;
        };
        let Some(from) = lost_trees
            .iter()
            .find(|path| !moved_from.contains(*path) && layout.id_of(path) == Some(id))
        else {
            continue;
        };

        renamed.push(PathRename {
            from: from.clone(),
            to: to.clone(),
            // The id is the one the Layout names the entry by, so the two are the same entry.
            strong: true,
        });
        moved_from.insert(from.clone());
        moved_to.insert(to.clone());
    }
    lost_trees.retain(|path| !moved_from.contains(path));
    untagged_trees.retain(|path| !moved_to.contains(path));

    // A move is a change as well when what the new path holds is not what the Layout agreed with at
    // the old one, which a file that was edited before it moved is, however alike the two readings
    // of it are.
    for pair in &renamed {
        let agreed = previous.get(&pair.from).and_then(Entry::agreed);
        if agreed != current.get(&pair.to).map(Entry::digest) {
            modified.push(pair.to.clone());
        }
    }

    renamed.sort_by(|left, right| left.from.cmp(&right.from));
    modified.sort_unstable();
    modified.dedup();
    failed.sort_by(|left, right| left.path.cmp(&right.path));

    // What the next reading starts from: what each file holds now, and, for a path the Layout
    // still names but the tree no longer holds, what it held when it was last seen, which is all
    // that is left of it to recognise a move by. The digest the Layout agrees with is carried along,
    // since it is not the reading that changes it.
    for path in &lost {
        if let Some(was) = previous.get(path) {
            current.insert(path.clone(), was.clone());
        }
    }

    // A reading that only wanted to know does not write: the cache is what a write flow leaves for
    // the next one, and a read that changed it would make the same question answer differently
    // depending on who asked it.
    if remember {
        let mut next = Cache::empty();
        for (path, entry) in &current {
            next.insert(path.clone(), entry.clone());
        }
        next.write(&cache_path)?;
    }

    // A path that moved is one move, not also a loss and a gain: what was paired comes out of the
    // two lists it would otherwise sit in.
    lost.retain(|path| !moved_from.contains(path));
    untagged.retain(|path| !moved_to.contains(path));

    // A tree that did not move is a loss, since there are no bytes to compare it by. A tree whose
    // id matched is one move already, and its two paths are out of the two lists they were in.
    lost.extend(lost_trees);
    lost.sort_unstable();

    // The ignore rules govern only what the tree gained, and only once the moves are known: a gain
    // that turned out to be where a tracked file went is a move, and a move is not the rules' to
    // hide. What is left is an addition nobody is answerable for, which is exactly what a rule is
    // written against, and what the rules took is kept, so a reader can say what was left out.
    let mut ignored: Vec<LayoutPath> = Vec::new();
    untagged.retain(|path| {
        if rules.is_ignore(Path::new(path.as_str()), false) {
            ignored.push(path.clone());

            return false;
        }

        true
    });

    // A directory that is a tree but that no entry names is a gain in the same sense a file is, so
    // it is the rules' to hide for the same reason. The rules ask about it as a directory, since
    // that is what a rule ending in `/` is decided by.
    untagged_trees.retain(|path| {
        if rules.is_ignore(Path::new(path.as_str()), true) {
            ignored.push(path.clone());

            return false;
        }

        true
    });

    Ok((
        TreeDiff {
            lost,
            untagged,
            ignored,
            renamed,
            modified,
            trees_modified,
            entries: Vec::new(),
            untagged_trees,
            failed,
        },
        current,
    ))
}

/// Reads and fingerprints `files` at once, answering in the order they were given.
///
/// The work is cut into as many pieces as there are cores to run them on, and each piece is read
/// on a thread of its own. What it costs is what reading costs, which is the whole of what a
/// reading of an unchanged tree does not do; a tree where nothing changed reads nothing here.
// The join handles are collected so that every thread is running before any is waited for;
// joining each as it is spawned would run the reads one after another, which is the whole of what
// this is here to avoid.
#[allow(clippy::needless_collect)]
fn read_together<'a>(
    files: &[(&'a LayoutPath, &'a scan::Found)],
) -> Vec<(&'a LayoutPath, Result<Entry, std::io::Error>)> {
    if files.is_empty() {
        return Vec::new();
    }

    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let pieces = cores.clamp(1, files.len());
    let size = files.len().div_ceil(pieces);

    let read: Vec<Vec<(&LayoutPath, Result<Entry, std::io::Error>)>> =
        std::thread::scope(|scope| {
            let readers: Vec<_> = files
                .chunks(size)
                .map(|chunk| {
                    scope.spawn(move || {
                        chunk
                            .iter()
                            .map(|(path, file)| (*path, read_entry(file)))
                            .collect()
                    })
                })
                .collect();

            // UNWRAP: the thread body only builds `Entry` values from the `fs::read` results it
            // collects, so its only `Err` is a panic propagated from the OS layer, which the
            // `Result` from `join` reports here.
            readers
                .into_iter()
                .map(|reader| reader.join().expect("reading a file never panics"))
                .collect()
        });

    read.into_iter().flatten().collect()
}

/// What a file holds now, read from disk.
fn read_entry(file: &scan::Found) -> Result<Entry, std::io::Error> {
    let found = fingerprint::read(&file.disk)?;

    Ok(Entry::from_stamp(
        file.stamp,
        found.digest(),
        found.into_spans(),
    ))
}

/// The moves among text files: each a lost path, the path it moved to, and how alike the two are.
///
/// Only text takes part: a binary file's likeness is not something this estimates, so it is the
/// same file moved only when its digest says so, which the first pass already found. A pair is
/// taken only when the two are alike enough and neither has been taken already, and the likeliest
/// pairs are taken first.
// A likeness is a ratio of byte counts: the counts themselves are exact integers, while the ratio
// is deliberately `f32`, so the loss the lint warns about is what the comparison is made of rather
// than a hazard of it.
#[allow(clippy::cast_precision_loss)]
fn likeness(
    sources: &[&LayoutPath],
    destinations: &[&LayoutPath],
    previous: &Cache,
    current: &BTreeMap<LayoutPath, Entry>,
    alike: f32,
) -> Vec<(LayoutPath, LayoutPath, f32)> {
    /// A pair that may be the same file moved.
    struct Candidate {
        /// How alike the two are.
        score: f32,
        /// The path the Layout named.
        from: LayoutPath,
        /// The path the tree holds.
        to: LayoutPath,
    }

    // Clamped, since a likeness outside 0..1 says nothing this can use.
    let alike = alike.clamp(0.0, 1.0);

    let mut candidates: Vec<Candidate> = Vec::new();
    for from in sources {
        let Some(source) = previous.get(from) else {
            continue;
        };
        let Some(source_spans) = source.spans() else {
            continue;
        };

        for to in destinations {
            let Some(destination) = current.get(to) else {
                continue;
            };
            let Some(destination_spans) = destination.spans() else {
                continue;
            };

            let max_size = source.size().max(destination.size());
            if max_size == 0 {
                continue;
            }

            // git's own reading of when a size has moved too far to be the same file: what was
            // copied is at most the whole of the smaller file, so a size that differs by more than
            // the likeness allows cannot come out alike enough anyway.
            let delta = source.size().abs_diff(destination.size());
            if (max_size as f32) * (1.0 - alike) < delta as f32 {
                continue;
            }

            let copied = fingerprint::copied(source_spans, destination_spans);
            let score = copied as f32 / max_size as f32;
            if score >= alike {
                candidates.push(Candidate {
                    score,
                    from: (*from).clone(),
                    to: (*to).clone(),
                });
            }
        }
    }

    // Likeliest first, and in path order between the equally likely, so what is taken does not
    // depend on the order the files were walked in.
    candidates.sort_by(|left, right| {
        right
            .score
            .partial_cmp(&left.score)
            .unwrap_or(Ordering::Equal)
            .then_with(|| left.from.cmp(&right.from))
            .then_with(|| left.to.cmp(&right.to))
    });

    let mut taken_from: BTreeSet<LayoutPath> = BTreeSet::new();
    let mut taken_to: BTreeSet<LayoutPath> = BTreeSet::new();
    let mut pairs = Vec::new();
    for candidate in candidates {
        if taken_from.contains(&candidate.from) || taken_to.contains(&candidate.to) {
            continue;
        }

        taken_from.insert(candidate.from.clone());
        taken_to.insert(candidate.to.clone());
        pairs.push((candidate.from, candidate.to, candidate.score));
    }

    pairs
}

/// Where the reading of `layout` keeps what it found, under the Workspace it is read from.
/// Where the analysis of `layout`, under the Workspace at `root`, is kept.
///
/// It is named for the Layout rather than the Workspace, since each Layout describes a tree of its
/// own; a caller that reads the tree beside a Layout and a caller that has to write down what one
/// file looks like reach the same file through this.
#[must_use]
pub fn cache_path(root: &Path, layout: &Layout) -> PathBuf {
    let name = layout
        .dir()
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("layout");

    root.join(WORKSPACE_CACHE_DIR)
        .components()
        .collect::<PathBuf>()
        .join(format!("{name}-analyze"))
        .join("entries")
}

/// The Layout entry id the marked directory at `path` keeps, when it keeps one that reads.
///
/// The file is the tree's own note, not part of its work, so a file that is missing or does not
/// read as a `Uuid` is no id rather than a failure of the reading: the tree is still a gain, and a
/// reader can pair it with a loss itself.
fn local_id(root: &Path, path: &LayoutPath) -> Option<Uuid> {
    let file = root
        .join(path.to_path_buf())
        .join(TREE_MARK)
        .join(TREE_ENTRY_ID_FILE);
    let text = fs::read_to_string(file).ok()?;

    Uuid::parse_str(text.trim()).ok()
}

/// Writes down that a path the Layout names holds what it held where it was, a move having put it there.
///
/// A move is not a change. The entry the Layout agrees with is the *entry*, wherever it is named, so what a
/// reading wrote down about it where it was is what it has where it is: what the file holds is read afresh,
/// it is at another path, so the reading's own skip of a file whose time and length are what they were does
/// not apply, and the digest the Layout was known to agree with is carried over with it.
///
/// Written down as agreement with what the file holds now, a file that was changed before it moved would be a
/// file that changed nothing: the path it moved to is one the Layout names, so there is no move left to be
/// seen either, and the change is one no reading reports. What is written here is what a reading cannot work
/// out for itself, since by the time it looks, the path that would tell it is gone.
///
/// # Errors
///
/// Returns [`TreeDiffError::Io`] when the file at the path, or the cache, could not be read or written.
pub fn remember_moved(
    root: &Path,
    layout: &Layout,
    from: &LayoutPath,
    to: &LayoutPath,
) -> Result<(), TreeDiffError> {
    let disk = root.join(to.to_path_buf());

    // A path that is not a file, a move that landed nowhere, is nothing to write down.
    if !disk.is_file() {
        return Ok(());
    }

    let file = cache_path(root, layout);
    let mut cache = Cache::read(&file);
    let read = entry_of(&disk)?;

    // A path the cache has never read is one nothing has disagreed with yet, which is what a file read for the
    // first time is; a path it has read keeps the agreement, or the disagreement, that entry had.
    cache.insert(
        to.clone(),
        match cache.get(from) {
            Some(was) => read.with_agreed(was.agreed()),
            None => read,
        },
    );

    // Where it came from is left as it is: whether the Layout still names anything there is the Layout's to
    // say, and a reading that finds nothing is one that can still say the file moved.
    cache.write(&file)
}

/// Writes down that a copy at `to` holds what `from` held, so the copy shares the edit state of
/// the original.
///
/// A copy is not a change either. The destination path is one the cache has never read, and a path
/// never read before is assumed to agree with the Layout, so a copy of a file that had changed
/// would be reported as clean. What is carried over is the digest the Layout was last known to
/// agree with at `from`, while the destination's own stamp and digest are read from the copy, the
/// two files being at different paths.
///
/// The source is left as it is: it is still there, and whether the Layout names it is the Layout's
/// to say.
///
/// # Errors
///
/// Returns [`TreeDiffError::Io`] when the copied file, or the cache, could not be read or written.
pub fn remember_copied(
    root: &Path,
    layout: &Layout,
    from: &LayoutPath,
    to: &LayoutPath,
) -> Result<(), TreeDiffError> {
    let disk = root.join(to.to_path_buf());

    // A tree entry has no line of its own in the cache, so a copy that landed a directory is
    // nothing to write down.
    if !disk.is_file() {
        return Ok(());
    }

    let file = cache_path(root, layout);
    let mut cache = Cache::read(&file);
    let read = entry_of(&disk)?;

    // The copy is a new path, so nothing has read it and nothing has disagreed with it yet. The
    // agreement it starts with is the one the source had, which is what makes a copy of a changed
    // file changed as well.
    let agree = cache
        .get(from)
        .map_or_else(|| Some(read.digest()), Entry::agreed);

    cache.insert(to.clone(), read.with_agreed(agree));
    cache.write(&file)
}

/// What the file at `disk` holds now, as a reading of it writes it down.
///
/// It is one file read on its own, for a caller that needs what a file looks like to the analysis
/// without walking the tree around it, aligning a Layout asks for exactly this, to say what a path
/// now holds when the tree and the Layout disagree about where it went.
///
/// # Errors
///
/// Returns what the file could not be read or looked at with.
pub fn entry_of(disk: &Path) -> Result<Entry, std::io::Error> {
    let meta = fs::metadata(disk)?;
    let stamp = crate::scan::stamp(disk, &meta);
    let found = fingerprint::read(disk)?;

    Ok(Entry::from_stamp(stamp, found.digest(), found.into_spans()))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::sleep;
    use std::time::Duration;

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{EntryKind, LayoutPath, MutableData};
    use rorolala_utils_constants::WORKSPACE_IGNORE_RULES_DIR;
    use rorolala_utils_location::Locate as _;
    use rorolala_workspace::Workspace;
    use uuid::Uuid;

    use crate::cache::{Cache, Entry};

    use super::{
        PathRename, cache_path, modified_at, remember_copied, tree_diff, tree_diff_entries,
        tree_diff_modified, tree_diff_remembering,
    };

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-workspace-analyze-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// A path, from text a test can read.
    fn path(text: &str) -> LayoutPath {
        LayoutPath::new(text).unwrap()
    }

    /// A Workspace in a directory of its own, and the Layout it works in.
    ///
    /// Every Workspace has one Layout, which is made with it; every test here works in it.
    fn workspace(label: &str) -> (PathBuf, Workspace) {
        let dir = scratch(label);
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        (dir, workspace)
    }

    /// The Layout a Workspace works in.
    fn working(workspace: &Workspace) -> rorolala_layout::Layout {
        workspace.layout().unwrap()
    }

    /// Makes the Layout a Workspace works in name `text`, held by no account.
    fn track(workspace: &Workspace, id: u128, text: &str) {
        let layout = working(workspace);
        layout
            .create_entry(
                Uuid::from_u128(id),
                MutableData::new(None, [1; 32], "first".to_owned()),
            )
            .unwrap();
        layout
            .create_path(&path(text), Uuid::from_u128(id))
            .unwrap();
    }

    #[test]
    fn a_copy_takes_the_agreement_the_source_had() {
        let (dir, workspace) = workspace("copy-agreement");
        track(&workspace, 1, "one.txt");
        fs::write(dir.join("one.txt"), b"one").unwrap();
        fs::write(dir.join("two.txt"), b"two").unwrap();

        let layout = working(&workspace);
        let file = cache_path(&dir, &layout);

        // A source the reading knows to disagree with the Layout keeps that disagreement at the
        // path it was copied to.
        let mut cache = Cache::empty();
        cache.insert(
            path("one.txt"),
            Entry::new(0, 0, 3, [4; 32], None).disagreed(),
        );
        cache.write(&file).unwrap();

        remember_copied(&dir, &layout, &path("one.txt"), &path("two.txt")).unwrap();

        let after = Cache::read(&file);
        assert_eq!(after.get(&path("two.txt")).unwrap().agreed(), None);
        assert_eq!(after.get(&path("one.txt")).unwrap().agreed(), None);

        // A source the Layout agrees with carries the digest it agreed with, not the copy's own
        // digest, which is the same bytes at a new path.
        let mut cache = Cache::empty();
        cache.insert(path("one.txt"), Entry::new(0, 0, 3, [4; 32], None));
        cache.write(&file).unwrap();

        remember_copied(&dir, &layout, &path("one.txt"), &path("two.txt")).unwrap();

        let after = Cache::read(&file);
        assert_eq!(after.get(&path("two.txt")).unwrap().agreed(), Some([4; 32]));
    }

    #[test]
    fn a_read_does_not_write_the_cache() {
        let (dir, workspace) = workspace("read-only");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"kept").unwrap();

        let layout = working(&workspace);
        let cache = cache_path(&dir, &layout);
        let _ = fs::remove_file(&cache);

        let _ = tree_diff(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();
        assert!(!cache.exists(), "a read wrote the cache");

        let _ = tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();
        assert!(cache.exists(), "a write did not write the cache");
    }

    #[test]
    fn what_the_layout_names_and_the_tree_does_not_is_lost() {
        let (dir, workspace) = workspace("lost");
        track(&workspace, 1, "kept.txt");
        track(&workspace, 2, "gone.txt");

        fs::write(dir.join("kept.txt"), b"kept").unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.lost, vec![path("gone.txt")], "{diff:?}");
        assert_eq!(diff.untagged, vec![path("new.txt")], "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
        assert!(diff.modified.is_empty(), "{diff:?}");
        assert!(diff.failed.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_file_moved_without_changing_is_seen_as_moved() {
        let (dir, workspace) = workspace("moved");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"the same content\n").unwrap();

        let layout = working(&workspace);
        // A first reading writes down what the file holds, so the move can be told next time.
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();

        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(
            diff.renamed,
            vec![PathRename {
                from: path("a.txt"),
                to: path("b.txt"),
                strong: true,
            }],
            "{diff:?}"
        );
        assert!(diff.lost.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
        assert!(diff.modified.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_file_that_stayed_and_changed_is_modified() {
        let (dir, workspace) = workspace("modified");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"before\n").unwrap();

        let layout = working(&workspace);
        // A first reading writes down what the file holds, so the change can be told next time.
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        // Long enough that the change is a change in time as well as in content.
        sleep(Duration::from_millis(20));
        fs::write(dir.join("a.txt"), b"after\n").unwrap();

        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.modified, vec![path("a.txt")], "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_text_file_moved_and_edited_is_moved_and_modified() {
        let (dir, workspace) = workspace("edited");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"one\ntwo\nthree\nfour\n").unwrap();

        let layout = working(&workspace);
        // A first reading writes down what the file holds, so the move can be told next time.
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        // The same prose, moved, with a line added: alike enough to be the same file.
        fs::remove_file(dir.join("a.txt")).unwrap();
        fs::write(dir.join("b.txt"), b"one\ntwo\nthree\nfour\nfive\n").unwrap();

        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(
            diff.renamed,
            vec![PathRename {
                from: path("a.txt"),
                to: path("b.txt"),
                strong: false,
            }],
            "{diff:?}"
        );
        assert_eq!(diff.modified, vec![path("b.txt")], "{diff:?}");
    }

    #[test]
    fn what_a_workspace_keeps_for_itself_is_not_part_of_the_work() {
        let (dir, workspace) = workspace("data-dir");

        // A nested Workspace's work is not this Workspace's to read either.
        let nested = dir.join("nested");
        fs::create_dir_all(nested.join(".rola")).unwrap();
        fs::write(nested.join("hidden.txt"), b"not here").unwrap();

        fs::write(dir.join("seen.txt"), b"here").unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged, vec![path("seen.txt")], "{diff:?}");
    }

    /// The Workspace's own ignore rules, with `lines` written as the one rule file.
    fn rules(dir: &Path, lines: &str) -> IgnoreRuleSet {
        let held = dir.join(WORKSPACE_IGNORE_RULES_DIR);
        fs::create_dir_all(&held).unwrap();
        fs::write(held.join("default"), lines).unwrap();

        IgnoreRuleSet::load(&held, dir).unwrap()
    }

    #[test]
    fn an_ignored_gain_is_no_gain_but_a_move_found_is_still_a_move() {
        let (dir, workspace) = workspace("ignored");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"the same content\n").unwrap();

        let layout = working(&workspace);
        // A first reading writes the cache the move is told by.
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        // A file the rules ignore, and a tracked file moved into a place the rules ignore.
        fs::write(dir.join("scratch.mb"), b"scratch").unwrap();
        fs::rename(dir.join("kept.txt"), dir.join("kept.mb")).unwrap();

        let ignoring = rules(&dir, "*.mb\n");
        let diff = tree_diff_remembering(&layout, &workspace, 0.5, &ignoring).unwrap();

        assert!(diff.untagged.is_empty(), "{diff:?}");
        assert_eq!(diff.ignored, vec![path("scratch.mb")], "{diff:?}");
        assert_eq!(
            diff.renamed,
            vec![PathRename {
                from: path("kept.txt"),
                to: path("kept.mb"),
                strong: true,
            }],
            "{diff:?}"
        );

        // The same reading without the rules sees the gain, since that is what the tree holds.
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();
        assert_eq!(diff.untagged, vec![path("scratch.mb")], "{diff:?}");
    }

    #[test]
    fn an_addition_the_rules_ignore_is_hidden_even_when_its_twin_is_lost() {
        let (dir, workspace) = workspace("ignored-lost");
        track(&workspace, 1, "gone.txt");

        // `gone.txt` is lost, and what turned up beside it matches a rule: the move nobody found
        // reads as a loss alone, which is the ordinary shape of a file that went somewhere the
        // rules govern.
        fs::write(dir.join("scratch.mb"), b"scratch").unwrap();

        let layout = working(&workspace);
        let ignoring = rules(&dir, "*.mb\n");
        let diff = tree_diff_remembering(&layout, &workspace, 0.5, &ignoring).unwrap();

        assert_eq!(diff.lost, vec![path("gone.txt")], "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
        assert_eq!(diff.ignored, vec![path("scratch.mb")], "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
    }

    #[test]
    fn many_files_are_read_back_in_path_order_however_they_are_read() {
        let (dir, workspace) = workspace("many");
        let mut expected = Vec::new();

        // More files than there are cores, so the reading is cut into more than one piece.
        for at in 0..64 {
            let name = format!("file-{at}.txt");
            fs::write(dir.join(&name), format!("file number {at}\n")).unwrap();
            expected.push(path(&name));
        }
        expected.sort_unstable();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged, expected, "{diff:?}");
        assert!(diff.failed.is_empty(), "{diff:?}");
    }

    /// Makes `name` a tree under `dir`, with one file in it.
    fn make_tree(dir: &Path, name: &str) {
        let root = dir.join(name);
        fs::create_dir_all(root.join(".rola-tree")).unwrap();
        fs::write(root.join("inside.txt"), b"inside").unwrap();
    }

    /// Makes the Layout name `tree` as a tree entry.
    fn track_tree(workspace: &Workspace, id: u128, tree: &LayoutPath) {
        let layout = working(workspace);
        layout
            .create_entry(
                Uuid::from_u128(id),
                MutableData::new(None, [1; 32], String::new()).with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout.create_path(tree, Uuid::from_u128(id)).unwrap();
    }

    #[test]
    fn a_directory_holding_a_tree_mark_is_one_gain_rather_than_its_files() {
        let (dir, workspace) = workspace("tree-gain");
        make_tree(&dir, "main");
        fs::write(dir.join("notes.txt"), b"notes").unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged_trees, vec![path("main")], "{diff:?}");
        assert_eq!(diff.untagged, vec![path("notes.txt")], "{diff:?}");
    }

    #[test]
    fn a_tracked_tree_that_is_there_is_not_lost() {
        let (dir, workspace) = workspace("tree-there");
        track_tree(&workspace, 1, &path("main"));
        make_tree(&dir, "main");

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert!(diff.lost.is_empty(), "{diff:?}");
        assert!(diff.untagged_trees.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_tracked_tree_that_is_gone_is_lost() {
        let (_dir, workspace) = workspace("tree-lost");
        track_tree(&workspace, 1, &path("main"));

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.lost, vec![path("main")], "{diff:?}");
        assert!(diff.untagged_trees.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_tracked_tree_moved_with_its_id_is_one_rename() {
        let (dir, workspace) = workspace("tree-moved");
        track_tree(&workspace, 1, &path("main"));
        make_tree(&dir, "main");
        fs::write(
            dir.join("main").join(".rola-tree").join("id"),
            Uuid::from_u128(1).to_string(),
        )
        .unwrap();

        fs::create_dir_all(dir.join("archive")).unwrap();
        fs::rename(dir.join("main"), dir.join("archive").join("main")).unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(
            diff.renamed,
            vec![PathRename {
                from: path("main"),
                to: path("archive/main"),
                strong: true,
            }],
            "{diff:?}"
        );
        assert!(diff.lost.is_empty(), "{diff:?}");
        assert!(diff.untagged_trees.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_tracked_tree_moved_without_its_id_stays_a_loss_and_a_gain() {
        let (dir, workspace) = workspace("tree-moved-unmarked");
        track_tree(&workspace, 1, &path("main"));
        make_tree(&dir, "main");

        fs::create_dir_all(dir.join("archive")).unwrap();
        fs::rename(dir.join("main"), dir.join("archive").join("main")).unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.lost, vec![path("main")], "{diff:?}");
        assert_eq!(diff.untagged_trees, vec![path("archive/main")], "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_tree_the_rules_ignore_is_ignored() {
        let (dir, workspace) = workspace("tree-ignored");
        make_tree(&dir, "main");

        let layout = working(&workspace);
        let ignoring = rules(&dir, "main/\n");
        let diff = tree_diff_remembering(&layout, &workspace, 0.5, &ignoring).unwrap();

        assert!(diff.untagged_trees.is_empty(), "{diff:?}");
        assert_eq!(diff.ignored, vec![path("main")], "{diff:?}");
    }

    #[test]
    fn conflict_copies_are_not_work() {
        let (dir, workspace) = workspace("conflict-copy");
        fs::write(dir.join("raw.psd"), b"ours").unwrap();
        fs::write(dir.join("raw~theirs.psd"), b"theirs").unwrap();
        fs::write(dir.join("keep~theirs"), b"theirs").unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged, vec![path("raw.psd")], "{diff:?}");
    }

    #[test]
    fn a_workspace_whose_root_is_a_tree_is_one_entry_at_the_root() {
        let (dir, workspace) = workspace("root-tree");
        fs::create_dir_all(dir.join(".rola-tree")).unwrap();
        fs::write(dir.join("inside.txt"), b"inside").unwrap();

        let layout = working(&workspace);
        let diff =
            tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged_trees, vec![LayoutPath::root()], "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_read_with_no_loss_does_not_read_untracked_files() {
        let (dir, workspace) = workspace("read-untracked");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"kept").unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();

        let layout = working(&workspace);
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();
        fs::write(dir.join("new.txt"), b"new and longer").unwrap();

        // An untracked file that cannot be read is only a problem to a reading that reads it. With no
        // loss and nothing to remember, the read-only reading has no reason to open it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            fs::set_permissions(dir.join("new.txt"), fs::Permissions::from_mode(0o000)).unwrap();
        }

        let diff = tree_diff(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.untagged, vec![path("new.txt")], "{diff:?}");
        assert!(diff.failed.is_empty(), "{diff:?}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            fs::set_permissions(dir.join("new.txt"), fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    #[test]
    fn a_loss_still_pairs_an_untracked_file_as_a_move() {
        let (dir, workspace) = workspace("read-moved");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"the same content\n").unwrap();

        let layout = working(&workspace);
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();

        // A loss gives the untracked destination something to pair against, so it is read even though
        // this reading writes nothing.
        let diff = tree_diff(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(
            diff.renamed,
            vec![PathRename {
                from: path("a.txt"),
                to: path("b.txt"),
                strong: true,
            }],
            "{diff:?}"
        );
        assert!(diff.lost.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
    }

    #[test]
    fn a_reading_kept_for_tracking_holds_what_was_read_and_what_was_lost() {
        let (dir, workspace) = workspace("entries");
        track(&workspace, 1, "a.txt");
        track(&workspace, 2, "gone.txt");
        fs::write(dir.join("a.txt"), b"a before\n").unwrap();
        fs::write(dir.join("gone.txt"), b"gone\n").unwrap();

        let layout = working(&workspace);
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();
        let before = Cache::read(&cache_path(&dir, &layout));

        fs::remove_file(dir.join("gone.txt")).unwrap();
        fs::write(dir.join("a.txt"), b"a after\n").unwrap();
        fs::write(dir.join("new.txt"), b"new\n").unwrap();

        let (diff, entries) =
            tree_diff_entries(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert_eq!(diff.lost, vec![path("gone.txt")], "{diff:?}");
        assert_eq!(diff.modified, vec![path("a.txt")], "{diff:?}");
        assert_eq!(diff.untagged, vec![path("new.txt")], "{diff:?}");

        let a = entries
            .get(&path("a.txt"))
            .expect("the changed file was read");
        assert_ne!(
            a.agreed(),
            Some(a.digest()),
            "the change is kept as a disagreement"
        );

        let new = entries
            .get(&path("new.txt"))
            .expect("the untracked file was read");
        assert_eq!(new.agreed(), Some(new.digest()));

        let gone = entries
            .get(&path("gone.txt"))
            .expect("the lost reading is kept");
        assert_eq!(
            gone.digest(),
            before.get(&path("gone.txt")).unwrap().digest()
        );
    }

    #[test]
    fn one_path_is_modified_only_when_its_own_stamp_or_digest_says_so() {
        let (dir, workspace) = workspace("modified-at");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"before\n").unwrap();
        fs::write(dir.join("other.txt"), b"untracked\n").unwrap();

        let layout = working(&workspace);
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        assert!(!modified_at(&layout, &workspace, &path("a.txt")).unwrap());
        assert!(!modified_at(&layout, &workspace, &path("other.txt")).unwrap());
        assert!(!modified_at(&layout, &workspace, &path("missing.txt")).unwrap());

        sleep(Duration::from_millis(20));
        fs::write(dir.join("a.txt"), b"after\n").unwrap();

        assert!(modified_at(&layout, &workspace, &path("a.txt")).unwrap());
    }

    #[test]
    fn only_tracked_changes_are_read_by_the_modified_reading() {
        let (dir, workspace) = workspace("modified-only");
        track(&workspace, 1, "a.txt");
        track(&workspace, 2, "b.txt");
        fs::write(dir.join("a.txt"), b"a before\n").unwrap();
        fs::write(dir.join("b.txt"), b"b before\n").unwrap();

        let layout = working(&workspace);
        tree_diff_remembering(&layout, &workspace, 0.5, &IgnoreRuleSet::empty()).unwrap();

        fs::write(dir.join("a.txt"), b"a after\n").unwrap();
        fs::write(dir.join("new.txt"), b"new\n").unwrap();

        assert_eq!(
            tree_diff_modified(&layout, &workspace).unwrap(),
            vec![path("a.txt")]
        );
    }
}
