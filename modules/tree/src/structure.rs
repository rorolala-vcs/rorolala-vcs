//! The structure a tree version names: its paths, what each is, and the content each stands for.

use rorolala_layout::{EntryKind as TargetKind, MutableData};
use rorolala_storage::{Blake3Hash, Key};
use serde::Serialize as _;
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

use crate::TreeError;
use unicode_normalization::UnicodeNormalization as _;

/// What one entry of a tree is.
///
/// The numbers are the ones the structure is written down by, and they are this crate's own: a tree
/// entry's file, directory and link are not the file and tree a Layout entry names. An entry is not
/// a file either: it is a position that pins a version of its own, see [`EntryRecord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum EntryKind {
    /// A file, whose content is stored under a key.
    File = 1,
    /// A directory, which may hold nothing.
    Directory = 2,
    /// A symbolic link, whose target is written down rather than followed.
    Symlink = 3,
    /// A position pinning one version of one `Uuid`.
    Entry = 4,
}

impl EntryKind {
    /// The number this kind is written down by.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// The kind written down by `number`, if this build knows one.
    #[must_use]
    pub const fn from_id(number: u8) -> Option<Self> {
        match number {
            1 => Some(Self::File),
            2 => Some(Self::Directory),
            3 => Some(Self::Symlink),
            4 => Some(Self::Entry),
            _ => None,
        }
    }
}

/// What a tree entry records about the version it pins.
///
/// A Layout entry records this much about a `Uuid`, and a tree entry has no Layout entry of its own,
/// so the record travels with the position. It is the whole of what a version command needs: the
/// identity to follow, the version to start from, and what says what the position holds.
///
/// The record is what a command writes back, so any field of it changing makes another tree version:
/// a description or an owner is part of what the tree records, not a note beside it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EntryRecord {
    /// The entry identity this position follows.
    #[serde(rename = "uuid")]
    id: Uuid,
    /// What the entry is: a file or a tree.
    #[serde(rename = "target_kind", serialize_with = "serialize_target_kind")]
    kind: TargetKind,
    /// Who holds it, when an account does.
    owner: Option<String>,
    /// The version this position pins.
    #[serde(serialize_with = "serialize_version")]
    version: Blake3Hash,
    /// What it says about itself.
    description: String,
    /// The chunking policy this position prefers.
    preference: Option<String>,
    /// The content the version projects to: a file's storage key, or a tree's root node key.
    projection: Key,
    /// The description object the pinned tree version names, when it pins a tree that has one.
    ///
    /// A version's words are not in the work, so the work cannot rebuild the root node of a tree
    /// version that says something. The key is kept here so the work's nodes are built with it and
    /// the two roots compare: without it a pinned tree would read as changed from the moment it was
    /// recorded.
    pinned_description: Option<Key>,
}

impl EntryRecord {
    /// The record of `id`, as `data` describes it, projecting to `projection`.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the version is the root version or `projection` is no
    /// key: neither names content a position could stand for.
    pub fn of(id: Uuid, data: &MutableData, projection: Key) -> Result<Self, TreeError> {
        let version = data.version();
        if version == [0; 32] || *projection.digest() == [0; 32] {
            return Err(TreeError::Malformed);
        }

        Ok(Self {
            id,
            kind: data.kind(),
            owner: data.owner().map(str::to_owned),
            version,
            description: data.description().to_owned(),
            preference: data.preference().map(str::to_owned),
            projection,
            pinned_description: None,
        })
    }

    /// This record with `description` as the description object the pinned tree version names.
    ///
    /// Only a position pinning a tree has one, and a version that says nothing has none. A file
    /// version's description is not a node, so a file target never carries it.
    #[must_use]
    pub const fn with_pinned_description(mut self, description: Option<Key>) -> Self {
        self.pinned_description = description;

        self
    }

    /// The entry identity this position follows.
    #[must_use]
    pub const fn id(&self) -> Uuid {
        self.id
    }

    /// What the entry is: a file or a tree.
    #[must_use]
    pub const fn kind(&self) -> TargetKind {
        self.kind
    }

