//! What a tree has staged: the content and the structure a commit would make of it.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use rorolala_storage::{
    Batch, Blake3Hash, Key, LockError, Lockable, LockingGuard, RorolalaStorage,
    StorageBackend as _, store_file,
};
use rorolala_utils_location::mark_hidden;
use rorolala_utils_mapped::Mapped;
use rorolala_workspace_analyze::Cache;
use uuid::Uuid;

use crate::TreeError;
use crate::consts::{CONFLICTS, DESCRIPTION, LOCK, MARK, STAGED_ENTRIES, STAGED_TREE, STAGING};
use crate::files;
use crate::node::TreeNodes;
use crate::scan::mode_of;
use crate::structure::{TreeEntry, TreeStructure};

/// The file the staging scan's digest cache is kept in, inside the staging directory.
///
/// It is not part of what is staged: it is what the scan that staged the work read, kept for the
/// commit that records that work to reuse rather than walk the tree again.
pub const STAGED_SCAN_CACHE: &str = "scan";

/// One change to a position that the staged structure cannot say by itself.
///
/// A tree version records the positions it holds; it does not record that one of them came from
/// another `Uuid` or moved to another version. A commit names those, so the staging area keeps them
/// beside the structure until the commit writes them into the version.
///
/// Its serde shape is what a reading says about a change to a position: `{"uuid": {...}}` for a
/// `Uuid` that changed and `{"version": {...}}` for a version that moved, with the versions written
/// the way every other key is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryUpdate {
    /// The `Uuid` at `path` became another one, or a path that held no position became one.
    Uuid {
        /// The tree-root relative path.
        path: String,
        /// What the path held before, or nothing when it held no position.
        old: Option<Uuid>,
        /// What it holds now.
        new: Uuid,
    },
    /// The `Uuid` at `path` stayed the same and the version it pins moved.
    Version {
        /// The tree-root relative path.
        path: String,
        /// The `Uuid` the path pins.
        id: Uuid,
        /// The version it pinned.
        #[serde(serialize_with = "crate::structure::serialize_version")]
        old: Blake3Hash,
        /// The version it pins now.
        #[serde(serialize_with = "crate::structure::serialize_version")]
        new: Blake3Hash,
    },
}

impl EntryUpdate {
    /// The path the update is about.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Uuid { path, .. } | Self::Version { path, .. } => path,
        }
    }
}

/// The updates that take `recorded` to `staged`, for the positions they hold.
///
/// A path that stopped being a position says nothing: the structure's own difference already says it,
/// and a removal has no `Uuid` to name. A path that became one names no `Uuid` before it, which is
/// written as `-`.
#[must_use]
pub fn updates_between(recorded: &TreeStructure, staged: &TreeStructure) -> Vec<EntryUpdate> {
    let mut updates = Vec::new();

    for entry in staged.entries() {
        let Some(record) = entry.record() else {
            continue;
        };

        match recorded.entry(entry.path()).and_then(TreeEntry::record) {
            Some(was) if was.id() == record.id() => {
                if was.version() != record.version() {
                    updates.push(EntryUpdate::Version {
                        path: entry.path().to_owned(),
                        id: record.id(),
                        old: was.version(),
                        new: record.version(),
                    });
                }
            }
            Some(was) => updates.push(EntryUpdate::Uuid {
                path: entry.path().to_owned(),
                old: Some(was.id()),
                new: record.id(),
            }),
            None => updates.push(EntryUpdate::Uuid {
                path: entry.path().to_owned(),
                old: None,
                new: record.id(),
            }),
        }
    }

    updates
}

/// The staging area of the tree at one root.
///
/// The content is a store of its own under [`MARK`](crate::consts::MARK), so what is staged and
/// then dropped leaves nothing behind in the Workspace's store. The tree is one file beside it,
/// holding the nodes the staged structure is made of: what a commit would record is the same shape
/// whether it is staged or committed, and a root key is what a commit names.
#[derive(Debug, Clone)]
pub struct Staging {
    /// The root of the tree this staging belongs to.
    root: PathBuf,
}

impl Staging {
    /// The staging area of the tree at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// The store staged content is kept in, when one has been made.
    #[must_use]
    pub fn store(&self) -> Option<RorolalaStorage> {
        RorolalaStorage::at(self.directory())
    }

