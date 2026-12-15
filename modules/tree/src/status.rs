//! How a tree's work stands beside what it records and what it has staged.

use std::collections::BTreeMap;

use rorolala_storage::Key;

use crate::consts::CONFLICT_MARK;
use crate::node::{NodeEntry, NodeEntryKind, TreeNodes};
use crate::staging::EntryUpdate;
use crate::structure::{EntryKind, EntryRecord, TreeEntry, TreeStructure};

/// What happened to one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// The path is in the later structure and not the earlier one.
    Added,
    /// The path is in both, and what it holds changed.
    Modified,
    /// The path is in both and holds the same content, and its mode or its link target changed.
    Metadata,
    /// The path is in the earlier structure and not the later one.
    Deleted,
    /// The path is in both, and what it is changed.
    TypeChanged,
    /// The path moved: it is at another path in the later structure.
    Renamed,
}

/// One path that differs between two structures.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Change {
    /// The path in the later structure, or the path it was at for a deletion.
    pub path: String,

    /// What the path is in the later structure, or was for a deletion.
    pub kind: EntryKind,

    /// What happened to it.
    pub change: ChangeKind,

    /// Where it was, for a rename.
    pub old_path: Option<String>,

    /// What a position records, when the change is to one.
    ///
    /// Its fields are the change's own in data: `uuid`, `version` and `target_kind` name the
    /// position the change is about, whichever side of the change still holds one.
    #[serde(flatten)]
    pub record: Option<EntryRecord>,

    /// What moved at the position, as a staging area writes it down: `U` for a `Uuid` that changed
    /// and `V` for a version that moved. A path that stopped being a position says nothing here:
    /// what it no longer is is the change itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<EntryUpdate>,
}

impl Change {
    /// The name of what happened, as data names it.
    ///
    /// It is the word a reading is asked for rather than a sentence a person is shown, so it does
    /// not change with the language the run is in.
    #[must_use]
    pub const fn status(&self) -> &'static str {
        match self.change {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Metadata => "metadata",
            ChangeKind::Deleted => "deleted",
            ChangeKind::TypeChanged => "type_changed",
            ChangeKind::Renamed => "renamed",
        }
    }
}

/// One path a merge left in conflict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Conflict {
    /// The path the two sides disagree about.
    pub path: String,

    /// The conflict copy that holds the other side.
    pub theirs: String,
}

/// One path the tree holds and nothing staged has.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Untracked {
    /// The path.
    pub path: String,

    /// What it is.
    pub kind: EntryKind,
}

/// How a tree stands: what is staged, what is changed but not staged, and what a merge left.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct TreeStatus {
    /// Paths that differ between the recorded version and the staged structure.
    pub staged: Vec<Change>,

    /// Paths that differ between the staged structure and the work on disk.
    pub unstaged: Vec<Change>,

    /// Paths the work holds and the staged structure does not.
    pub untracked: Vec<Untracked>,

    /// Paths a merge left in conflict.
    pub conflicts: Vec<Conflict>,

    /// Whether the tree's own Layout entry is a change that must not be recorded.
    ///
    /// A tree is one entry of the Layout, so a base another side has moved past, or a lock another account
    /// holds, makes every change under it the wrong change rather than this account's work. The tree's own
    /// reading does not know the Layout, so the answer is filled in by the reader that does.
    pub wrong: bool,
}

impl TreeStatus {
    /// Whether nothing is staged, changed or in conflict.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.staged.is_empty()
            && self.unstaged.is_empty()
            && self.untracked.is_empty()
            && self.conflicts.is_empty()
            && !self.wrong
    }
}

