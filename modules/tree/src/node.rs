//! The nodes a tree version is made of: one directory each, holding local names.
//!
//! A node is what one directory of a tree is written down as. It holds the names directly under
//! that directory and, when it is the root, the key of the version's description. What a name leads
//! to is the entry's kind: a file's content key, another node's key, or a link's target. A tree is
//! therefore read one directory at a time, and a subtree is read without reading the rest.

use std::collections::BTreeMap;
use std::future::Future;

use rorolala_layout::{EntryKind as TargetKind, MutableData};
use rorolala_storage::Key;
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

use crate::TreeError;
use crate::structure::{EntryKind, EntryRecord, FileMode, TreeEntry, TreeStructure};

/// What a node object starts with, so one this build did not write is refused rather than misread.
const MAGIC: &[u8; 4] = b"RLTN";

/// The version of the node format this build writes.
///
/// A version this build does not know is refused by name rather than left to a decoder that would
/// read the entries of another shape as this one's.
const VERSION: u8 = 1;

/// The bit of the flags byte that says a description reference follows.
const HAS_DESCRIPTION: u8 = 1;

/// The bit of an entry's flags byte that says the holder's name follows.
const HAS_OWNER: u8 = 1;

/// The bit of an entry's flags byte that says a chunking preference follows.
const HAS_PREFERENCE: u8 = 2;

/// The bit of an entry's flags byte that says the pinned tree version's description key follows.
const HAS_PINNED_DESCRIPTION: u8 = 4;

/// The deepest chain of nodes a tree is read through.
///
/// A node names the next one, so a damaged store could name a chain without end. The bound is the
/// deepest path any filesystem this build lays a tree down on accepts, which is the depth a tree
/// written here can have; a chain longer than it is one this build did not write.
pub const MAX_DEPTH: usize = 1024;

/// What one local name of a node holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeEntryKind {
    /// A file, whose content is stored under a key.
    File {
        /// Whether the file is executable.
        mode: FileMode,
        /// The content the file stands for.
        storage: Key,
    },
    /// A directory, which is a node of its own.
    Directory {
        /// The key of the node the directory is.
        node: Key,
    },
    /// A symbolic link, whose target is written down rather than followed.
    Symlink {
        /// What the link points at.
        target: String,
    },
    /// A position pinning one version of one `Uuid`.
    Entry {
        /// What the position records about the version it pins.
        record: EntryRecord,
    },
}

/// One local name of a node, and what that name is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeEntry {
    /// The name, which is one path component rather than a path.
    name: String,
    /// What the name holds.
    kind: NodeEntryKind,
}

impl NodeEntry {
    /// A file named `name`, holding the content stored under `storage`.
    #[must_use]
    pub fn file(name: impl Into<String>, mode: FileMode, storage: Key) -> Self {
        Self {
            name: name.into(),
            kind: NodeEntryKind::File { mode, storage },
        }
    }

    /// A directory named `name`, which is the node stored under `node`.
    #[must_use]
    pub fn directory(name: impl Into<String>, node: Key) -> Self {
        Self {
            name: name.into(),
            kind: NodeEntryKind::Directory { node },
        }
    }

    /// A symbolic link named `name`, pointing at `target`.
    #[must_use]
    pub fn symlink(name: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: NodeEntryKind::Symlink {
                target: target.into(),
            },
        }
    }

    /// A position named `name`, pinning the version `record` names.
    #[must_use]
    pub fn entry(name: impl Into<String>, record: EntryRecord) -> Self {
        Self {
            name: name.into(),
            kind: NodeEntryKind::Entry { record },
        }
    }

    /// The name, which is one path component.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the name holds.
    #[must_use]
    pub const fn kind(&self) -> &NodeEntryKind {
        &self.kind
    }

    /// What the name is, as a flat projection names it.
    #[must_use]
    pub const fn entry_kind(&self) -> EntryKind {
        match self.kind {
            NodeEntryKind::File { .. } => EntryKind::File,
            NodeEntryKind::Directory { .. } => EntryKind::Directory,
            NodeEntryKind::Symlink { .. } => EntryKind::Symlink,
            NodeEntryKind::Entry { .. } => EntryKind::Entry,
        }
    }

    /// Whether a file is executable, when this is a file.
    #[must_use]
    pub const fn mode(&self) -> Option<FileMode> {
        match self.kind {
            NodeEntryKind::File { mode, .. } => Some(mode),
            NodeEntryKind::Directory { .. }
            | NodeEntryKind::Symlink { .. }
            | NodeEntryKind::Entry { .. } => None,
        }
    }

    /// The content a file stands for, when this is a file.
    #[must_use]
    pub const fn storage(&self) -> Option<&Key> {
        match &self.kind {
            NodeEntryKind::File { storage, .. } => Some(storage),
            NodeEntryKind::Directory { .. }
            | NodeEntryKind::Symlink { .. }
            | NodeEntryKind::Entry { .. } => None,
        }
    }

    /// The node a directory is, when this is a directory.
    #[must_use]
    pub const fn node(&self) -> Option<&Key> {
        match &self.kind {
            NodeEntryKind::Directory { node } => Some(node),
            NodeEntryKind::File { .. }
            | NodeEntryKind::Symlink { .. }
            | NodeEntryKind::Entry { .. } => None,
        }
    }

    /// What a symbolic link points at, when this is a link.
    #[must_use]
    pub fn target(&self) -> Option<&str> {
        match &self.kind {
            NodeEntryKind::Symlink { target } => Some(target),
            NodeEntryKind::File { .. }
            | NodeEntryKind::Directory { .. }
            | NodeEntryKind::Entry { .. } => None,
        }
    }

    /// What the position records, when this is an entry.
    #[must_use]
    pub const fn record(&self) -> Option<&EntryRecord> {
        match &self.kind {
            NodeEntryKind::Entry { record } => Some(record),
            NodeEntryKind::File { .. }
            | NodeEntryKind::Directory { .. }
            | NodeEntryKind::Symlink { .. } => None,
        }
    }

    /// This entry as the flat entry a projection names at `path`.
    fn flat(&self, path: &str) -> TreeEntry {
        match self.kind {
            NodeEntryKind::File { mode, storage } => TreeEntry::file(path, mode, storage),
            NodeEntryKind::Directory { .. } => TreeEntry::directory(path),
            NodeEntryKind::Symlink { ref target } => TreeEntry::symlink(path, target.clone()),
            NodeEntryKind::Entry { ref record } => TreeEntry::entry(path, record.clone()),
        }
    }
}