    /// The store staged content is kept in, made where it is not there yet.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the directory cannot be made, and [`TreeError::Staging`] when
    /// the store cannot be made in it.
    pub fn ensure_store(&self) -> Result<RorolalaStorage, TreeError> {
        fs::create_dir_all(self.directory())?;

        // The mark is a tree's own directory, not its work: on Windows that is an attribute rather
        // than the leading dot, which is what this sets. A store that exists is a mark that exists.
        let _ = mark_hidden(&self.root.join(MARK));
        let store = RorolalaStorage::create(self.directory());

        // A store that could not be made answers nothing when it is looked for, which is what
        // tells a made one from a directory that only looks like one.
        if RorolalaStorage::at(self.directory()).is_none() {
            return Err(TreeError::Staging(format!(
                "the staging store at {} could not be made",
                self.directory().display()
            )));
        }

        Ok(store)
    }

    /// The structure staged here, when anything is.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the staged nodes do not read, and [`TreeError::Io`]
    /// when they cannot be read.
    pub fn structure(&self) -> Result<Option<TreeStructure>, TreeError> {
        match files::read(&self.structure_path())? {
            Some(bytes) => Ok(Some(TreeNodes::decode(&bytes)?.structure()?)),
            None => Ok(None),
        }
    }

    /// Writes down the nodes `structure` is made of as what is staged.
    ///
    /// # Errors
    ///
    /// Returns what [`TreeNodes::from_structure`] does for a structure that is not canonical, and
    /// [`TreeError::Io`] when the nodes cannot be written.
    pub fn write_structure(&self, structure: &TreeStructure) -> Result<(), TreeError> {
        self.ensure_store()?;

        let nodes = TreeNodes::from_structure(structure)?;
        files::write(&self.structure_path(), &nodes.encode())?;

        // A record of what changed describes the structure it was staged with, so a structure
        // written on its own leaves none: a reader that finds no record reads the difference it can
        // see, while a record left beside another structure would name changes this one does not
        // hold.
        files::remove(&self.entry_updates_path())?;

        // The scan cache describes the work the staging scan read against the structure it made.
        // A staging write that does not come from that scan, a position tracked or removed, a tree
        // reset or an init, changes what is staged without reading the work, so the cache no longer
        // matches what a commit would record and is taken back here; the commit scans once then.
        files::remove(&self.scan_cache_path())?;

        Ok(())
    }

    /// Writes `staged` down as what is staged, beside the changes that take `recorded` to it.
    ///
    /// Every run that stages a position writes through this, so the structure and the record of what
    /// changed cannot come to name different things.
    ///
    /// A staged structure equal to what the tree records stages nothing: the staged structure and
    /// its entry changes are removed, so the tree does not read as pending work it has not changed.
    ///
    /// # Errors
    ///
    /// Returns what [`write_structure`](Self::write_structure) does, and [`TreeError::Io`] when the
    /// record cannot be written.
    pub fn write_staged(
        &self,
        recorded: &TreeStructure,
        staged: &TreeStructure,
    ) -> Result<(), TreeError> {
        if staged == recorded {
            files::remove(&self.structure_path())?;
            files::remove(&self.entry_updates_path())?;
            files::remove(&self.scan_cache_path())?;

            return Ok(());
        }

        self.write_structure(staged)?;

        self.write_entry_updates(&updates_between(recorded, staged))
    }

    /// The entry changes staged here, in path order.
    ///
    /// A record this build did not write is answered as no record rather than as a failure: it is
    /// what a commit names beyond the structure, and a run that cannot read it falls back to the
    /// structure's own difference instead of refusing to commit.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file is there and cannot be read.
    pub fn entry_updates(&self) -> Result<Vec<EntryUpdate>, TreeError> {
        let Some(text) = files::read_text(&self.entry_updates_path())? else {
            return Ok(Vec::new());
        };

        Ok(parse_updates(&text).unwrap_or_default())
    }