/// How the work stands beside the recorded version and the staged structure.
///
/// `conflicts` is the paths a merge left, which the caller read from the tree's own list. A
/// conflict copy is not reported as untracked: it is the merge's, and it is named by the conflict.
#[must_use]
pub fn compare(
    recorded: &TreeStructure,
    staged: &TreeStructure,
    work: &TreeStructure,
    conflicts: &[String],
) -> TreeStatus {
    // Each structure is read into its nodes once, so a clean tree does not rebuild the same
    // structure for each side of each comparison. A side that stands as the other does is no
    // change and no move to look for.
    let recorded_nodes = nodes_of(recorded);
    let staged_nodes = nodes_of(staged);
    let work_nodes = nodes_of(work);

    let same_recorded = recorded == staged;
    let mut staged_changes = if same_recorded {
        Vec::new()
    } else {
        difference_nodes(recorded_nodes.as_ref(), staged_nodes.as_ref())
    };
    if !same_recorded {
        detect_renames(&mut staged_changes, recorded, staged, false);
    }

    let same_work = staged == work;
    let mut work_changes = if same_work {
        Vec::new()
    } else {
        difference_nodes(staged_nodes.as_ref(), work_nodes.as_ref())
    };
    let untracked = if same_work {
        Vec::new()
    } else {
        detect_renames(&mut work_changes, staged, work, true)
    };

    TreeStatus {
        staged: staged_changes,
        unstaged: work_changes,
        untracked,
        conflicts: conflicts
            .iter()
            .map(|path| Conflict {
                path: path.clone(),
                theirs: conflict_copy(path),
            })
            .collect(),
        wrong: false,
    }
}

/// The changes from `before` to `after`, path by path.
///
/// It is what two versions of a tree hold apart: a path added, gone, holding other content, another
/// kind, or another mode. A move is not read as a move here, since two versions name their paths
/// rather than the work, so a path that moved is a deletion and an addition.
#[must_use]
pub fn diff(before: &TreeStructure, after: &TreeStructure) -> Vec<Change> {
    difference(before, after)
}

/// The changes from `before` to `after`, without paths that only moved.
///
/// The walk is by node key rather than path by path: two directories with one key hold the same
/// names with the same content, so a subtree both versions share is skipped whole and only the
/// nodes that differ are looked into. What comes back is the same list of paths either way.
fn difference(before: &TreeStructure, after: &TreeStructure) -> Vec<Change> {
    let before_nodes = nodes_of(before);
    let after_nodes = nodes_of(after);

    difference_nodes(before_nodes.as_ref(), after_nodes.as_ref())
}

/// The changes from the nodes of `before` to the nodes of `after`, path by path.
fn difference_nodes(before: Option<&TreeNodes>, after: Option<&TreeNodes>) -> Vec<Change> {
    #[cfg(test)]
    DIFFERENCE_WALKS.with(|walks| walks.set(walks.get() + 1));

    let (Some(before_nodes), Some(after_nodes)) = (before, after) else {
        return Vec::new();
    };

    let mut changes = Vec::new();
    compare_nodes(
        before_nodes,
        before_nodes.root(),
        after_nodes,
        after_nodes.root(),
        "",
        &mut changes,
    );

    changes.sort_by(|left, right| left.path.cmp(&right.path));

    changes
}

/// The nodes `structure` is made of, or nothing when it cannot be read into them.
fn nodes_of(structure: &TreeStructure) -> Option<TreeNodes> {
    #[cfg(test)]
    NODE_BUILDS.with(|builds| builds.set(builds.get() + 1));

    TreeNodes::from_structure(structure).ok()
}