    /// Whether the version this position pins is a tree rather than a file.
    ///
    /// It is the question a caller that only cares where the content is asks, and it keeps the
    /// Layout's own kind out of the answer.
    #[must_use]
    pub const fn is_tree(&self) -> bool {
        matches!(self.kind, TargetKind::Tree)
    }

    /// Who holds it, when an account does.
    #[must_use]
    pub fn owner(&self) -> Option<&str> {
        self.owner.as_deref()
    }

    /// The version this position pins.
    #[must_use]
    pub const fn version(&self) -> Blake3Hash {
        self.version
    }

    /// What it says about itself.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// The chunking policy this position prefers.
    #[must_use]
    pub fn preference(&self) -> Option<&str> {
        self.preference.as_deref()
    }

    /// The content the version projects to.
    #[must_use]
    pub const fn projection(&self) -> &Key {
        &self.projection
    }

    /// The description object the pinned tree version names, when it pins a tree that has one.
    #[must_use]
    pub const fn pinned_description(&self) -> Option<&Key> {
        self.pinned_description.as_ref()
    }

    /// This record as the Layout data it holds, which is every field but the identity and the
    /// projection: a Layout entry is named by its path and says nothing about content keys.
    #[must_use]
    pub fn data(&self) -> MutableData {
        MutableData::new(self.owner.clone(), self.version, self.description.clone())
            .with_kind(self.kind)
            .with_preference(self.preference.clone())
    }
}

/// Writes a target kind as the word the structured output names it by.
// Serde hands a `serialize_with` function the field by reference whatever the field is, so the
// reference is what the signature must take rather than what this function would prefer.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature is serde's, which passes every field by reference"
)]
pub fn serialize_target_kind<S: serde::Serializer>(
    kind: &TargetKind,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match kind {
        TargetKind::File => "file",
        TargetKind::Tree => "tree",
    })
}

/// Writes a version the way every other key is written, `blake3:<hex>`.
///
/// The digest as thirty-two numbers would be unreadable on its own; read back it is the same key a
/// version sits under.
pub fn serialize_version<S: serde::Serializer>(
    version: &Blake3Hash,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    Key::new(*version).serialize(serializer)
}

/// Whether a file is executable.
///
/// It is the whole of what the format says about a file's permissions: group and other bits are not
/// part of the work, and time is not content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FileMode {
    /// An ordinary file.
    Regular = 0,
    /// A file whose owner may execute it.
    Executable = 1,
}

impl FileMode {
    /// The number this mode is written down by.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// The mode written down by `number`, if this build knows one.
    #[must_use]
    pub const fn from_id(number: u8) -> Option<Self> {
        match number {
            0 => Some(Self::Regular),
            1 => Some(Self::Executable),
            _ => None,
        }
    }
}

/// One path of a tree, and what it is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TreeEntry {
    /// The path, tree-root relative, `/` separated.
    path: String,
    /// What the path is.
    kind: EntryKind,
    /// Whether a file is executable. Only a file has one.
    mode: Option<FileMode>,
    /// The content a file stands for. Only a file has one.
    storage: Option<Key>,
    /// What a symbolic link points at. Only a link has one.
    target: Option<String>,
    /// The version this position pins. Only an entry has one.
    #[serde(flatten)]
    record: Option<EntryRecord>,
}