    /// Writes `updates` as the entry changes staged here, or clears the record when there are none.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be written or removed.
    pub fn write_entry_updates(&self, updates: &[EntryUpdate]) -> Result<(), TreeError> {
        if updates.is_empty() {
            files::remove(&self.entry_updates_path())?;

            return Ok(());
        }

        let mut ordered: Vec<&EntryUpdate> = updates.iter().collect();
        ordered.sort_by(|left, right| left.path().cmp(right.path()));

        let mut text = String::new();
        for update in ordered {
            text.push_str(&format_update(update));
        }

        files::write(&self.entry_updates_path(), text.as_bytes())
    }

    /// Records `update` as one change, replacing what the same path said before.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the record cannot be read or written.
    pub fn record_entry_update(&self, update: &EntryUpdate) -> Result<(), TreeError> {
        let mut updates = self.entry_updates()?;
        updates.retain(|held| held.path() != update.path());
        updates.push(update.clone());

        self.write_entry_updates(&updates)
    }

    /// The description staged for the next version, when one is.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be read.
    pub fn description(&self) -> Result<Option<String>, TreeError> {
        let text = files::read_text(&self.description_path())?;

        Ok(text.filter(|text| !text.trim().is_empty()))
    }

    /// Stages `text` as the description of the next version, or clears it when it says nothing.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be written or removed.
    pub fn write_description(&self, text: Option<&str>) -> Result<(), TreeError> {
        if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
            files::write(&self.description_path(), text.as_bytes())
        } else {
            files::remove(&self.description_path())?;

            Ok(())
        }
    }

    /// The paths of the conflicts left by a merge, in the order they were written.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be read.
    pub fn conflicts(&self) -> Result<Vec<String>, TreeError> {
        let Some(text) = files::read_text(&self.conflicts_path())? else {
            return Ok(Vec::new());
        };

        Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Writes the paths a merge left in conflict, or clears the list when it is empty.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be written or removed.
    pub fn write_conflicts(&self, paths: &[String]) -> Result<(), TreeError> {
        if paths.is_empty() {
            files::remove(&self.conflicts_path())?;

            return Ok(());
        }

        let mut text = String::new();
        for path in paths {
            text.push_str(path);
            text.push('\n');
        }

        files::write(&self.conflicts_path(), text.as_bytes())
    }

    /// What the next commit would carry: the staged structure, or nothing when nothing is staged.
    ///
    /// # Errors
    ///
    /// Returns what [`structure`](Self::structure) does.
    pub fn merged_with(&self, recorded: TreeStructure) -> Result<TreeStructure, TreeError> {
        Ok(self.structure()?.unwrap_or(recorded))
    }

    /// Hands the file at `disk` into the staging store as the work at `path` would be.
    ///
    /// It is what `tree add` does for one file: the content goes into the staging area's own store,
    /// and what comes back is the entry a structure would hold for it. A file that cannot be read is
    /// an error rather than a skipped path, since a run that named it asked for it to be staged.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be read, and [`TreeError::Store`] when its
    /// content cannot be written into the staging store.
    pub async fn stage_file(&self, disk: &Path, path: &str) -> Result<TreeEntry, TreeError> {
        let store = self.ensure_store()?;

        self.stage_file_into(&store, disk, path).await
    }

    /// Stages a file into a store the caller already made.
    ///
    /// A run that stages many files makes the staging store once and hands it to every file, rather than
    /// making it again for each: making one reads what is there, which is what a tree's first staging would
    /// otherwise pay once per file.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Store`] when the content cannot be written, and [`TreeError::Io`] when the
    /// file cannot be read.
    pub async fn stage_file_into(
        &self,
        store: &RorolalaStorage,
        disk: &Path,
        path: &str,
    ) -> Result<TreeEntry, TreeError> {
        let key = store_file(store, disk)
            .await
            .map_err(|error| TreeError::Store(error.to_string()))?;
        let meta = fs::metadata(disk)?;

        Ok(TreeEntry::file(path, mode_of(&meta), key))
    }

    /// Stages a file whose content the store can keep in packs, rather than as loose entries.
    ///
    /// A staging run over a large tree writes hundreds of small files, and each loose entry is a
    /// directory, a temporary file, a flush and a rename. A batch puts both whole content and the chunks
    /// and manifest of a cut one into packs, so what a run pays for is a few files there instead of two
    /// files per entry.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file cannot be read, and [`TreeError::Store`] when the batch
    /// cannot take it.
    pub async fn stage_file_batch(
        &self,
        store: &RorolalaStorage,
        batch: &mut Batch,
        disk: &Path,
        path: &str,
    ) -> Result<TreeEntry, TreeError> {
        let choice = store.choose_algorithm(disk);
        // Mapped rather than read: the batch cuts and hashes the content, and neither wants a copy of
        // it in the program's own memory.
        let content = Mapped::open(disk)?;
        let key = batch
            .add_content(&content, choice)
            .await
            .map_err(|error| TreeError::Store(error.to_string()))?;
        let meta = fs::metadata(disk)?;

        Ok(TreeEntry::file(path, mode_of(&meta), key))
    }

    /// The entry a symbolic link at `disk` makes, as the work at `path`.
    ///
    /// A link has no content, so nothing is written into the store: what is recorded is its target.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the link cannot be read, and [`TreeError::Path`] when its
    /// target does not read as UTF-8.
    pub fn stage_symlink(&self, disk: &Path, path: &str) -> Result<TreeEntry, TreeError> {
        let target = fs::read_link(disk)?;
        let target = target
            .to_str()
            .ok_or_else(|| TreeError::Path(path.to_owned()))?;

        Ok(TreeEntry::symlink(path, target))
    }

    /// Empties the staging area: its content, its structure, its description and its conflicts.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when any of them cannot be taken away.
    pub fn clear(&self) -> Result<(), TreeError> {
        match fs::remove_dir_all(self.directory()) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        files::remove(&self.description_path())?;
        files::remove(&self.conflicts_path())?;

        Ok(())
    }

    /// The directory staged content is kept in.
    #[must_use]
    pub fn directory(&self) -> PathBuf {
        self.root.join(MARK).join(STAGING)
    }

    /// The file the staged nodes are kept in.
    #[must_use]
    pub fn structure_path(&self) -> PathBuf {
        self.directory().join(STAGED_TREE)
    }

    /// The file the scan cache is kept in.
    #[must_use]
    pub fn scan_cache_path(&self) -> PathBuf {
        self.directory().join(STAGED_SCAN_CACHE)
    }

    /// The digest cache the last scan of the work left in the staging area, when one is there.
    ///
    /// A commit reuses it for the baseline entries rather than walking the tree again: the scan
    /// that staged the work read every file it changed and wrote down the stamps it saw.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the cache file is there and cannot be inspected. A file that
    /// is there and does not read as a cache is answered as an empty one, the same way a baseline
    /// cache is.
    pub fn read_scan_cache(&self) -> Result<Option<Cache>, TreeError> {
        let path = self.scan_cache_path();
        match fs::metadata(&path) {
            Ok(_) => Ok(Some(Cache::read(&path))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(TreeError::Io(error.to_string())),
        }
    }

    /// Writes the digest cache a scan of the work made, for the commit that records it to reuse.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the cache cannot be written.
    pub fn write_scan_cache(&self, cache: &Cache) -> Result<(), TreeError> {
        cache
            .write(&self.scan_cache_path())
            .map_err(|error| TreeError::Io(error.to_string()))
    }

    /// The file the entry changes are kept in.
    #[must_use]
    pub fn entry_updates_path(&self) -> PathBuf {
        self.directory().join(STAGED_ENTRIES)
    }

    /// The file the description is kept in.
    #[must_use]
    pub fn description_path(&self) -> PathBuf {
        self.root.join(MARK).join(DESCRIPTION)
    }

    /// The file the conflict list is kept in.
    #[must_use]
    pub fn conflicts_path(&self) -> PathBuf {
        self.root.join(MARK).join(CONFLICTS)
    }

    /// The lock file a run changing the staging area holds.
    #[must_use]
    pub fn lock_path(&self) -> PathBuf {
        self.root.join(MARK).join(LOCK)
    }
}

impl Lockable for Staging {
    fn lock_path(&self) -> PathBuf {
        Self::lock_path(self)
    }

    async fn lock(&self) -> Result<LockingGuard<Self>, LockError> {
        LockingGuard::acquire(self.clone(), Self::lock_path(self)).await
    }
}

/// Writes one entry change as a line of the record.
fn format_update(update: &EntryUpdate) -> String {
    match update {
        EntryUpdate::Uuid { path, old, new } => {
            let old = old.map_or_else(|| "-".to_owned(), |id| id.to_string());

            format!("U\t{}\t{old}\t{new}\n", escape(path))
        }
        EntryUpdate::Version { path, id, old, new } => {
            format!(
                "V\t{}\t{id}\t{}\t{}\n",
                escape(path),
                Key::new(*old).hex(),
                Key::new(*new).hex()
            )
        }
    }
}

/// The entry changes `text` names, or nothing when it is not a record this build wrote.
fn parse_updates(text: &str) -> Option<Vec<EntryUpdate>> {
    let mut updates = Vec::new();

    for line in text.lines() {
        if line.is_empty() {
            continue;
        }

        let mut fields = line.split('\t');
        let update = match fields.next()? {
            "U" => {
                let path = unescape(fields.next()?)?;
                let old = match fields.next()? {
                    "-" => None,
                    text => Some(Uuid::from_str(text).ok()?),
                };
                let new = Uuid::from_str(fields.next()?).ok()?;

                EntryUpdate::Uuid { path, old, new }
            }
            "V" => {
                let path = unescape(fields.next()?)?;
                let id = Uuid::from_str(fields.next()?).ok()?;
                let old = Key::from_str(fields.next()?).ok()?;
                let new = Key::from_str(fields.next()?).ok()?;

                EntryUpdate::Version {
                    path,
                    id,
                    old: *old.digest(),
                    new: *new.digest(),
                }
            }
            _ => return None,
        };

        if fields.next().is_some() {
            return None;
        }

        updates.push(update);
    }

    Some(updates)
}

/// Writes a path so that a tab, a newline or a backslash in it stays part of the path.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }

    out
}