/// One directory of a tree: the names it holds, and the description when it is the root.
///
/// The names are canonical: one component each, normalized, and ordered by name with no name
/// twice. A node is made through [`new`](Self::new), which makes it canonical, or read back
/// through [`decode`](Self::decode), which refuses one that is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// The key of the description object, when this node is the root of a version.
    description: Option<Key>,
    /// The names directly under the directory, ordered by name.
    entries: Vec<NodeEntry>,
}

impl TreeNode {
    /// A node holding `entries`, with `description`.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Path`] for a name a tree may not hold, [`TreeError::Duplicate`] for a
    /// name given twice, and [`TreeError::Malformed`] for a link whose target is empty.
    pub fn new(
        description: Option<Key>,
        entries: impl IntoIterator<Item = NodeEntry>,
    ) -> Result<Self, TreeError> {
        let mut entries: Vec<NodeEntry> = entries.into_iter().collect();

        for entry in &entries {
            validate_name(&entry.name)?;
            if entry.target().is_some_and(str::is_empty) {
                return Err(TreeError::Malformed);
            }
        }

        entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        if let Some(pair) = entries.windows(2).find(|pair| pair[0].name == pair[1].name) {
            return Err(TreeError::Duplicate(pair[0].name.clone()));
        }

        Ok(Self {
            description,
            entries,
        })
    }

    /// A node holding nothing.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            description: None,
            entries: Vec::new(),
        }
    }

    /// The key of the description object, when this node is the root of a version.
    #[must_use]
    pub const fn description(&self) -> Option<&Key> {
        self.description.as_ref()
    }

    /// The names directly under the directory, ordered by name.
    #[must_use]
    pub fn entries(&self) -> &[NodeEntry] {
        &self.entries
    }

    /// How many names the node holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the node holds nothing.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry named `name`, if the node holds one.
    #[must_use]
    pub fn entry(&self, name: &str) -> Option<&NodeEntry> {
        self.entries
            .binary_search_by(|entry| entry.name.as_str().cmp(name))
            .ok()
            .map(|at| &self.entries[at])
    }

    /// The node written down, as [`decode`](Self::decode) reads it.
    ///
    /// The bytes are canonical because the node is: the same names make the same bytes and so the
    /// same [`key`](Self::key), whatever order they were given in.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);

        let flags = if self.description.is_some() {
            HAS_DESCRIPTION
        } else {
            0
        };
        bytes.push(flags);

        if let Some(description) = &self.description {
            bytes.extend_from_slice(description.digest());
        }

        let count = u64::try_from(self.entries.len()).unwrap_or(u64::MAX);
        bytes.extend_from_slice(&count.to_be_bytes());

        for entry in &self.entries {
            put_entry(&mut bytes, entry);
        }

        bytes
    }

    /// The key this node is stored under: the BLAKE3 hash of its bytes.
    #[must_use]
    pub fn key(&self) -> Key {
        Key::new(*blake3::hash(&self.encode()).as_bytes())
    }

    /// The node `bytes` hold, which [`encode`](Self::encode) is what made.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the bytes are not a node this build wrote, or are not
    /// canonical, and [`TreeError::Path`] for a name a tree may not hold.
    pub fn decode(bytes: &[u8]) -> Result<Self, TreeError> {
        let (node, rest) = take_node(bytes)?;
        if !rest.is_empty() {
            return Err(TreeError::Malformed);
        }

        Ok(node)
    }
}

/// Reads one node, answering it and the bytes after it.
fn take_node(bytes: &[u8]) -> Result<(TreeNode, &[u8]), TreeError> {
    let mut rest = bytes;

    let (magic, after) = rest
        .split_at_checked(MAGIC.len())
        .ok_or(TreeError::Malformed)?;
    if magic != MAGIC {
        return Err(TreeError::Malformed);
    }
    rest = after;

    let (&version, after) = rest.split_first().ok_or(TreeError::Malformed)?;
    if version != VERSION {
        return Err(TreeError::Malformed);
    }
    rest = after;

    let (&flags, after) = rest.split_first().ok_or(TreeError::Malformed)?;
    if flags & !HAS_DESCRIPTION != 0 {
        return Err(TreeError::Malformed);
    }
    rest = after;

    let description = if flags & HAS_DESCRIPTION != 0 {
        let (digest, after) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
        let digest: [u8; 32] = digest.try_into().map_err(|_| TreeError::Malformed)?;
        rest = after;

        Some(Key::new(digest))
    } else {
        None
    };

    let (count, after) = rest.split_at_checked(8).ok_or(TreeError::Malformed)?;
    let count = usize::try_from(u64::from_be_bytes(count.try_into().unwrap_or_default()))
        .map_err(|_| TreeError::Malformed)?;
    rest = after;

    let mut entries = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let (entry, after) = take_entry(rest)?;
        entries.push(entry);
        rest = after;
    }

    // A node read back must already be canonical. What `new` would reorder is a node this build
    // did not write, and reading it as canonical would make two byte strings one directory.
    let mut previous: Option<&str> = None;
    for entry in &entries {
        validate_name(&entry.name)?;
        if previous.is_some_and(|before| before >= entry.name.as_str()) {
            return Err(TreeError::Malformed);
        }
        previous = Some(&entry.name);
    }

    Ok((
        TreeNode {
            description,
            entries,
        },
        rest,
    ))
}

/// A whole tree as the nodes it is made of, held by key.
///
/// It is what a structure is turned into before it is written, and what a reader answers with
/// when every node is already at hand.
#[derive(Debug, Clone)]
pub struct TreeNodes {
    /// The key of the node the tree's root directory is.
    root: Key,
    /// Every node of the tree, by key.
    nodes: BTreeMap<Key, TreeNode>,
}

impl TreeNodes {
    /// The nodes `structure` is made of, with the root's description.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the structure names a path it cannot split, and
    /// [`TreeError::Path`], [`TreeError::Duplicate`] or [`TreeError::Conflict`] when the structure
    /// is not the canonical one a build makes.
    pub fn from_structure(structure: &TreeStructure) -> Result<Self, TreeError> {
        let mut top: BTreeMap<String, Built> = BTreeMap::new();

        for entry in structure.entries() {
            let mut parts = entry.path().split('/').peekable();
            let Some(mut name) = parts.next() else {
                return Err(TreeError::Malformed);
            };

            // A path is split into the local names it names, so what a node holds is the name a
            // directory of the tree shows rather than the whole path below the root.
            let mut here = &mut top;
            while parts.peek().is_some() {
                here = child_map(here, name)?;
                name = parts.next().ok_or(TreeError::Malformed)?;
            }

            insert_built(here, entry, name)?;
        }

        let mut nodes = BTreeMap::new();
        let root = build_node(&top, structure.description().copied(), &mut nodes, 0)?;

        Ok(Self { root, nodes })
    }

