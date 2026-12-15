//! What the last recorded version of a tree looked like, kept beside it.

use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use rorolala_storage::{Key, StorageSet};
use rorolala_workspace_analyze::Cache;

use crate::TreeError;
use crate::consts::{
    BASELINE, BASELINE_ENTRIES, BASELINE_RECORD, BASELINE_ROOT, BASELINE_VERSION, MARK,
};
use crate::files;
use crate::node::{TreeNodes, TreeReader};
use crate::scan::cache_path;
use crate::structure::TreeStructure;

/// The magic every record starts with.
const RECORD_MAGIC: &[u8; 4] = b"RLBR";

/// The version of the record format this build writes.
const RECORD_VERSION: u8 = 1;

/// How long the fixed header is: magic, format version, Layout version, root key and length.
const RECORD_HEADER: usize = 4 + 1 + 32 + 32 + 8;

/// One baseline record: the Layout version a tree was last at, the root key of its structure, and
/// the encoded structure itself when this build wrote one.
struct Record {
    /// The Layout version the record belongs to.
    version: [u8; 32],
    /// The key of the recorded version's root node.
    root: [u8; 32],
    /// The encoded nodes of the recorded structure, when the record carries them.
    structure: Option<Vec<u8>>,
}

impl Record {
    /// The record as the bytes it is kept as.
    fn encode(&self) -> Vec<u8> {
        let structure = self.structure.as_deref().unwrap_or_default();
        let mut bytes = Vec::with_capacity(RECORD_HEADER + 4 + structure.len() + 4);

        bytes.extend_from_slice(RECORD_MAGIC);
        bytes.push(RECORD_VERSION);
        bytes.extend_from_slice(&self.version);
        bytes.extend_from_slice(&self.root);
        bytes.extend_from_slice(
            &u64::try_from(structure.len())
                .unwrap_or(u64::MAX)
                .to_be_bytes(),
        );
        bytes.extend_from_slice(&crc32(&bytes[..RECORD_HEADER]).to_be_bytes());
        bytes.extend_from_slice(structure);
        bytes.extend_from_slice(&crc32(structure).to_be_bytes());

        bytes
    }

    /// The record `bytes` holds, or nothing when they are not one this build wrote.
    fn decode(bytes: &[u8]) -> Option<Self> {
        if !bytes.starts_with(RECORD_MAGIC) {
            return None;
        }

        let mut at = RECORD_MAGIC.len();
        let (&format, _) = bytes.get(at..)?.split_first()?;
        if format != RECORD_VERSION {
            return None;
        }
        at += 1;

        let version: [u8; 32] = bytes.get(at..at.checked_add(32)?)?.try_into().ok()?;
        at += 32;
        let root: [u8; 32] = bytes.get(at..at.checked_add(32)?)?.try_into().ok()?;
        at += 32;
        let length: [u8; 8] = bytes.get(at..at.checked_add(8)?)?.try_into().ok()?;
        let length = usize::try_from(u64::from_be_bytes(length)).ok()?;
        at += 8;

        let checksum: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        if crc32(bytes.get(..at)?) != u32::from_be_bytes(checksum) {
            return None;
        }
        at += 4;

        let Some(end) = at.checked_add(length) else {
            return Some(Self {
                version,
                root,
                structure: None,
            });
        };
        let Some(structure) = bytes.get(at..end) else {
            return Some(Self {
                version,
                root,
                structure: None,
            });
        };

        let checksum = bytes
            .get(end..)
            .and_then(|rest| rest.split_at_checked(4))
            .and_then(|(checksum, rest)| {
                let checksum: [u8; 4] = checksum.try_into().ok()?;

                Some((u32::from_be_bytes(checksum), rest))
            });
        let Some((checksum, rest)) = checksum else {
            return Some(Self {
                version,
                root,
                structure: None,
            });
        };

        if crc32(structure) != checksum || !rest.is_empty() {
            return Some(Self {
                version,
                root,
                structure: None,
            });
        }

        Some(Self {
            version,
            root,
            structure: (!structure.is_empty()).then(|| structure.to_vec()),
        })
    }
}