#[cfg(test)]
thread_local! {
    /// How many structures a comparison built nodes for on this test thread.
    static NODE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many node walks a comparison made on this test thread.
    static DIFFERENCE_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Clears what a test thread counted before a comparison.
#[cfg(test)]
fn reset_counts() {
    NODE_BUILDS.with(|builds| builds.set(0));
    DIFFERENCE_WALKS.with(|walks| walks.set(0));
}

/// How many node builds and walks the comparison on this test thread made.
#[cfg(test)]
fn counts() -> (usize, usize) {
    (
        NODE_BUILDS.with(std::cell::Cell::get),
        DIFFERENCE_WALKS.with(std::cell::Cell::get),
    )
}

/// Walks the nodes two versions are made of, skipping a subtree whose key both share.
// The walk is one pass over the nodes: splitting it would scatter the view of what is a position,
// what is a file and what is a directory across helpers that each have to restate the rest.
#[allow(clippy::too_many_lines)]
fn compare_nodes(
    before: &TreeNodes,
    before_key: Key,
    after: &TreeNodes,
    after_key: Key,
    prefix: &str,
    changes: &mut Vec<Change>,
) {
    if before_key == after_key {
        return;
    }

    let (Some(left), Some(right)) = (before.node(&before_key), after.node(&after_key)) else {
        return;
    };

    let mut names: Vec<&str> = left
        .entries()
        .iter()
        .map(NodeEntry::name)
        .chain(right.entries().iter().map(NodeEntry::name))
        .collect();
    names.sort_unstable();
    names.dedup();

    for name in names {
        let at = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };

        match (left.entry(name), right.entry(name)) {
            (Some(one), Some(other)) => {
                // A path that is a position on either side is compared as a position, which keeps
                // what the work a position pins may be, a file or a directory, from being read as a
                // change of what the path is.
                if one.entry_kind() == EntryKind::Entry || other.entry_kind() == EntryKind::Entry {
                    if position_changed(one, other) {
                        let was = record_of(one);
                        let now = record_of(other);
                        let update = update_of(&at, was, now);
                        changes.push(Change {
                            path: at,
                            kind: EntryKind::Entry,
                            change: ChangeKind::Modified,
                            old_path: None,
                            record: now.or(was).cloned(),
                            update,
                        });
                    }

                    continue;
                }

                if one.entry_kind() != other.entry_kind() {
                    changes.push(Change {
                        path: at,
                        kind: other.entry_kind(),
                        change: ChangeKind::TypeChanged,
                        old_path: None,
                        record: None,
                        update: None,
                    });

                    continue;
                }

                match (one.kind(), other.kind()) {
                    (
                        NodeEntryKind::File {
                            mode: was,
                            storage: held,
                        },
                        NodeEntryKind::File {
                            mode: now,
                            storage: aimed,
                        },
                    ) => {
                        if held != aimed {
                            changes.push(Change {
                                path: at,
                                kind: EntryKind::File,
                                change: ChangeKind::Modified,
                                old_path: None,
                                record: None,
                                update: None,
                            });
                        } else if was != now {
                            changes.push(Change {
                                path: at,
                                kind: EntryKind::File,
                                change: ChangeKind::Metadata,
                                old_path: None,
                                record: None,
                                update: None,
                            });
                        }
                    }
                    (
                        NodeEntryKind::Symlink { target: held },
                        NodeEntryKind::Symlink { target: aimed },
                    ) => {
                        if held != aimed {
                            changes.push(Change {
                                path: at,
                                kind: EntryKind::Symlink,
                                change: ChangeKind::Modified,
                                old_path: None,
                                record: None,
                                update: None,
                            });
                        }
                    }
                    (
                        NodeEntryKind::Directory { node: was },
                        NodeEntryKind::Directory { node: now },
                    ) => {
                        compare_nodes(before, *was, after, *now, &at, changes);
                    }
                    // The kinds are equal, so the shapes are the pairs above.
                    _ => {}
                }
            }
            (Some(one), None) => removed(before, one, &at, changes),
            (None, Some(other)) => gained(after, other, &at, changes),
            (None, None) => {}
        }
    }
}

/// Whether the position `one` became something else at `other`.
///
/// A position is what it records: the version it pins and what it says about it. One side that is not
/// a position at all is a change too, since the work there is no longer what the position pins.
fn position_changed(one: &NodeEntry, other: &NodeEntry) -> bool {
    !matches!(
        (one.kind(), other.kind()),
        (
            NodeEntryKind::Entry { record: was },
            NodeEntryKind::Entry { record: now }
        ) if was == now
    )
}

/// The position `entry` records, when it is one.
const fn record_of(entry: &NodeEntry) -> Option<&EntryRecord> {
    match entry.kind() {
        NodeEntryKind::Entry { record } => Some(record),
        _ => None,
    }
}

/// What moved at a position between the two records, as a staging area writes it down.
///
/// It is the same reading `updates_between` makes: a path that stopped being a position says
/// nothing, a path that became one names no `Uuid` before it, and a position that kept its `Uuid`
/// is a version change when the version moved.
fn update_of(
    at: &str,
    was: Option<&EntryRecord>,
    now: Option<&EntryRecord>,
) -> Option<EntryUpdate> {
    match (was, now) {
        (Some(was), Some(now)) if was.id() == now.id() => (was.version() != now.version())
            .then_some(EntryUpdate::Version {
                path: at.to_owned(),
                id: now.id(),
                old: was.version(),
                new: now.version(),
            }),
        (Some(was), Some(now)) => Some(EntryUpdate::Uuid {
            path: at.to_owned(),
            old: Some(was.id()),
            new: now.id(),
        }),
        (None, Some(now)) => Some(EntryUpdate::Uuid {
            path: at.to_owned(),
            old: None,
            new: now.id(),
        }),
        _ => None,
    }
}