    /// The key of the node the tree's root directory is.
    #[must_use]
    pub const fn root(&self) -> Key {
        self.root
    }

    /// The node stored under `key`, when the tree holds one.
    #[must_use]
    pub fn node(&self, key: &Key) -> Option<&TreeNode> {
        self.nodes.get(key)
    }

    /// Every node of the tree, children before the root, as the bytes each is written by.
    ///
    /// The root is the key a version names, so writing it last leaves a store that holds a node
    /// only once every node it leads to is there.
    #[must_use]
    pub fn encoded(&self) -> Vec<(Key, Vec<u8>)> {
        let mut written = Vec::with_capacity(self.nodes.len());

        for (key, node) in &self.nodes {
            if *key != self.root {
                written.push((*key, node.encode()));
            }
        }
        if let Some(root) = self.nodes.get(&self.root) {
            written.push((self.root, root.encode()));
        }

        written
    }

    /// Every node of the tree as one run of bytes, children first and the root last.
    ///
    /// It is what a staging area keeps: one file holds the whole of a tree, and a reader knows the
    /// root is the last node the run writes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();

        for (_, node) in self.encoded() {
            bytes.extend_from_slice(&node);
        }

        bytes
    }

    /// The tree `bytes` hold, which [`encode`](Self::encode) is what made.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the bytes are not a run of nodes this build wrote, when
    /// the run is empty, and when a node names a child the run does not hold.
    pub fn decode(bytes: &[u8]) -> Result<Self, TreeError> {
        let mut rest = bytes;
        let mut nodes = BTreeMap::new();
        let mut root = None;

        while !rest.is_empty() {
            let (node, after) = take_node(rest)?;
            let key = node.key();

            // A node appears once in a run: a second copy of one key would be the same bytes under
            // the same name, and which of them the run meant is not something a reader can say.
            if nodes.insert(key, node).is_some() {
                return Err(TreeError::Malformed);
            }

            root = Some(key);
            rest = after;
        }

        let tree = Self {
            root: root.ok_or(TreeError::Malformed)?,
            nodes,
        };

        // Every node a node names must be in the run, or what was written is not one tree.
        for node in tree.nodes.values() {
            for entry in node.entries() {
                if let Some(child) = entry.node()
                    && !tree.nodes.contains_key(child)
                {
                    return Err(TreeError::Malformed);
                }
            }
        }

        Ok(tree)
    }

    /// The structure the nodes are a tree of.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when a node names another this tree does not hold, when a
    /// chain is deeper than [`MAX_DEPTH`], and what [`TreeStructure::build`] returns for the paths
    /// the nodes name.
    pub fn structure(&self) -> Result<TreeStructure, TreeError> {
        let mut entries = Vec::new();
        let mut stack: Vec<(Key, String, usize)> = vec![(self.root, String::new(), 0)];
        let mut description = None;

        while let Some((key, prefix, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(TreeError::Malformed);
            }

            let node = self.node(&key).ok_or(TreeError::Malformed)?;
            if depth == 0 {
                description = node.description;
            }

            push_entries(node, &prefix, depth, &mut entries, &mut stack)?;
        }

        TreeStructure::build(description, entries)
    }
}

/// One name of a tree as it is built into nodes, before its node has a key.
enum Built {
    /// A file, holding its mode and content key.
    File {
        /// Whether the file is executable.
        mode: FileMode,
        /// The content the file stands for.
        storage: Key,
    },
    /// A symbolic link, holding its target.
    Symlink {
        /// What the link points at.
        target: String,
    },
    /// A position, holding the record of the version it pins.
    Entry {
        /// What the position records.
        record: EntryRecord,
    },
    /// A directory, holding the names under it.
    Directory(BTreeMap<String, Self>),
}

/// What a structure is read from, one node at a time.
///
/// A tree's nodes live in a store rather than in the reader, and this is the one thing a reader
/// asks of it. The tree crate's own [`TreeNodes`] answer from memory; the storage crate answers
/// from the store the nodes were written into.
pub trait NodeSource: Sync {
    /// The node stored under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Store`] when the node cannot be read, and [`TreeError::Malformed`]
    /// when what is stored is not a node this build writes.
    fn node(&self, key: &Key) -> impl Future<Output = Result<TreeNode, TreeError>> + Send;
}

impl NodeSource for TreeNodes {
    fn node(&self, key: &Key) -> impl Future<Output = Result<TreeNode, TreeError>> + Send {
        std::future::ready(self.nodes.get(key).cloned().ok_or(TreeError::Malformed))
    }
}

impl NodeSource for rorolala_storage::StorageSet {
    // The trait names the future `Send` so that a reader may be read from another thread, and an
    // `async fn` cannot restate that bound on the future it writes.
    #[allow(clippy::manual_async_fn)]
    fn node(&self, key: &Key) -> impl Future<Output = Result<TreeNode, TreeError>> + Send {
        async move {
            let bytes = self
                .read_tree(key)
                .await
                .map_err(|error| TreeError::Store(error.to_string()))?;

            TreeNode::decode(&bytes)
        }
    }
}

impl NodeSource for rorolala_storage::RorolalaStorage {
    #[allow(clippy::manual_async_fn)]
    fn node(&self, key: &Key) -> impl Future<Output = Result<TreeNode, TreeError>> + Send {
        async move {
            let bytes = self
                .read_tree(key)
                .await
                .map_err(|error| TreeError::Store(error.to_string()))?;

            TreeNode::decode(&bytes)
        }
    }
}

/// A tree read from a node source, one directory at a time.
///
/// It is how a caller with a root key reaches one path, one directory or the whole tree: only the
/// nodes a request needs are read, so a subtree costs the path to it rather than the whole tree.
pub struct TreeReader<'a, S: NodeSource> {
    /// Where the nodes are read from.
    source: &'a S,
    /// The key of the node the tree's root directory is.
    root: Key,
}

impl<'a, S: NodeSource> TreeReader<'a, S> {
    /// A reader of the tree whose root node is `root`, reading its nodes through `source`.
    pub const fn new(source: &'a S, root: Key) -> Self {
        Self { source, root }
    }