impl TreeEntry {
    /// A file at `path`, holding the content stored under `storage`.
    #[must_use]
    pub fn file(path: impl Into<String>, mode: FileMode, storage: Key) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::File,
            mode: Some(mode),
            storage: Some(storage),
            target: None,
            record: None,
        }
    }

    /// A directory at `path`, which may hold nothing.
    #[must_use]
    pub fn directory(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::Directory,
            mode: None,
            storage: None,
            target: None,
            record: None,
        }
    }

    /// A symbolic link at `path`, pointing at `target`.
    #[must_use]
    pub fn symlink(path: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::Symlink,
            mode: None,
            storage: None,
            target: Some(target.into()),
            record: None,
        }
    }

    /// A position at `path` pinning the version `record` names.
    #[must_use]
    pub fn entry(path: impl Into<String>, record: EntryRecord) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::Entry,
            mode: None,
            storage: None,
            target: None,
            record: Some(record),
        }
    }

    /// The path, tree-root relative.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// This entry at another path.
    #[must_use]
    pub fn rebased(&self, path: &str) -> Self {
        let mut entry = self.clone();
        path.clone_into(&mut entry.path);

        entry
    }

    /// What the path is.
    #[must_use]
    pub const fn kind(&self) -> EntryKind {
        self.kind
    }

    /// Whether a file is executable, when this is a file.
    #[must_use]
    pub const fn mode(&self) -> Option<FileMode> {
        self.mode
    }

    /// The content a file stands for, when this is a file.
    #[must_use]
    pub const fn storage(&self) -> Option<&Key> {
        self.storage.as_ref()
    }

    /// What a symbolic link points at, when this is a link.
    #[must_use]
    pub fn target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    /// The version this position pins, when this is an entry.
    #[must_use]
    pub const fn record(&self) -> Option<&EntryRecord> {
        self.record.as_ref()
    }

    /// The content this path stands for, when it stands for file content.
    ///
    /// A file stands for the content it holds; a position stands for the content it projects to when
    /// what it pins is a file. A directory, a link and a position pinning a tree stand for no file
    /// content, since what a position pinning a tree stands for is a node tree rather than content.
    #[must_use]
    pub fn content(&self) -> Option<&Key> {
        match self.kind {
            EntryKind::File => self.storage.as_ref(),
            EntryKind::Entry => self
                .record
                .as_ref()
                .filter(|record| !record.is_tree())
                .map(EntryRecord::projection),
            EntryKind::Directory | EntryKind::Symlink => None,
        }
    }
}

/// What a tree version holds.
///
/// The entries are canonical: ordered by path, every file's and every link's directories present as
/// directory entries, and no path named twice. A structure is a projection of the nodes a version is
/// made of, built through [`build`](Self::build), which makes it canonical, or read back through
/// [`TreeReader`](crate::TreeReader), which walks the nodes a version names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TreeStructure {
    /// The key of the description object, when the version has one.
    description: Option<Key>,
    /// The entries, ordered by path.
    entries: Vec<TreeEntry>,
}