/// Adds every path `entry` holds to `changes` as deleted.
fn removed(nodes: &TreeNodes, entry: &NodeEntry, at: &str, changes: &mut Vec<Change>) {
    changes.push(Change {
        path: at.to_owned(),
        kind: entry.entry_kind(),
        change: ChangeKind::Deleted,
        old_path: None,
        record: record_of(entry).cloned(),
        update: None,
    });

    if let Some(key) = entry.node()
        && let Some(node) = nodes.node(key)
    {
        for child in node.entries() {
            removed(nodes, child, &child_path(at, child.name()), changes);
        }
    }
}

/// Adds every path `entry` holds to `changes` as added.
fn gained(nodes: &TreeNodes, entry: &NodeEntry, at: &str, changes: &mut Vec<Change>) {
    let record = record_of(entry);
    changes.push(Change {
        path: at.to_owned(),
        kind: entry.entry_kind(),
        change: ChangeKind::Added,
        old_path: None,
        record: record.cloned(),
        update: record.map(|record| EntryUpdate::Uuid {
            path: at.to_owned(),
            old: None,
            new: record.id(),
        }),
    });

    if let Some(key) = entry.node()
        && let Some(node) = nodes.node(key)
    {
        for child in node.entries() {
            gained(nodes, child, &child_path(at, child.name()), changes);
        }
    }
}

/// The path one name of `parent` is at.
fn child_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// Pairs the paths that disappeared with paths that appeared holding the same content.
///
/// The same storage under two paths is the same file moved: a move is a fact for the bytes a store
/// holds, and it costs one comparison. A text file edited while it moved is not a strong move and
/// stays a deletion and an addition here; guessing at it is the tree's own likeness reading, which
/// lives outside this comparison.
///
/// What appeared and was not paired with a path that went is answered as untracked when
/// `added_are_untracked` is set, and taken out of the changes; a staged addition is a change of the
/// version rather than something the work holds untracked.
#[allow(
    clippy::too_many_lines,
    reason = "one pass pairing both files and positions that moved, so a path is paired once"
)]
fn detect_renames(
    changes: &mut Vec<Change>,
    before: &TreeStructure,
    after: &TreeStructure,
    added_are_untracked: bool,
) -> Vec<Untracked> {
    let before_paths = by_path(before);
    let after_paths = by_path(after);

    let mut deleted: BTreeMap<[u8; 32], Vec<(usize, String)>> = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        if change.change != ChangeKind::Deleted {
            continue;
        }

        if let Some(entry) = before_paths.get(change.path.as_str())
            && entry.kind() == EntryKind::File
            && let Some(storage) = entry.storage()
        {
            deleted
                .entry(*storage.digest())
                .or_default()
                .push((index, change.path.clone()));
        }
    }

    let mut used = vec![false; changes.len()];
    let mut renames: Vec<Change> = Vec::new();

    for (index, change) in changes.iter().enumerate() {
        if change.change != ChangeKind::Added {
            continue;
        }

        let Some(entry) = after_paths.get(change.path.as_str()) else {
            continue;
        };
        let Some(storage) = entry.storage() else {
            continue;
        };

        let Some(list) = deleted.get_mut(storage.digest()) else {
            continue;
        };
        let Some((from_index, from)) = list.pop() else {
            continue;
        };

        used[index] = true;
        used[from_index] = true;
        renames.push(Change {
            path: change.path.clone(),
            kind: entry.kind(),
            change: ChangeKind::Renamed,
            old_path: Some(from),
            record: entry.record().cloned(),
            update: change.update.clone(),
        });
    }

    // A position that moved is also a rename: the path it was at is gone, and the new path holds
    // either the position itself, when the move is staged, or what it pins, when the work moved.
    for (index, change) in changes.iter().enumerate() {
        if used[index] || change.change != ChangeKind::Deleted || change.kind != EntryKind::Entry {
            continue;
        }
        let Some(record) = change.record.as_ref() else {
            continue;
        };

        let Some((added_index, added)) =
            changes.iter().enumerate().find(|(other, other_change)| {
                if used[*other] || other_change.change != ChangeKind::Added {
                    return false;
                }

                match other_change.kind {
                    EntryKind::Entry => after_paths
                        .get(other_change.path.as_str())
                        .and_then(|entry| entry.record())
                        .is_some_and(|now| now == record),
                    EntryKind::File => {
                        !record.is_tree()
                            && after_paths
                                .get(other_change.path.as_str())
                                .and_then(|entry| entry.storage())
                                .is_some_and(|storage| storage == record.projection())
                    }
                    EntryKind::Directory => {
                        record.is_tree() && moved_tree_matches(after, &other_change.path, record)
                    }
                    EntryKind::Symlink => false,
                }
            })
        else {
            continue;
        };

        used[index] = true;
        used[added_index] = true;
        if added.kind == EntryKind::Directory {
            let prefix = format!("{}/", added.path);
            for (child_index, child) in changes.iter().enumerate() {
                if child.path.starts_with(&prefix) {
                    used[child_index] = true;
                }
            }
        }
        renames.push(Change {
            path: added.path.clone(),
            kind: EntryKind::Entry,
            change: ChangeKind::Renamed,
            old_path: Some(change.path.clone()),
            record: Some(record.clone()),
            update: added.update.clone(),
        });
    }

    let kept: Vec<Change> = std::mem::take(changes)
        .into_iter()
        .enumerate()
        .filter_map(|(index, change)| (!used[index]).then_some(change))
        .collect();
    *changes = kept;
    changes.append(&mut renames);
    changes.sort_by(|left, right| left.path.cmp(&right.path));

    if !added_are_untracked {
        return Vec::new();
    }

    let untracked: Vec<Untracked> = changes
        .iter()
        .filter(|change| change.change == ChangeKind::Added)
        .map(|change| Untracked {
            path: change.path.clone(),
            kind: change.kind,
        })
        .collect();

    changes.retain(|change| change.change != ChangeKind::Added);

    untracked
}