    /// The key of the node the tree's root directory is.
    #[must_use]
    pub const fn root(&self) -> Key {
        self.root
    }

    /// The entry the tree holds at `path`, when it holds one.
    ///
    /// Only the nodes on the way to `path` are read: a path names its directories one by one, and
    /// the node of each is what says where the next one is.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Path`] for a path a tree may not name, [`TreeError::Malformed`] for a
    /// chain deeper than [`MAX_DEPTH`], and what the source returns for a node it cannot read.
    pub async fn entry(&self, path: &str) -> Result<Option<TreeEntry>, TreeError> {
        let parts = components(path)?;
        if parts.is_empty() {
            return Ok(None);
        }
        if parts.len() > MAX_DEPTH {
            return Err(TreeError::Malformed);
        }

        let mut key = self.root;
        for (at, part) in parts.iter().enumerate() {
            let node = self.source.node(&key).await?;
            let Some(entry) = node.entry(part) else {
                return Ok(None);
            };

            if at + 1 == parts.len() {
                return Ok(Some(entry.flat(&parts[..=at].join("/"))));
            }

            match entry.kind() {
                NodeEntryKind::Directory { node } => key = *node,
                NodeEntryKind::File { .. }
                | NodeEntryKind::Symlink { .. }
                | NodeEntryKind::Entry { .. } => return Ok(None),
            }
        }

        Ok(None)
    }

    /// Every key of the tree's nodes, the root first.
    ///
    /// A node names the nodes below it, so this is the whole of what a tree is kept as: what a
    /// transfer carries, and what a collecting run marks before it marks the content. A position
    /// pinning a tree projects to a node tree of its own, which is walked the way this tree's own
    /// directories are: the pin names those nodes as surely as a directory names its own.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] for a chain deeper than [`MAX_DEPTH`], and what the source
    /// returns for a node it cannot read.
    pub async fn node_keys(&self) -> Result<Vec<Key>, TreeError> {
        let mut keys = Vec::new();
        let mut stack = vec![(self.root, 0_usize)];
        let mut seen = std::collections::BTreeSet::new();

        while let Some((key, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(TreeError::Malformed);
            }
            if !seen.insert(key) {
                continue;
            }
            keys.push(key);

            let node = self.source.node(&key).await?;
            for entry in node.entries() {
                match entry.kind() {
                    NodeEntryKind::Directory { node } => stack.push((*node, depth + 1)),
                    NodeEntryKind::Entry { record } if record.is_tree() => {
                        stack.push((*record.projection(), depth + 1));
                    }
                    NodeEntryKind::File { .. }
                    | NodeEntryKind::Symlink { .. }
                    | NodeEntryKind::Entry { .. } => {}
                }
            }
        }

        Ok(keys)
    }

    /// The whole tree as the structure it is a projection of.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] for a chain deeper than [`MAX_DEPTH`], and what the source
    /// returns for a node it cannot read.
    pub async fn structure(&self) -> Result<TreeStructure, TreeError> {
        let root = self.source.node(&self.root).await?;
        let description = root.description;
        let mut entries = Vec::new();
        let mut stack = Vec::new();

        push_entries(&root, "", 0, &mut entries, &mut stack)?;

        while let Some((key, prefix, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(TreeError::Malformed);
            }

            let node = self.source.node(&key).await?;
            push_entries(&node, &prefix, depth, &mut entries, &mut stack)?;
        }

        TreeStructure::build(description, entries)
    }

    /// The entries under `prefix`, with their paths rebased on it, as [`TreeStructure::subtree`].
    ///
    /// A prefix that names nothing, or names a file or a link, holds no subtree and answers empty.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Path`] for a path a tree may not name, [`TreeError::Malformed`] for a
    /// chain deeper than [`MAX_DEPTH`], and what the source returns for a node it cannot read.
    pub async fn subtree(&self, prefix: &str) -> Result<TreeStructure, TreeError> {
        let parts = components(prefix)?;
        if parts.len() > MAX_DEPTH {
            return Err(TreeError::Malformed);
        }

        let mut key = self.root;
        for part in &parts {
            let node = self.source.node(&key).await?;
            let Some(entry) = node.entry(part) else {
                return Ok(TreeStructure::empty());
            };

            match entry.kind() {
                NodeEntryKind::Directory { node } => key = *node,
                NodeEntryKind::File { .. }
                | NodeEntryKind::Symlink { .. }
                | NodeEntryKind::Entry { .. } => {
                    return Ok(TreeStructure::empty());
                }
            }
        }

        let root = self.source.node(&key).await?;
        let mut entries = Vec::new();
        let mut stack = Vec::new();

        push_entries(&root, "", 0, &mut entries, &mut stack)?;

        while let Some((node, directory, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(TreeError::Malformed);
            }

            let held = self.source.node(&node).await?;
            push_entries(&held, &directory, depth, &mut entries, &mut stack)?;
        }

        TreeStructure::build(None, entries)
    }
}

/// Adds the entries of `node` to `entries`, and the nodes its directories name to `stack`.
fn push_entries(
    node: &TreeNode,
    prefix: &str,
    depth: usize,
    entries: &mut Vec<TreeEntry>,
    stack: &mut Vec<(Key, String, usize)>,
) -> Result<(), TreeError> {
    for entry in &node.entries {
        let at = if prefix.is_empty() {
            entry.name.clone()
        } else {
            format!("{prefix}/{}", entry.name)
        };

        match &entry.kind {
            NodeEntryKind::File { mode, storage } => {
                entries.push(TreeEntry::file(at, *mode, *storage));
            }
            NodeEntryKind::Symlink { target } => {
                entries.push(TreeEntry::symlink(at, target.clone()));
            }
            NodeEntryKind::Entry { record } => {
                entries.push(TreeEntry::entry(at, record.clone()));
            }
            NodeEntryKind::Directory { node } => {
                if depth + 1 > MAX_DEPTH {
                    return Err(TreeError::Malformed);
                }

                entries.push(TreeEntry::directory(at.clone()));
                stack.push((*node, at, depth + 1));
            }
        }
    }

    Ok(())
}

/// The local names `path` names, normalized, or a refusal.
fn components(path: &str) -> Result<Vec<String>, TreeError> {
    if path.starts_with(['/', '\\']) {
        return Err(TreeError::Path(path.to_owned()));
    }

    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(TreeError::Path(path.to_owned())),
            other => parts.push(other.nfc().collect()),
        }
    }

    Ok(parts)
}