/// The baseline a tree keeps: the version it was last at, the key of that version's root node, the
/// encoded structure when this build wrote one, and the digest cache the next reading starts from.
///
/// The record is a cache. The nodes themselves are in the store the tree's versions are written to,
/// and the record holds the structure so a reading does not open the store for it. A record that is
/// missing, cut short or not this build's format is no record: the reading falls back to
/// [`TreeReader`], which is the store's own answer, and writes a new record from it.
#[derive(Debug, Clone)]
pub struct Baseline {
    /// The root of the tree this baseline belongs to.
    root: PathBuf,
}

impl Baseline {
    /// The baseline of the tree at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// The key of the recorded version's root node, when a copy of it is here.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Malformed`] when the copy is not a key this build writes, and
    /// [`TreeError::Io`] when it cannot be read.
    pub fn root(&self) -> Result<Option<Key>, TreeError> {
        if let Some(record) = self.read_record()? {
            return Ok(Some(Key::new(record.root)));
        }

        let Some(text) = files::read_text(&self.root_path())? else {
            return Ok(None);
        };
        let key = Key::from_str(text.trim()).map_err(|_| TreeError::Malformed)?;

        Ok(Some(key))
    }

    /// The recorded structure: the record's copy when it is here, the store's when it is not.
    ///
    /// # Errors
    ///
    /// Returns what [`root`](Self::root) does, and [`TreeError::Store`] or [`TreeError::Malformed`]
    /// when a node the root names cannot be read.
    pub async fn structure(&self, store: &StorageSet) -> Result<Option<TreeStructure>, TreeError> {
        if let Some(record) = self.read_record()?
            && let Some(bytes) = record.structure
            && let Ok(nodes) = TreeNodes::decode(&bytes)
            && let Ok(structure) = nodes.structure()
        {
            return Ok(Some(structure));
        }

        let Some(root) = self.root()? else {
            return Ok(None);
        };

        let structure = TreeReader::new(store, root).structure().await?;

        // The record was missing or carried no structure this build reads. Write the one the store
        // answered, so the next reading does not open the store for it. A version that is not known
        // here is left to the caller, which has the Layout's own.
        if let Some(version) = self.version() {
            let _ = self.write_structure(&structure, &version);
        }

        Ok(Some(structure))
    }

    /// The version the copy belongs to, when the copy says.
    #[must_use]
    pub fn version(&self) -> Option<[u8; 32]> {
        if let Some(record) = self.read_record().ok().flatten() {
            return Some(record.version);
        }

        let text = files::read_text(&self.version_path()).ok()??;
        let key = Key::from_str(text.trim()).ok()?;

        Some(*key.digest())
    }

    /// Whether the copy here is the one for `version`.
    #[must_use]
    pub fn fresh_for(&self, version: &[u8; 32]) -> bool {
        self.version().is_some_and(|held| &held == version)
    }

    /// Writes `root` down as the key of `version`'s root node, keeping the structure when the root is
    /// the one the record already describes.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the copy cannot be written.
    pub fn write(&self, root: Key, version: &[u8; 32]) -> Result<(), TreeError> {
        let structure = self
            .read_record()?
            .filter(|record| record.root == *root.digest())
            .and_then(|record| record.structure);

        self.write_record(&Record {
            version: *version,
            root: *root.digest(),
            structure,
        })
    }

    /// Writes down that `version`, whose root node is the one `structure` is made of, is the version
    /// the baseline copies.
    ///
    /// What is written is the root key, the version it belongs to, and the encoded nodes, so a later
    /// reading of the same version does not open the store for the structure.
    ///
    /// # Errors
    ///
    /// Returns what [`TreeNodes::from_structure`] does for a structure that is not canonical, and
    /// [`TreeError::Io`] when the copy cannot be written.
    pub fn write_structure(
        &self,
        structure: &TreeStructure,
        version: &[u8; 32],
    ) -> Result<(), TreeError> {
        let nodes = TreeNodes::from_structure(structure)?;
        let root = nodes.root();

        self.write_record(&Record {
            version: *version,
            root: *root.digest(),
            structure: Some(nodes.encode()),
        })
    }

    /// Writes down the version `structure` and `version` name, and the digest cache the reading
    /// that recorded it made, in one call.
    ///
    /// A commit writes both for the version it records: the record answers the next reading of the
    /// structure, and the cache keeps the stamps of the work that version was read from.
    ///
    /// # Errors
    ///
    /// Returns what [`write_structure`](Self::write_structure) does, and [`TreeError::Io`] when
    /// the cache cannot be written.
    pub fn write_with_entries(
        &self,
        structure: &TreeStructure,
        version: &[u8; 32],
        cache: &Cache,
    ) -> Result<(), TreeError> {
        self.write_structure(structure, version)?;
        self.write_entries(cache)
    }