/// Whether the work under `at` is the tree `record` pins.
///
/// The work reads as an ordinary directory when it is not the pinned tree, so the root its names
/// make is compared with the projection the record carries.
fn moved_tree_matches(after: &TreeStructure, at: &str, record: &EntryRecord) -> bool {
    let prefix = format!("{at}/");
    let inner: Vec<TreeEntry> = after
        .entries()
        .iter()
        .filter(|entry| entry.path().starts_with(&prefix))
        .map(|entry| entry.rebased(&entry.path()[prefix.len()..]))
        .collect();
    let Ok(structure) = TreeStructure::build(None, inner) else {
        return false;
    };
    let structure = structure.with_description(record.pinned_description().copied());

    TreeNodes::from_structure(&structure).is_ok_and(|nodes| nodes.root() == *record.projection())
}

/// The conflict copy beside `path`: its name with the conflict marker before its extension.
///
/// `textures/raw.psd` becomes `textures/raw~theirs.psd`, a name with no extension gets the marker at
/// its end, and a name that begins with a dot keeps that dot as part of its name.
#[must_use]
pub fn conflict_copy(path: &str) -> String {
    let (directory, name) = path
        .rsplit_once('/')
        .map_or(("", path), |(directory, name)| (directory, name));

    let copy = match name.rsplit_once('.') {
        Some((stem, suffix)) if !stem.is_empty() && !suffix.is_empty() => {
            format!("{stem}{CONFLICT_MARK}.{suffix}")
        }
        _ => format!("{name}{CONFLICT_MARK}"),
    };

    if directory.is_empty() {
        copy
    } else {
        format!("{directory}/{copy}")
    }
}

/// The entries of `structure`, by path.
fn by_path(structure: &TreeStructure) -> BTreeMap<&str, &TreeEntry> {
    structure
        .entries()
        .iter()
        .map(|entry| (entry.path(), entry))
        .collect()
}

#[cfg(test)]
mod tests {
    use rorolala_layout::EntryKind as TargetKind;
    use rorolala_layout::MutableData;
    use rorolala_storage::Key;
    use uuid::Uuid;

    use super::{ChangeKind, TreeStatus, compare, conflict_copy};
    use crate::structure::{EntryKind, EntryRecord, FileMode, TreeEntry, TreeStructure};

    /// A key standing for content a test does not need to store.
    fn key(seed: u8) -> Key {
        Key::new([seed; 32])
    }