/// The directory map under `name`, made where it is not there yet.
fn child_map<'a>(
    map: &'a mut BTreeMap<String, Built>,
    name: &str,
) -> Result<&'a mut BTreeMap<String, Built>, TreeError> {
    match map
        .entry(name.to_owned())
        .or_insert_with(|| Built::Directory(BTreeMap::new()))
    {
        Built::Directory(children) => Ok(children),
        Built::File { .. } | Built::Symlink { .. } | Built::Entry { .. } => {
            Err(TreeError::Conflict(name.to_owned()))
        }
    }
}

/// Puts `entry` under `name` in `map`, refusing a name the structure already holds.
fn insert_built(
    map: &mut BTreeMap<String, Built>,
    entry: &TreeEntry,
    name: &str,
) -> Result<(), TreeError> {
    let built = match entry.kind() {
        EntryKind::File => Built::File {
            mode: entry.mode().ok_or(TreeError::Malformed)?,
            storage: *entry.storage().ok_or(TreeError::Malformed)?,
        },
        EntryKind::Directory => {
            match map
                .entry(name.to_owned())
                .or_insert_with(|| Built::Directory(BTreeMap::new()))
            {
                Built::Directory(_) => return Ok(()),
                Built::File { .. } | Built::Symlink { .. } | Built::Entry { .. } => {
                    return Err(TreeError::Conflict(entry.path().to_owned()));
                }
            }
        }
        EntryKind::Symlink => Built::Symlink {
            target: entry.target().ok_or(TreeError::Malformed)?.to_owned(),
        },
        EntryKind::Entry => Built::Entry {
            record: entry.record().cloned().ok_or(TreeError::Malformed)?,
        },
    };

    if map.insert(name.to_owned(), built).is_some() {
        return Err(TreeError::Duplicate(entry.path().to_owned()));
    }

    Ok(())
}

/// Writes the node `children` make, and every node under it, answering the node's key.
fn build_node(
    children: &BTreeMap<String, Built>,
    description: Option<Key>,
    nodes: &mut BTreeMap<Key, TreeNode>,
    depth: usize,
) -> Result<Key, TreeError> {
    if depth > MAX_DEPTH {
        return Err(TreeError::Malformed);
    }

    let mut entries = Vec::with_capacity(children.len());
    for (name, built) in children {
        let kind = match built {
            Built::File { mode, storage } => NodeEntryKind::File {
                mode: *mode,
                storage: *storage,
            },
            Built::Symlink { target } => NodeEntryKind::Symlink {
                target: target.clone(),
            },
            Built::Entry { record } => NodeEntryKind::Entry {
                record: record.clone(),
            },
            Built::Directory(children) => NodeEntryKind::Directory {
                node: build_node(children, None, nodes, depth + 1)?,
            },
        };
        entries.push(NodeEntry {
            name: name.clone(),
            kind,
        });
    }

    let node = TreeNode {
        description,
        entries,
    };
    let key = node.key();

    // Two directories holding the same names are the same node, and one key names one node: what
    // is already here is the very same bytes, so the second is not kept.
    nodes.entry(key).or_insert(node);

    Ok(key)
}

/// Fails unless `name` is what a name of a node may be.
fn validate_name(name: &str) -> Result<(), TreeError> {
    let refused = name.is_empty()
        || name == "."
        || name == ".."
        || name == ".rola"
        || name == ".rola-tree"
        || name.contains(['/', '\\', ':'])
        || name.contains("~theirs")
        // A name is stored as it is read back, so one that would normalize to another is not the
        // name this build writes: two byte strings would name one entry.
        || name.nfc().ne(name.chars());

    if refused {
        return Err(TreeError::Path(name.to_owned()));
    }

    Ok(())
}

/// Writes `entry` as a node writes one.
fn put_entry(out: &mut Vec<u8>, entry: &NodeEntry) {
    out.push(entry.entry_kind().id());
    put_text(out, &entry.name);

    match &entry.kind {
        NodeEntryKind::File { mode, storage } => {
            out.push(mode.id());
            out.extend_from_slice(storage.digest());
        }
        NodeEntryKind::Directory { node } => out.extend_from_slice(node.digest()),
        NodeEntryKind::Symlink { target } => put_text(out, target),
        NodeEntryKind::Entry { record } => put_record(out, record),
    }
}

/// Writes what a position records: the version it pins, the content it projects to, and what it says
/// about itself.
///
/// The target kind is the Layout's number rather than this crate's, because what a position holds is
/// a Layout entry's kind: a file's content or a tree's structure. The flags say which of the two
/// optional texts follow, so a position nothing holds is the same bytes whatever the holder left
/// behind.
fn put_record(out: &mut Vec<u8>, record: &EntryRecord) {
    out.push(record.kind().id());

    let mut flags = 0;
    if record.owner().is_some() {
        flags |= HAS_OWNER;
    }
    if record.preference().is_some() {
        flags |= HAS_PREFERENCE;
    }
    if record.pinned_description().is_some() {
        flags |= HAS_PINNED_DESCRIPTION;
    }
    out.push(flags);

    out.extend_from_slice(record.id().as_bytes());
    out.extend_from_slice(&record.version());
    out.extend_from_slice(record.projection().digest());
    if let Some(description) = record.pinned_description() {
        out.extend_from_slice(description.digest());
    }

    if let Some(owner) = record.owner() {
        put_text(out, owner);
    }
    put_text(out, record.description());
    if let Some(preference) = record.preference() {
        put_text(out, preference);
    }
}

/// Writes a string: how long it is, then its UTF-8 bytes.
fn put_text(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_be_bytes());

    let keep = bytes.len().min(usize::try_from(length).unwrap_or(0));
    out.extend_from_slice(&bytes[..keep]);
}