impl TreeStructure {
    /// The structure of no entries at all.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            description: None,
            entries: Vec::new(),
        }
    }

    /// The structure `entries` make, with `description`, made canonical.
    ///
    /// Every path is normalized, every directory a file or link needs is added where it is not
    /// named, the entries are ordered by path, and a path named twice or a path with a file for a
    /// parent is refused.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Path`] for a path a tree may not name, [`TreeError::Duplicate`] for a
    /// path named twice, and [`TreeError::Conflict`] for a path whose parent is a file or a link.
    pub fn build(
        description: Option<Key>,
        entries: impl IntoIterator<Item = TreeEntry>,
    ) -> Result<Self, TreeError> {
        let mut map: BTreeMap<String, TreeEntry> = BTreeMap::new();

        for mut entry in entries {
            let path = normalize_path(&entry.path)?;
            path.clone_into(&mut entry.path);
            validate_entry(&entry)?;

            if map.contains_key(&path) {
                return Err(TreeError::Duplicate(path));
            }

            map.insert(path, entry);
        }

        // Every directory a file or a link names must be an entry of its own, so a structure that
        // was built from paths alone still says what it holds in full, empty directories included.
        let paths: Vec<String> = map.keys().cloned().collect();
        for path in &paths {
            let mut at = path.as_str();

            while let Some((parent, _)) = at.rsplit_once('/') {
                if parent.is_empty() {
                    break;
                }

                match map.get(parent) {
                    Some(entry) if entry.kind == EntryKind::Directory => {}
                    Some(_) => return Err(TreeError::Conflict(parent.to_owned())),
                    None => {
                        map.insert(parent.to_owned(), TreeEntry::directory(parent));
                    }
                }

                at = parent;
            }
        }

        Ok(Self {
            description,
            entries: map.into_values().collect(),
        })
    }

    /// The key of the description object, when the version has one.
    #[must_use]
    pub const fn description(&self) -> Option<&Key> {
        self.description.as_ref()
    }

    /// This structure with description as the key of its description object.
    ///
    /// A staged structure carries no description: the text is staged in the tree's own file and only
    /// becomes part of the version when it is committed. It is the commit that puts the key here.
    #[must_use]
    pub const fn with_description(mut self, description: Option<Key>) -> Self {
        self.description = description;

        self
    }

    /// The content keys this structure names, the description's first.
    ///
    /// A version's structure object names the keys its files hold and, when it has one, the key of
    /// its description. Transferring a tree's content is transferring these: what the structure
    /// itself is carried as is the version's storage key, and what the entries hold is this list.
    ///
    /// An entry that pins a file names its projection here, since that is the file's content. An
    /// entry that pins a tree does not: its projection is the root of another node tree, which is
    /// followed the way this structure's own nodes are, not carried as content.
    ///
    /// A content key repeated across entries is named once, at the first entry that names it.
    #[must_use]
    pub fn content_keys(&self) -> Vec<Key> {
        let mut keys: Vec<Key> = Vec::new();
        let mut named: HashSet<Key> = HashSet::new();
        if let Some(description) = &self.description {
            keys.push(*description);
            named.insert(*description);
        }

        for entry in &self.entries {
            if let Some(held) = entry.content()
                && named.insert(*held)
            {
                keys.push(*held);
            }
        }

        keys
    }

    /// The entries under `prefix`, with paths rebased on it.
    ///
    /// A conflict on a directory puts the other side beside the work as a directory of its own, and
    /// what is written into it is this: the entries the directory held, with their paths taken
    /// relative to it. The directory's own entry is not part of it; it is the directory itself.
    #[must_use]
    pub fn subtree(&self, prefix: &str) -> Self {
        let prefix = prefix.trim_end_matches('/');
        let mut entries: Vec<TreeEntry> = Vec::new();

        for entry in &self.entries {
            let Some(rest) = entry.path().strip_prefix(prefix) else {
                continue;
            };
            let Some(relative) = rest.strip_prefix('/') else {
                continue;
            };
            if relative.is_empty() {
                continue;
            }

            entries.push(entry.rebased(relative));
        }

        Self::build(None, entries).unwrap_or_else(|_| Self::empty())
    }

    /// The entries, ordered by path.
    #[must_use]
    pub fn entries(&self) -> &[TreeEntry] {
        &self.entries
    }

    /// How many entries the structure holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the structure holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry named `path`, if the structure holds one.
    #[must_use]
    pub fn entry(&self, path: &str) -> Option<&TreeEntry> {
        self.entries
            .binary_search_by(|entry| entry.path.as_str().cmp(path))
            .ok()
            .map(|at| &self.entries[at])
    }
}

/// The path `text` names, normalized, or a refusal.
fn normalize_path(text: &str) -> Result<String, TreeError> {
    // A tree path is relative to the tree's root. A leading separator is a path rooted somewhere
    // else on every platform, so it is not one a tree says.
    if text.starts_with('/') {
        return Err(TreeError::Path(text.to_owned()));
    }

    let mut parts: Vec<&str> = Vec::new();

    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(TreeError::Path(text.to_owned())),
            other => {
                // A backslash is a separator in a command word, never a name a tree may lay down
                // as one component: a file name holding one would become a phantom subdirectory.
                if other.contains('\\') {
                    return Err(TreeError::Path(text.to_owned()));
                }
                parts.push(other);
            }
        }
    }

    if parts.is_empty() {
        return Err(TreeError::Path(text.to_owned()));
    }

    let mut normalized = String::new();
    for (at, part) in parts.iter().enumerate() {
        // A data or control directory is not work, and a conflict copy is what a merge left behind.
        if *part == ".rola" || *part == ".rola-tree" {
            return Err(TreeError::Path(text.to_owned()));
        }
        if part.contains("~theirs") {
            return Err(TreeError::Path(text.to_owned()));
        }
        // A colon is a drive or a stream rather than a name in the path, and a name holding one is
        // not one this build can lay down on every platform it runs on.
        if part.contains(':') {
            return Err(TreeError::Path(text.to_owned()));
        }
        if at > 0 {
            normalized.push('/');
        }
        normalized.extend(part.nfc());
    }

    Ok(normalized)
}