/// The path `text` writes, or nothing when its escapes are not ones this build writes.
fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut characters = text.chars();

    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);

            continue;
        }

        match characters.next()? {
            '\\' => out.push('\\'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            _ => return None,
        }
    }

    Some(out)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::{EntryKind as TargetKind, LayoutPath, MutableData};
    use rorolala_storage::{Key, LockError, Lockable as _};
    use rorolala_workspace_analyze::{Cache, Entry};
    use uuid::Uuid;

    use super::{EntryUpdate, Staging, updates_between};
    use crate::structure::{EntryRecord, FileMode, TreeEntry, TreeStructure};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-tree-staging-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".rola-tree")).unwrap();

        dir
    }

    /// A structure with one file in it.
    fn structure() -> TreeStructure {
        TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([2; 32]),
            )],
        )
        .unwrap()
    }

    #[test]
    fn a_staged_structure_is_read_back_whole() {
        let root = scratch("structure");
        let staging = Staging::new(&root);

        assert_eq!(staging.structure().unwrap(), None);

        staging.write_structure(&structure()).unwrap();

        assert_eq!(staging.structure().unwrap(), Some(structure()));
        assert!(staging.store().is_some());
    }

    /// The scan cache a staging run leaves is read back for the commit that records the staging,
    /// and goes with the staging area when the run is done with it.
    #[test]
    fn a_scan_cache_is_written_and_read_back_with_the_staging_area() {
        let root = scratch("scan-cache");
        let staging = Staging::new(&root);
        let path = LayoutPath::new("a.psd").unwrap();
        let mut cache = Cache::empty();
        cache.insert(path.clone(), Entry::new(1, 0, 2, [3; 32], None));

        assert!(staging.read_scan_cache().unwrap().is_none());

        staging.write_scan_cache(&cache).unwrap();

        let read = staging.read_scan_cache().unwrap().expect("a scan cache");
        assert_eq!(read.get(&path), cache.get(&path));

        staging.clear().unwrap();
        assert!(staging.read_scan_cache().unwrap().is_none());
    }

    /// A staging write that does not come from the scan takes the scan cache back, since the cache
    /// describes the work the scan read against the structure it made.
    #[test]
    fn another_staging_write_takes_the_scan_cache_back() {
        let root = scratch("scan-cache-invalidated");
        let staging = Staging::new(&root);
        let mut cache = Cache::empty();
        cache.insert(
            LayoutPath::new("a.psd").unwrap(),
            Entry::new(1, 0, 2, [3; 32], None),
        );

        staging.write_scan_cache(&cache).unwrap();
        staging.write_structure(&structure()).unwrap();
        assert!(
            staging.read_scan_cache().unwrap().is_none(),
            "a structure written on its own left the scan cache beside it"
        );

        let recorded = structure();
        let staged = TreeStructure::build(
            None,
            [TreeEntry::file(
                "b.psd",
                FileMode::Regular,
                Key::new([4; 32]),
            )],
        )
        .unwrap();
        staging.write_scan_cache(&cache).unwrap();
        staging.write_staged(&recorded, &staged).unwrap();
        assert!(
            staging.read_scan_cache().unwrap().is_none(),
            "a changed staging write left the scan cache of an older scan beside it"
        );

        staging.write_scan_cache(&cache).unwrap();
        staging.write_staged(&recorded, &recorded).unwrap();
        assert!(
            staging.read_scan_cache().unwrap().is_none(),
            "clearing the staged structure left the scan cache beside it"
        );
    }

    #[test]
    fn a_description_and_a_conflict_list_are_read_back_and_cleared() {
        let root = scratch("description");
        let staging = Staging::new(&root);

        assert_eq!(staging.description().unwrap(), None);
        staging.write_description(Some("a change")).unwrap();
        assert_eq!(staging.description().unwrap(), Some("a change".to_owned()));

        staging
            .write_conflicts(&["textures/b.psd".to_owned()])
            .unwrap();
        assert_eq!(
            staging.conflicts().unwrap(),
            vec!["textures/b.psd".to_owned()]
        );

        staging.clear().unwrap();

        assert_eq!(staging.description().unwrap(), None);
        assert_eq!(staging.conflicts().unwrap(), Vec::<String>::new());
        assert_eq!(staging.structure().unwrap(), None);
    }

    #[tokio::test]
    async fn the_staging_area_is_locked_while_a_run_holds_it() {
        let root = scratch("lock");
        let staging = Staging::new(&root);

        assert!(!staging.is_locking());
        let guard = staging.lock().await.unwrap();
        assert!(staging.is_locking());
        assert!(matches!(staging.lock().await, Err(LockError::Locked)));

        drop(guard);
        assert!(!staging.is_locking());
    }

    /// A position at `path` pinning `id` at the version `version`.
    fn position(path: &str, id: u128, version: u8) -> TreeEntry {
        let data = MutableData::new(Some("alice".to_owned()), [version; 32], String::new())
            .with_kind(TargetKind::File);
        let record =
            EntryRecord::of(Uuid::from_u128(id), &data, Key::new([version.max(1); 32])).unwrap();

        TreeEntry::entry(path, record)
    }

    /// What one staging run names beyond the structure is what took it there.
    #[test]
    fn the_record_of_a_run_is_the_difference_from_what_it_records() {
        let recorded = TreeStructure::build(
            None,
            [
                position("kept.psd", 1, 1),
                position("moved.psd", 2, 1),
                position("gone.psd", 3, 1),
                TreeEntry::file("plain.psd", FileMode::Regular, Key::new([9; 32])),
            ],
        )
        .unwrap();
        let staged = TreeStructure::build(
            None,
            [
                position("kept.psd", 1, 2),
                position("moved.psd", 4, 1),
                position("plain.psd", 5, 1),
                TreeEntry::directory("fresh"),
            ],
        )
        .unwrap();

        let updates = updates_between(&recorded, &staged);

        // One version moved, one `Uuid` changed, one plain file became a position, and the position
        // that is gone says nothing: the structure already does.
        assert_eq!(
            updates,
            [
                EntryUpdate::Version {
                    path: "kept.psd".to_owned(),
                    id: Uuid::from_u128(1),
                    old: [1; 32],
                    new: [2; 32],
                },
                EntryUpdate::Uuid {
                    path: "moved.psd".to_owned(),
                    old: Some(Uuid::from_u128(2)),
                    new: Uuid::from_u128(4),
                },
                EntryUpdate::Uuid {
                    path: "plain.psd".to_owned(),
                    old: None,
                    new: Uuid::from_u128(5),
                },
            ]
        );
    }

    /// A record written is read back, one path keeping the last word about it.
    #[test]
    fn an_entry_change_is_written_and_read_back() {
        let root = scratch("updates");
        let staging = Staging::new(&root);

        assert_eq!(staging.entry_updates().unwrap(), Vec::new());

        let first = EntryUpdate::Uuid {
            path: "a.psd".to_owned(),
            old: None,
            new: Uuid::from_u128(1),
        };
        let second = EntryUpdate::Version {
            path: "a.psd".to_owned(),
            id: Uuid::from_u128(1),
            old: [1; 32],
            new: [2; 32],
        };

        staging.record_entry_update(&first).unwrap();
        staging.record_entry_update(&second).unwrap();

        assert_eq!(staging.entry_updates().unwrap(), vec![second]);

        staging.write_entry_updates(&[]).unwrap();
        assert_eq!(staging.entry_updates().unwrap(), Vec::new());
        assert!(!staging.entry_updates_path().exists());
    }

    /// A path holding a tab or a newline keeps it as part of the path.
    #[test]
    fn a_path_that_holds_a_separator_is_written_down_and_read_back() {
        let root = scratch("escape");
        let staging = Staging::new(&root);
        let update = EntryUpdate::Uuid {
            path: "odd\tname\nwith\\marks".to_owned(),
            old: None,
            new: Uuid::from_u128(7),
        };

        staging.record_entry_update(&update).unwrap();

        assert_eq!(staging.entry_updates().unwrap(), vec![update]);
        let text = fs::read_to_string(staging.entry_updates_path()).unwrap();
        assert_eq!(text.lines().count(), 1);
    }

    /// A record this build did not write is no record, so a commit falls back to the structure.
    #[test]
    fn a_record_this_build_did_not_write_is_no_record() {
        let root = scratch("garbage");
        let staging = Staging::new(&root);
        staging.ensure_store().unwrap();

        fs::write(staging.entry_updates_path(), "X\tnonsense\n").unwrap();
        assert_eq!(staging.entry_updates().unwrap(), Vec::new());

        fs::write(staging.entry_updates_path(), "U\ta.psd\t-\n").unwrap();
        assert_eq!(staging.entry_updates().unwrap(), Vec::new());
    }

    /// A run that stages writes the structure and what took it there in one go.
    #[test]
    fn a_staged_structure_is_written_with_its_entry_changes() {
        let root = scratch("staged");
        let staging = Staging::new(&root);
        let recorded = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([1; 32]),
            )],
        )
        .unwrap();
        let staged = TreeStructure::build(None, [position("a.psd", 2, 3)]).unwrap();

        staging.write_staged(&recorded, &staged).unwrap();

        assert_eq!(staging.structure().unwrap(), Some(staged));
        assert_eq!(
            staging.entry_updates().unwrap(),
            [EntryUpdate::Uuid {
                path: "a.psd".to_owned(),
                old: None,
                new: Uuid::from_u128(2),
            }]
        );
    }

    /// A structure written without its changes leaves none: the changes name the structure they
    /// were staged with, and a record left beside another one would name what it does not hold.
    #[test]
    fn a_structure_written_alone_leaves_no_record() {
        let root = scratch("alone");
        let staging = Staging::new(&root);
        let recorded = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([1; 32]),
            )],
        )
        .unwrap();
        let staged = TreeStructure::build(None, [position("a.psd", 2, 3)]).unwrap();

        staging.write_staged(&recorded, &staged).unwrap();
        assert_eq!(staging.entry_updates().unwrap().len(), 1);

        staging.write_structure(&recorded).unwrap();
        assert_eq!(staging.entry_updates().unwrap(), Vec::new());
    }

    /// A staged structure that holds what the tree records stages nothing, so the tree does not
    /// read as pending a change it does not hold.
    #[test]
    fn a_staged_structure_equal_to_the_record_stages_nothing() {
        let root = scratch("equal");
        let staging = Staging::new(&root);
        let recorded = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([1; 32]),
            )],
        )
        .unwrap();

        staging.write_staged(&recorded, &recorded).unwrap();

        assert_eq!(staging.structure().unwrap(), None);
        assert_eq!(staging.entry_updates().unwrap(), Vec::new());
    }
}