    /// A position at `path` pinning the version `version`.
    fn position(path: &str, version: u8) -> TreeEntry {
        let data = MutableData::new(
            Some("alice".to_owned()),
            [version; 32],
            "a scene".to_owned(),
        )
        .with_kind(TargetKind::File);
        let record = EntryRecord::of(Uuid::from_u128(7), &data, key(version)).unwrap();

        TreeEntry::entry(path, record)
    }

    /// A structure of files, each holding the content its seed names.
    fn tree(files: &[(&str, u8)]) -> TreeStructure {
        TreeStructure::build(
            None,
            files
                .iter()
                .map(|(path, seed)| TreeEntry::file(*path, FileMode::Regular, key(*seed))),
        )
        .unwrap()
    }

    #[test]
    fn a_path_that_appeared_is_staged_as_added() {
        let recorded = tree(&[("a.psd", 1)]);
        let staged = tree(&[("a.psd", 1), ("b.psd", 2)]);
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.staged[0].path, "b.psd");
        assert_eq!(status.staged[0].change, ChangeKind::Added);
        assert_eq!(status.unstaged, Vec::new());
        assert_eq!(status.untracked, Vec::new());
    }

    #[test]
    fn a_path_whose_content_changed_but_was_not_staged_is_unstaged_modified() {
        let recorded = tree(&[("a.psd", 1)]);
        let work = tree(&[("a.psd", 3)]);
        let status = compare(&recorded, &recorded, &work, &[]);

        assert_eq!(status.staged, Vec::new());
        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(status.unstaged[0].path, "a.psd");
        assert_eq!(status.unstaged[0].change, ChangeKind::Modified);
    }

    #[test]
    fn a_path_the_work_holds_and_nothing_staged_does_is_untracked() {
        let recorded = tree(&[("a.psd", 1)]);
        let work = tree(&[("a.psd", 1), ("new.psd", 2)]);
        let status = compare(&recorded, &recorded, &work, &[]);

        assert_eq!(status.untracked.len(), 1);
        assert_eq!(status.untracked[0].path, "new.psd");
        assert_eq!(status.unstaged, Vec::new());
    }

    #[test]
    fn a_file_that_moved_holds_the_same_content_and_is_a_rename() {
        let recorded = tree(&[("a.psd", 1)]);
        let staged = tree(&[("b.psd", 1)]);
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.staged[0].change, ChangeKind::Renamed);
        assert_eq!(status.staged[0].path, "b.psd");
        assert_eq!(status.staged[0].old_path.as_deref(), Some("a.psd"));
        assert_eq!(status.untracked, Vec::new());
    }

    #[test]
    fn a_position_that_moved_in_the_work_is_a_rename() {
        let recorded = TreeStructure::build(None, [position("a.psd", 1)]).unwrap();
        let work = tree(&[("b.psd", 1)]);
        let status = compare(&recorded, &recorded, &work, &[]);

        assert_eq!(status.staged, Vec::new());
        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(status.unstaged[0].change, ChangeKind::Renamed);
        assert_eq!(status.unstaged[0].kind, EntryKind::Entry);
        assert_eq!(status.unstaged[0].path, "b.psd");
        assert_eq!(status.unstaged[0].old_path.as_deref(), Some("a.psd"));
        assert_eq!(
            status.unstaged[0].record.as_ref().map(EntryRecord::id),
            Some(Uuid::from_u128(7))
        );
        assert_eq!(status.untracked, Vec::new());
    }

    #[test]
    fn a_position_that_moved_in_staging_is_a_rename() {
        let recorded = TreeStructure::build(None, [position("a.psd", 1)]).unwrap();
        let staged = TreeStructure::build(None, [position("b.psd", 1)]).unwrap();
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.staged[0].change, ChangeKind::Renamed);
        assert_eq!(status.staged[0].kind, EntryKind::Entry);
        assert_eq!(status.staged[0].path, "b.psd");
        assert_eq!(status.staged[0].old_path.as_deref(), Some("a.psd"));
        assert_eq!(status.untracked, Vec::new());
    }

    #[test]
    fn a_pinned_tree_that_moved_in_the_work_is_a_rename() {
        let inner = TreeStructure::build(
            None,
            [TreeEntry::file("inside.psd", FileMode::Regular, key(2))],
        )
        .unwrap();
        let root = crate::node::TreeNodes::from_structure(&inner)
            .unwrap()
            .root();
        let data = MutableData::new(Some("alice".to_owned()), [5; 32], "a scene".to_owned())
            .with_kind(TargetKind::Tree);
        let record = EntryRecord::of(Uuid::from_u128(7), &data, root).unwrap();
        let recorded = TreeStructure::build(None, [TreeEntry::entry("a", record)]).unwrap();
        let work = TreeStructure::build(
            None,
            [
                TreeEntry::directory("b"),
                TreeEntry::file("b/inside.psd", FileMode::Regular, key(2)),
            ],
        )
        .unwrap();

        let status = compare(&recorded, &recorded, &work, &[]);

        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(status.unstaged[0].change, ChangeKind::Renamed);
        assert_eq!(status.unstaged[0].kind, EntryKind::Entry);
        assert_eq!(status.unstaged[0].path, "b");
        assert_eq!(status.unstaged[0].old_path.as_deref(), Some("a"));
        assert_eq!(status.untracked, Vec::new());
    }

    #[test]
    fn a_mode_change_on_the_same_content_is_metadata() {
        let recorded =
            TreeStructure::build(None, [TreeEntry::file("run.sh", FileMode::Regular, key(1))])
                .unwrap();
        let staged = TreeStructure::build(
            None,
            [TreeEntry::file("run.sh", FileMode::Executable, key(1))],
        )
        .unwrap();
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged[0].change, ChangeKind::Metadata);
    }

    #[test]
    fn a_conflict_is_named_beside_the_path_it_is_about() {
        let recorded = tree(&[("textures/b.psd", 1)]);
        let status = compare(
            &recorded,
            &recorded,
            &recorded,
            &["textures/b.psd".to_owned()],
        );

        assert_eq!(status.conflicts.len(), 1);
        assert_eq!(status.conflicts[0].theirs, "textures/b~theirs.psd");
        assert!(!status.is_clean());
    }

    #[test]
    fn a_conflict_copy_is_the_name_with_the_marker_before_its_extension() {
        assert_eq!(conflict_copy("raw.psd"), "raw~theirs.psd");
        assert_eq!(conflict_copy("textures/raw.psd"), "textures/raw~theirs.psd");
        assert_eq!(conflict_copy("readme"), "readme~theirs");
        assert_eq!(conflict_copy(".gitignore"), ".gitignore~theirs");
        assert_eq!(conflict_copy("a.b.c"), "a.b~theirs.c");
    }

    #[test]
    fn a_directory_that_appeared_is_an_addition() {
        let recorded = tree(&[("a.psd", 1)]);
        let staged = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(1)),
                TreeEntry::directory("renders"),
            ],
        )
        .unwrap();
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.staged[0].path, "renders");
        assert_eq!(
            status.staged[0].kind,
            crate::structure::EntryKind::Directory
        );
    }

    /// What a position pins changing is a modification of the position, not a change of what the
    /// path is: the work a position stands for may be a file or a directory, and neither says the
    /// position became something else.
    #[test]
    fn a_position_whose_version_changed_is_a_modified_position() {
        let recorded = TreeStructure::build(None, [position("scene.psd", 1)]).unwrap();
        let staged = TreeStructure::build(None, [position("scene.psd", 2)]).unwrap();
        let status = compare(&recorded, &staged, &staged, &[]);

        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.staged[0].path, "scene.psd");
        assert_eq!(status.staged[0].kind, EntryKind::Entry);
        assert_eq!(status.staged[0].change, ChangeKind::Modified);
    }

    /// A position the work no longer holds reads as the work there instead, and the path is still
    /// reported as the position it was.
    #[test]
    fn a_position_whose_work_changed_is_a_modified_position_too() {
        let recorded = TreeStructure::build(None, [position("scene.psd", 1)]).unwrap();
        let work = TreeStructure::build(
            None,
            [TreeEntry::file("scene.psd", FileMode::Regular, key(4))],
        )
        .unwrap();
        let status = compare(&recorded, &recorded, &work, &[]);

        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(status.unstaged[0].path, "scene.psd");
        assert_eq!(status.unstaged[0].kind, EntryKind::Entry);
        assert_eq!(status.unstaged[0].change, ChangeKind::Modified);
    }

    /// A position unchanged is no change at all, even though the work reads as the content it pins.
    #[test]
    fn a_position_that_still_holds_what_it_pins_is_no_change() {
        let recorded = TreeStructure::build(None, [position("scene.psd", 1)]).unwrap();

        let status = compare(&recorded, &recorded, &recorded, &[]);

        assert!(status.is_clean());
    }

    /// A clean tree is read into its nodes once per structure and walked not at all, and it says
    /// the same nothing it said before.
    #[test]
    fn a_clean_tree_is_read_into_nodes_once_and_keeps_its_answer() {
        let structure = tree(&[
            ("a.psd", 1),
            ("art/b.psd", 2),
            ("art/deep/c.psd", 3),
            ("renders/d.psd", 4),
        ]);

        super::reset_counts();
        let status = compare(&structure, &structure, &structure, &[]);

        assert_eq!(super::counts(), (3, 0));
        assert_eq!(status, TreeStatus::default());
        assert!(status.is_clean());
    }

    /// A tree with changes on both sides builds each structure's nodes once and walks only the
    /// comparisons that can hold a change.
    #[test]
    fn a_changed_tree_builds_each_structure_once() {
        let recorded = tree(&[("a.psd", 1), ("b.psd", 2)]);
        let staged = tree(&[("a.psd", 1), ("b.psd", 3)]);
        let work = tree(&[("a.psd", 1), ("b.psd", 3), ("c.psd", 4)]);

        super::reset_counts();
        let status = compare(&recorded, &staged, &work, &[]);

        assert_eq!(super::counts(), (3, 2));
        assert_eq!(status.staged.len(), 1);
        assert_eq!(status.unstaged, Vec::new());
        assert_eq!(status.untracked.len(), 1);
        assert_eq!(status.untracked[0].path, "c.psd");
    }
}