/// Fails unless `entry` is what a kind of entry is made of.
fn validate_entry(entry: &TreeEntry) -> Result<(), TreeError> {
    match entry.kind {
        EntryKind::File => {
            if entry.storage.is_none() || entry.mode.is_none() || entry.target.is_some() {
                return Err(TreeError::Malformed);
            }
        }
        EntryKind::Directory => {
            if entry.storage.is_some() || entry.mode.is_some() || entry.target.is_some() {
                return Err(TreeError::Malformed);
            }
        }
        EntryKind::Symlink => {
            let target = entry.target.as_deref();
            if target.is_none_or(str::is_empty) || entry.storage.is_some() || entry.mode.is_some() {
                return Err(TreeError::Malformed);
            }
        }
        EntryKind::Entry => {
            let Some(record) = &entry.record else {
                return Err(TreeError::Malformed);
            };
            if entry.storage.is_some() || entry.mode.is_some() || entry.target.is_some() {
                return Err(TreeError::Malformed);
            }
            // A position pins a version, and the version it pins is what it projects to. The root
            // version names nothing, and no key at all is not content a position could stand for.
            if record.version() == [0; 32] || *record.projection().digest() == [0; 32] {
                return Err(TreeError::Malformed);
            }
            // A file version's description is not a node, so only a position pinning a tree carries
            // one: a file target holding one is a record this build does not write.
            if !record.is_tree() && record.pinned_description().is_some() {
                return Err(TreeError::Malformed);
            }
        }
    }

    // A record is an entry's own: a file, a directory or a link that carries one is a structure this
    // build did not write.
    if entry.kind != EntryKind::Entry && entry.record.is_some() {
        return Err(TreeError::Malformed);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use rorolala_layout::{EntryKind as TargetKind, MutableData};
    use rorolala_storage::Key;
    use std::collections::HashSet;
    use uuid::Uuid;

    use super::{EntryKind, EntryRecord, FileMode, TreeEntry, TreeStructure, validate_entry};
    use crate::TreeError;

    /// A key standing for content a test does not need.
    fn key(seed: u8) -> Key {
        Key::new([seed; 32])
    }

    /// The data a position of the Layout would carry, at `version` and described by `description`.
    fn data(version: u8, description: &str) -> MutableData {
        MutableData::new(
            Some("alice".to_owned()),
            [version; 32],
            description.to_owned(),
        )
    }

    /// An entry at `path` pinning `id` at the version its data names.
    fn entry(path: &str, id: u128, version: u8, target: TargetKind, projection: u8) -> TreeEntry {
        let record = EntryRecord::of(
            Uuid::from_u128(id),
            &data(version, "a scene").with_kind(target),
            key(projection),
        )
        .unwrap();

        TreeEntry::entry(path, record)
    }

    /// A structure with one of everything, a description included.
    fn full() -> TreeStructure {
        TreeStructure::build(
            Some(key(9)),
            [
                TreeEntry::file("textures/a.psd", FileMode::Regular, key(1)),
                TreeEntry::file("build.sh", FileMode::Executable, key(2)),
                TreeEntry::directory("renders"),
                TreeEntry::symlink("latest.psd", "textures/a.psd"),
                TreeEntry::directory("textures"),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_structure_holds_every_kind_of_entry_in_path_order() {
        let structure = full();

        assert_eq!(structure.description(), Some(&key(9)));

        let paths: Vec<&str> = structure.entries().iter().map(TreeEntry::path).collect();
        assert_eq!(
            paths,
            [
                "build.sh",
                "latest.psd",
                "renders",
                "textures",
                "textures/a.psd"
            ]
        );
    }

    #[test]
    fn the_directories_a_path_needs_are_entries_of_their_own() {
        let structure = TreeStructure::build(
            None,
            [TreeEntry::file("a/b/c.psd", FileMode::Regular, key(1))],
        )
        .unwrap();

        let paths: Vec<&str> = structure.entries().iter().map(TreeEntry::path).collect();
        assert_eq!(paths, ["a", "a/b", "a/b/c.psd"]);

        for path in ["a", "a/b"] {
            assert_eq!(
                structure.entry(path).map(TreeEntry::kind),
                Some(EntryKind::Directory)
            );
        }
    }

    #[test]
    fn the_same_files_make_the_same_structure_whatever_order_they_arrive_in() {
        let one = TreeStructure::build(
            None,
            [
                TreeEntry::file("b.psd", FileMode::Regular, key(1)),
                TreeEntry::file("a.psd", FileMode::Regular, key(2)),
            ],
        )
        .unwrap();
        let two = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(2)),
                TreeEntry::file("b.psd", FileMode::Regular, key(1)),
            ],
        )
        .unwrap();

        assert_eq!(one, two);
        let paths: Vec<&str> = one.entries().iter().map(TreeEntry::path).collect();
        assert_eq!(paths, ["a.psd", "b.psd"]);
    }

    #[test]
    fn an_empty_structure_is_a_structure() {
        let structure = TreeStructure::empty();

        assert!(structure.is_empty());
        assert_eq!(structure.len(), 0);
        assert_eq!(structure.entries(), []);
        assert_eq!(structure.description(), None);
    }

    #[test]
    fn a_path_a_tree_may_not_name_is_refused() {
        for path in [
            "",
            ".",
            "..",
            "a/../b",
            "/a",
            ".rola/x",
            "a/.rola-tree",
            "x~theirs.psd",
        ] {
            assert!(
                TreeStructure::build(None, [TreeEntry::directory(path)]).is_err(),
                "{path}"
            );
        }

        // A rules file is a path like any other, at the tree root or under a directory.
        assert!(TreeStructure::build(None, [TreeEntry::directory(".rolaignore")]).is_ok());
        assert!(
            TreeStructure::build(
                None,
                [
                    TreeEntry::directory("a"),
                    TreeEntry::directory("a/.rolaignore")
                ]
            )
            .is_ok()
        );
    }

    #[test]
    fn a_path_named_twice_is_refused() {
        let error =
            TreeStructure::build(None, [TreeEntry::directory("a"), TreeEntry::directory("a")])
                .unwrap_err();

        assert_eq!(error, TreeError::Duplicate("a".to_owned()));
    }

    #[test]
    fn a_path_under_a_file_is_refused() {
        let error = TreeStructure::build(
            None,
            [
                TreeEntry::file("a", FileMode::Regular, key(1)),
                TreeEntry::directory("a/b"),
            ],
        )
        .unwrap_err();

        assert_eq!(error, TreeError::Conflict("a".to_owned()));
    }

    #[test]
    fn an_entry_that_is_not_what_its_kind_is_made_of_is_refused() {
        for entry in [
            TreeEntry::file("a", FileMode::Regular, key(1)).with_storage(None),
            TreeEntry::directory("a").with_target(Some("b".to_owned())),
            TreeEntry::symlink("a", ""),
        ] {
            assert!(validate_entry(&entry).is_err(), "{entry:?}");
        }
    }

    impl TreeEntry {
        /// The same entry with a different storage, for a test that wants one entry to be wrong.
        fn with_storage(mut self, storage: Option<Key>) -> Self {
            self.storage = storage;

            self
        }

        /// The same entry with a different target, for a test that wants one entry to be wrong.
        fn with_target(mut self, target: Option<String>) -> Self {
            self.target = target;

            self
        }

        /// The same entry carrying `record`, for a test that wants one entry to be wrong.
        fn with_record(mut self, record: Option<EntryRecord>) -> Self {
            self.record = record;

            self
        }
    }

    /// The keys a structure names are its description and what its files hold, each once.
    #[test]
    fn content_keys_names_the_description_and_the_files() {
        let description = key(9);
        let structure = TreeStructure::build(
            Some(description),
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(1)),
                TreeEntry::file("b.psd", FileMode::Regular, key(2)),
                TreeEntry::directory("sub"),
            ],
        )
        .unwrap();

        let keys = structure.content_keys();

        assert_eq!(keys.len(), 3);
        assert!(keys.contains(&description));
        assert!(keys.contains(&key(1)));
        assert!(keys.contains(&key(2)));
    }

    /// The description is named first even when files hold the same content, and is not named again.
    #[test]
    fn the_description_is_named_first_without_repeating_it() {
        let description = key(9);
        let structure = TreeStructure::build(
            Some(description),
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(9)),
                TreeEntry::file("b.psd", FileMode::Regular, key(1)),
                TreeEntry::file("c.psd", FileMode::Regular, key(9)),
                TreeEntry::file("d.psd", FileMode::Regular, key(2)),
            ],
        )
        .unwrap();

        assert_eq!(structure.content_keys(), [description, key(1), key(2)]);
    }

    /// An entry pins a version rather than holding content, and the record is the whole of it.
    #[test]
    fn an_entry_holds_the_version_it_pins() {
        let structure =
            TreeStructure::build(None, [entry("scene.psd", 7, 3, TargetKind::File, 4)]).unwrap();

        let held = structure.entry("scene.psd").unwrap();

        assert_eq!(held.kind(), EntryKind::Entry);
        assert_eq!(held.mode(), None);
        assert_eq!(held.storage(), None);
        assert_eq!(held.target(), None);

        let record = held.record().unwrap();
        assert_eq!(record.id(), Uuid::from_u128(7));
        assert_eq!(record.kind(), TargetKind::File);
        assert_eq!(record.version(), [3; 32]);
        assert_eq!(record.owner(), Some("alice"));
        assert_eq!(record.description(), "a scene");
        assert_eq!(record.preference(), None);
        assert_eq!(record.projection(), &key(4));
        assert_eq!(record.data().version(), [3; 32]);
    }

    /// An entry is a leaf: a path below one is a conflict, as it is below a file.
    #[test]
    fn a_path_under_an_entry_is_refused() {
        let error = TreeStructure::build(
            None,
            [
                entry("scene.psd", 7, 3, TargetKind::File, 4),
                TreeEntry::directory("scene.psd/held"),
            ],
        )
        .unwrap_err();

        assert_eq!(error, TreeError::Conflict("scene.psd".to_owned()));
    }

    /// The root version names nothing, and no key at all is no content: a position pinning either
    /// is not a position.
    #[test]
    fn an_entry_pinning_no_version_or_no_content_is_refused() {
        let root = EntryRecord::of(Uuid::from_u128(1), &data(0, ""), key(1));
        assert_eq!(root, Err(TreeError::Malformed));

        let none = EntryRecord::of(Uuid::from_u128(1), &data(1, ""), Key::new([0; 32]));
        assert_eq!(none, Err(TreeError::Malformed));

        // A whole entry's own record is what it is made of, and a file's is a shape this build does
        // not write.
        let held = entry("scene.psd", 7, 3, TargetKind::File, 4);
        assert!(validate_entry(&held).is_ok());
        assert_eq!(
            validate_entry(&TreeEntry::directory("scene.psd").with_record(held.record().cloned())),
            Err(TreeError::Malformed)
        );
    }

    /// The same `Uuid` may be pinned twice, each position with its own version and record.
    #[test]
    fn one_uuid_may_be_pinned_at_more_than_one_path() {
        let structure = TreeStructure::build(
            None,
            [
                entry("a/scene.psd", 7, 3, TargetKind::File, 4),
                entry("b/scene.psd", 7, 5, TargetKind::File, 6),
            ],
        )
        .unwrap();

        assert_eq!(structure.len(), 4);
        assert_eq!(
            structure
                .entry("a/scene.psd")
                .unwrap()
                .record()
                .unwrap()
                .version(),
            [3; 32]
        );
        assert_eq!(
            structure
                .entry("b/scene.psd")
                .unwrap()
                .record()
                .unwrap()
                .version(),
            [5; 32]
        );
    }

    /// A position that pins a file names that file's content; one that pins a tree names a node
    /// tree, which is followed rather than carried.
    #[test]
    fn content_keys_names_what_an_entry_projects_to_a_file() {
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("plain.psd", FileMode::Regular, key(1)),
                entry("pinned.psd", 7, 3, TargetKind::File, 2),
                entry("inner", 8, 4, TargetKind::Tree, 3),
            ],
        )
        .unwrap();

        let keys = structure.content_keys();

        // The positions come in path order, and the one pinning a tree names no content.
        assert_eq!(keys, [key(2), key(1)]);
    }

    /// A large tree whose files and positions repeat content names each key once, in path order.
    #[test]
    fn content_keys_of_a_large_tree_with_repeated_content_are_unique_and_ordered() {
        const COUNT: u32 = 4_096;
        const DISTINCT: u8 = 64;

        let description = key(200);
        let mut entries: Vec<TreeEntry> = (0..COUNT)
            .map(|at| {
                let path = format!("file-{at:04}.psd");
                let seed = 1 + u8::try_from(at % u32::from(DISTINCT)).unwrap();
                if at % 5 == 0 {
                    entry(&path, u128::from(at), 1, TargetKind::File, seed)
                } else {
                    TreeEntry::file(path, FileMode::Regular, key(seed))
                }
            })
            .collect();
        entries.push(TreeEntry::directory("empty"));
        entries.push(TreeEntry::symlink("latest.psd", "file-0000.psd"));
        entries.push(TreeEntry::file("zzz.psd", FileMode::Regular, description));

        let structure = TreeStructure::build(Some(description), entries).unwrap();
        let keys = structure.content_keys();

        let mut expected = Vec::with_capacity(usize::from(DISTINCT) + 1);
        expected.push(description);
        expected.extend((1_u8..=DISTINCT).map(key));

        assert_eq!(keys, expected);
        assert_eq!(
            keys.iter().copied().collect::<HashSet<_>>().len(),
            keys.len(),
            "no content key repeats"
        );
        assert_eq!(structure.content_keys(), keys, "the order is stable");
    }

    /// The record is part of what a tree says, so any field of it changing makes another structure.
    #[test]
    fn a_record_is_what_makes_one_position_another() {
        let one = TreeStructure::build(None, [entry("a.psd", 7, 3, TargetKind::File, 4)]).unwrap();
        let other =
            TreeStructure::build(None, [entry("a.psd", 7, 5, TargetKind::File, 4)]).unwrap();

        assert_ne!(one, other);
    }

    /// The structured shape of an entry is flat: the path and the kind, then the record's fields.
    #[test]
    fn an_entry_serializes_with_its_record_beside_its_path() {
        let structure =
            TreeStructure::build(None, [entry("a.psd", 7, 3, TargetKind::Tree, 4)]).unwrap();

        let value = serde_json::to_value(structure.entry("a.psd").unwrap()).unwrap();

        assert_eq!(value["path"], "a.psd");
        assert_eq!(value["kind"], "entry");
        assert_eq!(value["uuid"], Uuid::from_u128(7).to_string());
        assert_eq!(value["target_kind"], "tree");
        assert_eq!(value["owner"], "alice");
        assert_eq!(value["description"], "a scene");
        assert_eq!(value["projection"], key(4).to_string());
        assert!(
            value["version"]
                .as_str()
                .is_some_and(|text| text.starts_with("blake3:"))
        );

        // A file says nothing about a record, since it has none.
        let plain =
            serde_json::to_value(TreeEntry::file("b.psd", FileMode::Regular, key(1))).unwrap();
        assert!(plain.get("uuid").is_none());
    }

    /// A subtree holds what a directory held, with the paths taken relative to it.
    #[test]
    fn a_subtree_is_what_a_directory_held() {
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(1)),
                TreeEntry::file("sub/b.psd", FileMode::Regular, key(2)),
            ],
        )
        .unwrap();

        let sub = structure.subtree("sub");

        assert!(sub.entry("a.psd").is_none());
        assert!(sub.entry("b.psd").is_some());
    }
}