    /// The digest cache the last reading left.
    #[must_use]
    pub fn entries(&self) -> Cache {
        Cache::read(&cache_path(&self.root))
    }

    /// Writes the digest cache a reading made.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the cache cannot be written. The reading it came from is
    /// still the reading; a cache that could not be written is one the next reading reads again.
    pub fn write_entries(&self, cache: &Cache) -> Result<(), TreeError> {
        cache
            .write(&cache_path(&self.root))
            .map_err(|error| TreeError::Io(error.to_string()))
    }

    /// Forgets the digest cache, so the next reading reads every file again.
    pub fn clear_entries(&self) {
        let _ = std::fs::remove_file(self.entries_path());
    }

    /// The record this baseline keeps, when it is there and reads.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the file is there and cannot be read.
    fn read_record(&self) -> Result<Option<Record>, TreeError> {
        let Some(bytes) = files::read(&self.record_path())? else {
            return Ok(None);
        };

        Ok(Record::decode(&bytes))
    }

    /// Writes `record`, then removes the files the older format kept.
    ///
    /// # Errors
    ///
    /// Returns [`TreeError::Io`] when the record cannot be written.
    fn write_record(&self, record: &Record) -> Result<(), TreeError> {
        files::write(&self.record_path(), &record.encode())?;

        // The old files are no longer read once a record is here. A removal that fails leaves them
        // behind, which is harmless: the record is what a reading asks for first.
        let _ = files::remove(&self.root_path());
        let _ = files::remove(&self.version_path());

        Ok(())
    }

    /// The file the record is kept in.
    fn record_path(&self) -> PathBuf {
        self.directory().join(BASELINE_RECORD)
    }

    /// The file the recorded version's root key is kept in.
    #[must_use]
    pub fn root_path(&self) -> PathBuf {
        self.directory().join(BASELINE_ROOT)
    }

    /// The file the copy's version is kept in.
    #[must_use]
    pub fn version_path(&self) -> PathBuf {
        self.directory().join(BASELINE_VERSION)
    }

    /// The file the digest cache is kept in.
    #[must_use]
    pub fn entries_path(&self) -> PathBuf {
        self.directory().join(BASELINE_ENTRIES)
    }

    /// The directory the baseline is kept in.
    #[must_use]
    fn directory(&self) -> PathBuf {
        self.root.join(MARK).join(BASELINE)
    }
}