/// Reads one entry.
fn take_entry(bytes: &[u8]) -> Result<(NodeEntry, &[u8]), TreeError> {
    let (&kind, rest) = bytes.split_first().ok_or(TreeError::Malformed)?;
    let kind = EntryKind::from_id(kind).ok_or(TreeError::Malformed)?;

    let (name, rest) = take_text(rest)?;
    let (entry, rest) = match kind {
        EntryKind::File => {
            let (&mode, rest) = rest.split_first().ok_or(TreeError::Malformed)?;
            let mode = FileMode::from_id(mode).ok_or(TreeError::Malformed)?;
            let (storage, rest) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
            let storage: [u8; 32] = storage.try_into().map_err(|_| TreeError::Malformed)?;

            (
                NodeEntry {
                    name,
                    kind: NodeEntryKind::File {
                        mode,
                        storage: Key::new(storage),
                    },
                },
                rest,
            )
        }
        EntryKind::Directory => {
            let (node, rest) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
            let node: [u8; 32] = node.try_into().map_err(|_| TreeError::Malformed)?;

            (
                NodeEntry {
                    name,
                    kind: NodeEntryKind::Directory {
                        node: Key::new(node),
                    },
                },
                rest,
            )
        }
        EntryKind::Symlink => {
            let (target, rest) = take_text(rest)?;

            (
                NodeEntry {
                    name,
                    kind: NodeEntryKind::Symlink { target },
                },
                rest,
            )
        }
        EntryKind::Entry => {
            let (record, rest) = take_record(rest)?;

            (
                NodeEntry {
                    name,
                    kind: NodeEntryKind::Entry { record },
                },
                rest,
            )
        }
    };

    Ok((entry, rest))
}

/// Reads what a position records, as [`put_record`] wrote it.
///
/// Every refusal here is a position this build did not write: a target kind this build does not know
/// names content it cannot read, a flag outside the two it writes says bytes follow that it did not
/// put there, and a root version or no key at all is no content a position could stand for.
fn take_record(bytes: &[u8]) -> Result<(EntryRecord, &[u8]), TreeError> {
    let (&target, rest) = bytes.split_first().ok_or(TreeError::Malformed)?;
    let target = TargetKind::from_id(target).ok_or(TreeError::Malformed)?;

    let (&flags, rest) = rest.split_first().ok_or(TreeError::Malformed)?;
    if flags & !(HAS_OWNER | HAS_PREFERENCE | HAS_PINNED_DESCRIPTION) != 0 {
        return Err(TreeError::Malformed);
    }

    let (id, rest) = rest.split_at_checked(16).ok_or(TreeError::Malformed)?;
    let id: [u8; 16] = id.try_into().map_err(|_| TreeError::Malformed)?;

    let (version, rest) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
    let version: [u8; 32] = version.try_into().map_err(|_| TreeError::Malformed)?;

    let (projection, rest) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
    let projection: [u8; 32] = projection.try_into().map_err(|_| TreeError::Malformed)?;

    let (pinned_description, rest) = if flags & HAS_PINNED_DESCRIPTION != 0 {
        let (description, rest) = rest.split_at_checked(32).ok_or(TreeError::Malformed)?;
        let description: [u8; 32] = description.try_into().map_err(|_| TreeError::Malformed)?;

        (Some(Key::new(description)), rest)
    } else {
        (None, rest)
    };

    let (owner, rest) = if flags & HAS_OWNER != 0 {
        let (owner, rest) = take_text(rest)?;

        (Some(owner), rest)
    } else {
        (None, rest)
    };

    let (description, rest) = take_text(rest)?;

    let (preference, rest) = if flags & HAS_PREFERENCE != 0 {
        let (preference, rest) = take_text(rest)?;

        (Some(preference), rest)
    } else {
        (None, rest)
    };

    // A file version's description is not a node, so a file target carrying one is a record this
    // build did not write.
    if matches!(target, TargetKind::File) && pinned_description.is_some() {
        return Err(TreeError::Malformed);
    }

    let data = MutableData::new(owner, version, description).with_kind(target);
    let data = data.with_preference(preference);

    let record = EntryRecord::of(Uuid::from_bytes(id), &data, Key::new(projection))?
        .with_pinned_description(pinned_description);

    Ok((record, rest))
}

/// Reads a length and the UTF-8 bytes after it.
fn take_text(bytes: &[u8]) -> Result<(String, &[u8]), TreeError> {
    let (head, rest) = bytes.split_at_checked(4).ok_or(TreeError::Malformed)?;
    let length = usize::try_from(u32::from_be_bytes(head.try_into().unwrap_or_default()))
        .map_err(|_| TreeError::Malformed)?;

    let (text, rest) = rest.split_at_checked(length).ok_or(TreeError::Malformed)?;
    let text = std::str::from_utf8(text)
        .map_err(|_| TreeError::Malformed)?
        .to_owned();

    Ok((text, rest))
}

#[cfg(test)]
mod tests {
    use rorolala_layout::EntryKind as TargetKind;
    use rorolala_layout::MutableData;
    use rorolala_storage::Key;
    use uuid::Uuid;

    // The flags a position may set, and one more than any of them, which nothing this build writes.
    use super::{HAS_OWNER, HAS_PINNED_DESCRIPTION};

    use super::{NodeEntry, TreeNode, TreeNodes, TreeReader};
    use crate::TreeError;
    use crate::structure::{EntryRecord, FileMode, TreeEntry, TreeStructure};

    /// A key of one repeated byte, so a test names the node it means.
    fn key(seed: u8) -> Key {
        Key::new([seed; 32])
    }

    /// A structure holding one file at every kind of path.
    fn structure() -> TreeStructure {
        TreeStructure::build(
            Some(key(9)),
            [
                TreeEntry::file("a.psd", FileMode::Regular, key(1)),
                TreeEntry::directory("art"),
                TreeEntry::file("art/b.psd", FileMode::Executable, key(2)),
                TreeEntry::directory("art/deep"),
                TreeEntry::file("art/deep/c.psd", FileMode::Regular, key(3)),
                TreeEntry::symlink("latest", "a.psd"),
                TreeEntry::entry("pinned.psd", record(7, TargetKind::File, 4, 5)),
            ],
        )
        .unwrap()
    }

    /// What a position records, as the Layout data of `id` at the version `version` says.
    fn record(id: u128, target: TargetKind, version: u8, projection: u8) -> EntryRecord {
        let data = MutableData::new(
            Some("alice".to_owned()),
            [version; 32],
            "a scene".to_owned(),
        )
        .with_kind(target)
        .with_preference(Some("maya-binary".to_owned()));

        EntryRecord::of(Uuid::from_u128(id), &data, key(projection)).unwrap()
    }

    /// A position pinning a tree version that says something, which the work cannot reproduce.
    fn tree_record() -> EntryRecord {
        record(8, TargetKind::Tree, 6, 7).with_pinned_description(Some(key(5)))
    }

    /// A node holding one file.
    fn node() -> TreeNode {
        TreeNode::new(None, [NodeEntry::file("a.psd", FileMode::Regular, key(1))]).unwrap()
    }