#[cfg(test)]
mod shape_tests {
    use rorolala_layout::MutableData;
    use uuid::Uuid;

    use super::*;
    use crate::structure::EntryKind;

    /// The reading as data is the shape a caller of the C ABI reads: the four parts, and what a path
    /// is and what happened to it as words.
    #[test]
    fn a_status_serializes_as_the_data_shape() {
        let status = TreeStatus {
            staged: vec![Change {
                path: "a.psd".to_owned(),
                kind: EntryKind::File,
                change: ChangeKind::Modified,
                old_path: None,
                record: None,
                update: None,
            }],
            unstaged: Vec::new(),
            untracked: vec![Untracked {
                path: "b.psd".to_owned(),
                kind: EntryKind::File,
            }],
            conflicts: vec![Conflict {
                path: "c.psd".to_owned(),
                theirs: "c~theirs.psd".to_owned(),
            }],
            wrong: false,
        };

        let value = serde_json::to_value(&status).expect("the reading as data");

        assert_eq!(value["staged"][0]["kind"], "file");
        assert_eq!(value["staged"][0]["change"], "modified");
        assert_eq!(value["untracked"][0]["path"], "b.psd");
        assert_eq!(value["conflicts"][0]["theirs"], "c~theirs.psd");
    }

    /// A change to a position is the shape the reading says it by: kind `entry`, with the `Uuid`,
    /// the version and the target kind beside the move the staging area names.
    #[test]
    fn a_change_to_a_position_carries_its_record_and_its_move() {
        let record = EntryRecord::of(
            Uuid::from_u128(7),
            &MutableData::new(None, [1; 32], String::new()),
            Key::new([2; 32]),
        )
        .expect("a record");
        let change = Change {
            path: "doc.psd".to_owned(),
            kind: EntryKind::Entry,
            change: ChangeKind::Modified,
            old_path: None,
            record: Some(record),
            update: Some(EntryUpdate::Version {
                path: "doc.psd".to_owned(),
                id: Uuid::from_u128(7),
                old: [1; 32],
                new: [3; 32],
            }),
        };

        let value = serde_json::to_value(&change).expect("the change as data");
        let version = serde_json::to_value(Key::new([1; 32])).expect("a version as data");
        let moved = serde_json::to_value(Key::new([3; 32])).expect("a version as data");

        assert_eq!(value["kind"], "entry");
        assert_eq!(value["uuid"], Uuid::from_u128(7).to_string());
        assert_eq!(value["target_kind"], "file");
        assert_eq!(value["version"], version);
        assert_eq!(value["update"]["version"]["old"], version);
        assert_eq!(value["update"]["version"]["new"], moved);
    }
}