/// The CRC-32 (IEEE) of `bytes`, which tells a record written whole from one cut short.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;

    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let carry = crc & 1;
            crc >>= 1;
            if carry != 0 {
                crc ^= 0xEDB8_8320;
            }
        }
    }

    !crc
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::LayoutPath;
    use rorolala_storage::{Key, RorolalaStorage, StorageSet};
    use rorolala_workspace_analyze::{Cache, Entry};

    use super::Baseline;
    use super::RECORD_HEADER;
    use crate::node::TreeNodes;
    use crate::structure::{FileMode, TreeEntry, TreeStructure};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-tree-baseline-{}-{label}-{}",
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
                Key::new([1; 32]),
            )],
        )
        .unwrap()
    }

    #[tokio::test]
    async fn a_baseline_written_answers_with_its_structure_and_version() {
        let root = scratch("write");
        let baseline = Baseline::new(&root);
        let version = [7; 32];
        let store = StorageSet::sole(RorolalaStorage::create(root.join("store")));
        let nodes = TreeNodes::from_structure(&structure()).unwrap();
        for (_, bytes) in nodes.encoded() {
            store.write_tree(&bytes).await.unwrap();
        }

        assert!(!baseline.fresh_for(&version));
        assert_eq!(baseline.structure(&store).await.unwrap(), None);

        baseline.write_structure(&structure(), &version).unwrap();

        assert_eq!(baseline.root().unwrap(), Some(nodes.root()));
        assert_eq!(baseline.structure(&store).await.unwrap(), Some(structure()));
        assert_eq!(baseline.version(), Some(version));
        assert!(baseline.fresh_for(&version));
        assert!(!baseline.fresh_for(&[8; 32]));
    }

    #[test]
    fn a_baseline_keeps_the_digest_cache_of_the_reading() {
        let root = scratch("cache");
        let baseline = Baseline::new(&root);
        let path = LayoutPath::new("a.psd").unwrap();
        let mut cache = Cache::empty();
        cache.insert(path.clone(), Entry::new(1, 0, 2, [3; 32], None));

        assert!(baseline.entries().get(&path).is_none());

        baseline.write_entries(&cache).unwrap();

        assert!(baseline.entries().get(&path).is_some());
    }

    /// The record and the digest cache a commit writes name the same version and the work it was
    /// read from.
    #[tokio::test]
    async fn a_baseline_written_with_entries_answers_with_both() {
        let root = scratch("write-with-entries");
        let baseline = Baseline::new(&root);
        let version = [7; 32];
        let store = StorageSet::sole(RorolalaStorage::create(root.join("store")));
        let path = LayoutPath::new("a.psd").unwrap();
        let mut cache = Cache::empty();
        cache.insert(path.clone(), Entry::new(1, 0, 2, [3; 32], None));
        let nodes = TreeNodes::from_structure(&structure()).unwrap();

        baseline
            .write_with_entries(&structure(), &version, &cache)
            .unwrap();

        assert_eq!(baseline.root().unwrap(), Some(nodes.root()));
        assert_eq!(baseline.structure(&store).await.unwrap(), Some(structure()));
        assert_eq!(baseline.version(), Some(version));
        assert!(baseline.fresh_for(&version));
        assert_eq!(baseline.entries().get(&path), cache.get(&path));
    }

    #[tokio::test]
    async fn a_record_answers_without_the_store() {
        let root = scratch("record");
        let baseline = Baseline::new(&root);
        let version = [7; 32];
        baseline.write_structure(&structure(), &version).unwrap();

        let empty = StorageSet::sole(RorolalaStorage::create(root.join("empty-store")));

        assert_eq!(baseline.structure(&empty).await.unwrap(), Some(structure()));
    }

    #[tokio::test]
    async fn a_corrupt_structure_still_lets_the_store_answer() {
        let root = scratch("corrupt-structure");
        let baseline = Baseline::new(&root);
        let version = [7; 32];
        let store = StorageSet::sole(RorolalaStorage::create(root.join("store")));
        let nodes = TreeNodes::from_structure(&structure()).unwrap();
        for (_, bytes) in nodes.encoded() {
            store.write_tree(&bytes).await.unwrap();
        }

        baseline.write_structure(&structure(), &version).unwrap();

        let path = baseline.record_path();
        let mut bytes = fs::read(&path).unwrap();
        bytes[RECORD_HEADER + 4] ^= 0xff;
        fs::write(&path, &bytes).unwrap();

        assert_eq!(baseline.version(), Some(version));
        assert_eq!(baseline.root().unwrap(), Some(nodes.root()));
        assert_eq!(baseline.structure(&store).await.unwrap(), Some(structure()));
    }

    #[test]
    fn a_corrupt_header_is_no_record() {
        let root = scratch("corrupt-header");
        let baseline = Baseline::new(&root);
        baseline.write_structure(&structure(), &[7; 32]).unwrap();

        let path = baseline.record_path();
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] ^= 0xff;
        fs::write(&path, &bytes).unwrap();

        assert_eq!(baseline.version(), None);
        assert_eq!(baseline.root().unwrap(), None);
    }

    #[tokio::test]
    async fn an_old_baseline_is_still_read() {
        let root = scratch("old");
        let baseline = Baseline::new(&root);
        let version = [7; 32];
        let store = StorageSet::sole(RorolalaStorage::create(root.join("store")));
        let nodes = TreeNodes::from_structure(&structure()).unwrap();
        for (_, bytes) in nodes.encoded() {
            store.write_tree(&bytes).await.unwrap();
        }

        fs::create_dir_all(baseline.root_path().parent().unwrap()).unwrap();
        fs::write(baseline.root_path(), nodes.root().hex().as_bytes()).unwrap();
        fs::write(baseline.version_path(), Key::new(version).hex().as_bytes()).unwrap();

        assert_eq!(baseline.root().unwrap(), Some(nodes.root()));
        assert_eq!(baseline.version(), Some(version));
        assert_eq!(baseline.structure(&store).await.unwrap(), Some(structure()));
        assert!(fs::metadata(baseline.record_path()).is_ok());
    }
}