    #[test]
    fn a_node_round_trips_with_every_kind_of_entry() {
        let node = TreeNode::new(
            Some(key(4)),
            [
                NodeEntry::file("a.psd", FileMode::Executable, key(1)),
                NodeEntry::directory("art", key(2)),
                NodeEntry::symlink("latest", "a.psd"),
                NodeEntry::entry("pinned.psd", record(7, TargetKind::File, 4, 5)),
                NodeEntry::entry("inner", tree_record()),
            ],
        )
        .unwrap();

        assert_eq!(TreeNode::decode(&node.encode()).unwrap(), node);
        assert_eq!(node.description(), Some(&key(4)));
        assert_eq!(node.len(), 5);
        assert_eq!(node.entry("art").unwrap().node(), Some(&key(2)));
        assert_eq!(node.entry("latest").unwrap().target(), Some("a.psd"));
        assert_eq!(
            node.entry("a.psd").unwrap().mode(),
            Some(FileMode::Executable)
        );
        assert_eq!(
            node.entry("pinned.psd").unwrap().record(),
            Some(&record(7, TargetKind::File, 4, 5))
        );
        assert_eq!(node.entry("inner").unwrap().record(), Some(&tree_record()));
        assert_eq!(
            node.entry("pinned.psd").unwrap().entry_kind(),
            crate::structure::EntryKind::Entry
        );
        assert_eq!(node.entry("pinned.psd").unwrap().mode(), None);
        assert_eq!(node.entry("pinned.psd").unwrap().node(), None);
        assert_eq!(node.entry("pinned.psd").unwrap().target(), None);
    }

    /// A position nothing holds and one whose holder prefers nothing are both positions, and each is
    /// written without the optional text it does not have.
    #[test]
    fn a_position_without_a_holder_or_a_preference_round_trips() {
        let bare = EntryRecord::of(
            Uuid::from_u128(9),
            &MutableData::new(None, [2; 32], String::new()).with_kind(TargetKind::Tree),
            key(3),
        )
        .unwrap();
        let node = TreeNode::new(None, [NodeEntry::entry("inner", bare.clone())]).unwrap();

        let bytes = node.encode();
        let read = TreeNode::decode(&bytes).unwrap();

        assert_eq!(read.entry("inner").unwrap().record(), Some(&bare));
        assert_eq!(read.entry("inner").unwrap().record().unwrap().owner(), None);
        assert_eq!(
            read.entry("inner").unwrap().record().unwrap().preference(),
            None
        );
    }

    /// A position is written by this build only: what it does not write is refused, not guessed at.
    #[test]
    fn a_position_this_build_did_not_write_is_refused() {
        let encoded = |target: u8, flags: u8, version: u8, projection: u8, pinned: Option<u8>| {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(b"RLTN");
            bytes.push(1);
            bytes.push(0);
            bytes.extend_from_slice(&1_u64.to_be_bytes());
            bytes.push(4);
            bytes.extend_from_slice(&4_u32.to_be_bytes());
            bytes.extend_from_slice(b"held");
            bytes.push(target);
            bytes.push(flags);
            bytes.extend_from_slice(&[7; 16]);
            bytes.extend_from_slice(&[version; 32]);
            bytes.extend_from_slice(&[projection; 32]);
            if let Some(pinned) = pinned {
                bytes.extend_from_slice(&[pinned; 32]);
            }
            bytes.extend_from_slice(&0_u32.to_be_bytes());

            bytes
        };

        // A target kind outside the two the Layout has names content this build cannot read.
        assert_eq!(
            TreeNode::decode(&encoded(2, 0, 1, 1, None)),
            Err(TreeError::Malformed)
        );
        // A flag outside the three it writes says bytes follow that it did not put there.
        assert_eq!(
            TreeNode::decode(&encoded(0, 8, 1, 1, None)),
            Err(TreeError::Malformed)
        );
        // The root version names no content, and no key at all is no content either.
        assert_eq!(
            TreeNode::decode(&encoded(0, 0, 0, 1, None)),
            Err(TreeError::Malformed)
        );
        assert_eq!(
            TreeNode::decode(&encoded(0, 0, 1, 0, None)),
            Err(TreeError::Malformed)
        );
        // A file version's description is not a node, so a file target carrying one is not a record
        // this build wrote.
        assert_eq!(
            TreeNode::decode(&encoded(
                0,
                HAS_OWNER | HAS_PINNED_DESCRIPTION,
                1,
                1,
                Some(2)
            )),
            Err(TreeError::Malformed)
        );
        // The shape it does write is read back, with and without the description a tree names.
        assert!(TreeNode::decode(&encoded(1, 0, 1, 1, None)).is_ok());
        let read = TreeNode::decode(&encoded(1, HAS_PINNED_DESCRIPTION, 1, 1, Some(2))).unwrap();
        assert_eq!(
            read.entry("held")
                .unwrap()
                .record()
                .unwrap()
                .pinned_description(),
            Some(&key(2))
        );
    }

    #[test]
    fn the_names_of_a_node_are_kept_in_order_whatever_order_they_arrive_in() {
        let one = TreeNode::new(
            None,
            [
                NodeEntry::file("b.psd", FileMode::Regular, key(2)),
                NodeEntry::file("a.psd", FileMode::Regular, key(1)),
            ],
        )
        .unwrap();
        let other = TreeNode::new(
            None,
            [
                NodeEntry::file("a.psd", FileMode::Regular, key(1)),
                NodeEntry::file("b.psd", FileMode::Regular, key(2)),
            ],
        )
        .unwrap();

        assert_eq!(one.encode(), other.encode());
        assert_eq!(one.key(), other.key());
        assert_eq!(
            one.entries()
                .iter()
                .map(NodeEntry::name)
                .collect::<Vec<_>>(),
            vec!["a.psd", "b.psd"]
        );
    }

    #[test]
    fn a_name_named_twice_or_held_in_no_shape_is_refused() {
        assert_eq!(
            TreeNode::new(
                None,
                [
                    NodeEntry::file("a.psd", FileMode::Regular, key(1)),
                    NodeEntry::file("a.psd", FileMode::Regular, key(2)),
                ],
            ),
            Err(TreeError::Duplicate("a.psd".to_owned()))
        );
        assert_eq!(
            TreeNode::new(None, [NodeEntry::file("a/b", FileMode::Regular, key(1))]),
            Err(TreeError::Path("a/b".to_owned()))
        );
        assert_eq!(
            TreeNode::new(None, [NodeEntry::directory(".rola", key(1))]),
            Err(TreeError::Path(".rola".to_owned()))
        );
        assert_eq!(
            TreeNode::new(None, [NodeEntry::symlink("latest", "")]),
            Err(TreeError::Malformed)
        );
    }

    #[test]
    fn an_empty_node_is_a_node() {
        let node = TreeNode::empty();
        assert!(node.is_empty());
        assert_eq!(node.description(), None);
        assert_eq!(TreeNode::decode(&node.encode()).unwrap(), node);
    }

    #[test]
    fn bytes_of_another_magic_or_version_are_not_read_back() {
        let mut bytes = TreeNode::empty().encode();
        bytes[..4].copy_from_slice(b"RLTR");
        assert_eq!(TreeNode::decode(&bytes), Err(TreeError::Malformed));

        let mut bytes = TreeNode::empty().encode();
        bytes[4] = bytes[4].wrapping_add(1);
        assert_eq!(TreeNode::decode(&bytes), Err(TreeError::Malformed));

        assert_eq!(TreeNode::decode(&[]), Err(TreeError::Malformed));
    }

    #[test]
    fn a_node_whose_entries_are_not_ordered_is_not_read_back() {
        // A node is written in name order, so what a reader is handed out of order is one this build
        // did not write: the two entries are the same shape, only the order is another one.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RLTN");
        bytes.push(1);
        bytes.push(0);
        bytes.extend_from_slice(&2_u64.to_be_bytes());
        for (name, seed) in [("b.psd", 2_u8), ("a.psd", 1)] {
            bytes.push(1);
            bytes.extend_from_slice(&u32::try_from(name.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(name.as_bytes());
            bytes.push(FileMode::Regular.id());
            bytes.extend_from_slice(key(seed).digest());
        }

        assert_eq!(TreeNode::decode(&bytes), Err(TreeError::Malformed));

        // A trailing byte is not an entry the node says it holds.
        let mut trailing = node().encode();
        trailing.push(0);
        assert_eq!(TreeNode::decode(&trailing), Err(TreeError::Malformed));
    }

    #[test]
    fn a_structure_becomes_nodes_and_comes_back_as_the_structure() {
        let nodes = TreeNodes::from_structure(&structure()).unwrap();

        assert_eq!(nodes.structure().unwrap(), structure());
        assert_eq!(
            nodes.encoded().last().map(|(key, _)| *key),
            Some(nodes.root())
        );
    }

    #[test]
    fn two_directories_holding_the_same_names_are_one_node() {
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("one/a.psd", FileMode::Regular, key(1)),
                TreeEntry::file("two/a.psd", FileMode::Regular, key(1)),
            ],
        )
        .unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();

        // The root, and the one node both directories are.
        assert_eq!(nodes.encoded().len(), 2);
        assert_eq!(nodes.structure().unwrap(), structure);
    }

    #[tokio::test]
    async fn a_reader_finds_a_path_a_subtree_and_the_whole_tree() {
        let nodes = TreeNodes::from_structure(&structure()).unwrap();
        let reader = TreeReader::new(&nodes, nodes.root());

        assert_eq!(
            reader.entry("art/deep/c.psd").await.unwrap(),
            structure().entry("art/deep/c.psd").cloned()
        );
        assert_eq!(reader.entry("art/gone.psd").await.unwrap(), None);
        assert_eq!(reader.entry("a.psd/held").await.unwrap(), None);
        assert!(matches!(
            reader.entry("../a.psd").await,
            Err(TreeError::Path(_))
        ));

        assert_eq!(
            reader.subtree("art").await.unwrap(),
            structure().subtree("art")
        );
        assert_eq!(
            reader.subtree("a.psd").await.unwrap(),
            TreeStructure::empty()
        );
        assert_eq!(reader.structure().await.unwrap(), structure());
    }

    /// The nodes of several trees as one source, so a position pinning one tree is read beside the
    /// tree that holds it.
    struct ManyNodes(std::collections::BTreeMap<Key, TreeNode>);

    impl ManyNodes {
        fn of(trees: &[&TreeNodes]) -> Self {
            let mut nodes = std::collections::BTreeMap::new();
            for tree in trees {
                nodes.extend(tree.nodes.clone());
            }

            Self(nodes)
        }
    }

    impl super::NodeSource for ManyNodes {
        fn node(&self, key: &Key) -> impl Future<Output = Result<TreeNode, TreeError>> + Send {
            std::future::ready(self.0.get(key).cloned().ok_or(TreeError::Malformed))
        }
    }

    /// What a position records, projecting to `projection` rather than to a seeded key.
    fn record_at(id: u128, target: TargetKind, version: u8, projection: Key) -> EntryRecord {
        let data = MutableData::new(
            Some("alice".to_owned()),
            [version; 32],
            "a scene".to_owned(),
        )
        .with_kind(target);

        EntryRecord::of(Uuid::from_u128(id), &data, projection).unwrap()
    }

    /// A position pinning a tree names the nodes of the tree it projects to, walked the way this
    /// tree's own directories are; a position pinning a file names content, which is no node.
    #[tokio::test]
    async fn node_keys_follow_what_a_position_pinning_a_tree_projects_to() {
        let inside = TreeNodes::from_structure(
            &TreeStructure::build(None, [TreeEntry::file("b.psd", FileMode::Regular, key(2))])
                .unwrap(),
        )
        .unwrap();
        let outside = TreeNodes::from_structure(
            &TreeStructure::build(
                None,
                [
                    TreeEntry::file("a.psd", FileMode::Regular, key(1)),
                    TreeEntry::entry("pinned", record_at(7, TargetKind::Tree, 4, inside.root())),
                    TreeEntry::entry("held", record(8, TargetKind::File, 5, 6)),
                ],
            )
            .unwrap(),
        )
        .unwrap();

        let source = ManyNodes::of(&[&outside, &inside]);
        let keys = TreeReader::new(&source, outside.root())
            .node_keys()
            .await
            .unwrap();

        assert!(keys.contains(&outside.root()), "the tree's own root");
        assert!(
            keys.contains(&inside.root()),
            "the nodes a position pinning a tree projects to"
        );
        assert_eq!(
            keys.len(),
            outside.encoded().len() + inside.encoded().len(),
            "every node of both trees, and no content key"
        );
        assert!(!keys.contains(&key(6)), "a file's projection is no node");
    }
}
