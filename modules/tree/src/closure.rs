//! The store keys a version's chain names, and whether the index and the store hold all of them.
//!
//! A version is only a meaning once what it stored is in the store that names it. A tree version
//! names positions whose chains are as much a part of what it stands on as its own nodes: a pin
//! whose version or content is absent would leave the tree naming something nobody can reach. The
//! walk here answers both callers: the plan that decides what an upload carries, and the Vault
//! that refuses a tree version it cannot ground.

use std::collections::BTreeSet;

use rorolala_errors::Failure as _;
use rorolala_storage::{Blake3Hash, Key, StorageSet};
use rorolala_vcs::{VCSIndex, VCSIndexObject, VCSIndexReadingError, Variant, Version};

use crate::node::TreeReader;

/// What a tree version stands on that the index or the store does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// A version in the chain, or its variant, is not in the index.
    Version(Blake3Hash),
    /// A key the chain names is not in the store.
    Content(Key),
}

/// Every store key the chain from `version` back to its root names, head first.
///
/// A version is only a meaning once what it stored is in the store that names it, so what a run has
/// to carry for a version is not one content but the whole chain the version stands on. A run that
/// named only the top of a chain left every version below it a name in the Layout with no content
/// behind it: the version crossed, nothing it stored did, and nothing said so.
///
/// A tree version's storage key is its structure, and the structure names the description and every
/// file's content. `expand_all` asks for those on every version of the chain, which is what an upload
/// needs: a version below the head is exactly what a new Workspace reaches for when it moves a pointer
/// back. A pull expands only the head, because a version below it can ask for its inside when it is
/// reached, and fetching every tree's history to move one pointer would carry work nobody asked for.
///
/// A position inside a tree pins a version of its own, and the tree names that version as surely as
/// it names a file: its chain is walked here too, and a position that pins a tree walks the nodes and
/// the content its projection holds. One set of names answers the whole walk, so a position that
/// points back at a tree already seen names nothing new.
///
/// A version the index does not hold ends the walk, a chain the index cannot read is one it cannot
/// name content for, and guessing past it would name content no version is known to want.
///
/// # Errors
///
/// Returns a message when the index could not be read.
pub async fn closure_store_keys(
    index: &VCSIndex,
    store: Option<&StorageSet>,
    version: &Blake3Hash,
    expand_all: bool,
) -> Result<Vec<Key>, String> {
    let mut collected = Collected::default();
    collected.chain(index, version, store, expand_all).await?;

    Ok(collected.keys)
}

/// What `version` stands on that the index or the store does not hold, or `None` when the whole
/// closure is there.
///
/// The walk follows every version from `version` to its root, and every tree structure it expands
/// to the versions its positions pin. A version or variant the index does not hold is
/// [`Missing::Version`], and a key the walk names that the store does not hold is
/// [`Missing::Content`]. A tree version is only grounded when every position it pins can be read
/// back: publishing a pin whose chain or content is absent leaves the Vault naming a version
/// nobody can reach.
///
/// # Errors
///
/// Returns a message when the index or the store could not be read.
pub async fn grounded(
    index: &VCSIndex,
    store: &StorageSet,
    version: &Blake3Hash,
) -> Result<Option<Missing>, String> {
    let mut collected = Collected::default();
    collected.chain(index, version, Some(store), true).await?;

    if let Some(missing) = collected.missing {
        return Ok(Some(Missing::Version(missing)));
    }

    let presence = store
        .contains_keys(&collected.keys)
        .await
        .map_err(|error| error.to_string())?;
    for (at, key) in collected.keys.iter().enumerate() {
        if !presence.held(at) {
            return Ok(Some(Missing::Content(*key)));
        }
    }

    Ok(None)
}

/// What one walk already named, so a name reached twice is asked for once and a position that
/// points back at a tree already seen stops rather than walking for ever.
#[derive(Default)]
struct Collected {
    /// The keys, in the order they were reached.
    keys: Vec<Key>,
    /// The content keys already pushed.
    seen_keys: BTreeSet<Key>,
    /// The versions already walked.
    seen_versions: BTreeSet<Blake3Hash>,
    /// The first version whose index object was absent, when the walk passed one.
    missing: Option<Blake3Hash>,
}

impl Collected {
    /// Every key the chain from `head` back to its root names, and the inside of what it stores when
    /// `expand_all` or the walk is at `head` itself.
    ///
    /// # Errors
    ///
    /// Returns a message when the index could not be read.
    async fn chain(
        &mut self,
        index: &VCSIndex,
        head: &Blake3Hash,
        store: Option<&StorageSet>,
        expand_all: bool,
    ) -> Result<(), String> {
        let mut at = *head;

        while self.seen_versions.insert(at) {
            let Some(found) = read_version(index, &at).await? else {
                self.missing.get_or_insert(at);
                break;
            };
            if found.is_root() {
                break;
            }

            let Some(variant) = read_variant(index, found.variant()).await? else {
                self.missing.get_or_insert(at);
                break;
            };

            let key = Key::new(*variant.storage_hash());
            if self.seen_keys.insert(key) {
                self.keys.push(key);
            }

            if (expand_all || at == *head)
                && let Some(store) = store
            {
                self.tree(store, key, index, expand_all).await?;
            }

            let base = *variant.base_version();
            if base == [0_u8; 32] {
                break;
            }

            at = base;
        }

        Ok(())
    }

    /// The nodes of the tree stored under `root`, and everything the structure they make names.
    ///
    /// A position in the structure pins a version of its own, so its chain is walked here: what that
    /// chain stores, and what a position pinning a tree projects to, is content this tree names as
    /// surely as the files it holds outright.
    ///
    /// # Errors
    ///
    /// Returns a message when the index could not be read.
    async fn tree(
        &mut self,
        store: &StorageSet,
        root: Key,
        index: &VCSIndex,
        expand_all: bool,
    ) -> Result<(), String> {
        // A tree is the nodes it is made of: the root is the storage key the version names, and
        // every node below it is kept as a tree entry in the store it is pushed to. A position
        // pinning a tree projects to nodes of its own, which `node_keys` walks the same way.
        let reader = TreeReader::new(store, root);

        if let Ok(nodes) = reader.node_keys().await {
            for node in nodes {
                if self.seen_keys.insert(node) {
                    self.keys.push(node);
                }
            }
        }

        let Ok(structure) = reader.structure().await else {
            // Content that is not a tree names nothing inside it, which is how a file's key answers.
            return Ok(());
        };

        for inside in structure.content_keys() {
            if self.seen_keys.insert(inside) {
                self.keys.push(inside);
            }
        }

        for entry in structure.entries() {
            let Some(record) = entry.record() else {
                continue;
            };

            // The two readings are each other's inside, so the call is pinned: the future a chain
            // stands on is not a size a build can take without indirection.
            Box::pin(self.chain(index, &record.version(), Some(store), expand_all)).await?;
        }

        Ok(())
    }
}

/// The version the index holds under `digest`, or nothing when it holds none.
async fn read_version(index: &VCSIndex, digest: &Blake3Hash) -> Result<Option<Version>, String> {
    match index.read(Key::new(*digest)).await {
        Ok(VCSIndexObject::Version(version)) => Ok(Some(version)),
        Ok(_) | Err(VCSIndexReadingError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.reason()),
    }
}

/// The variant the index holds under `digest`, or nothing when it holds none.
async fn read_variant(index: &VCSIndex, digest: &Blake3Hash) -> Result<Option<Variant>, String> {
    match index.read(Key::new(*digest)).await {
        Ok(VCSIndexObject::Variant(variant)) => Ok(Some(variant)),
        Ok(_) | Err(VCSIndexReadingError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.reason()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::str::FromStr as _;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::MutableData;
    use rorolala_storage::{Codec, Key, RorolalaStorage, StorageSet};
    use rorolala_vcs::{ComputeBlake3 as _, VCSIndex, Variant, Version};
    use uuid::Uuid;

    use super::{Missing, grounded};
    use crate::node::TreeNodes;
    use crate::structure::{EntryRecord, FileMode, TreeEntry, TreeStructure};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rola-tree-closure-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");

        dir
    }

    /// Writes `variant` and the version made of it down, answering the version's hex and value.
    fn record(index: &VCSIndex, variant: &Variant) -> (String, Version) {
        let version = variant.new_version();

        index
            .write_variant(variant)
            .expect("the variant is written");
        let hex = index
            .write_version(&version)
            .expect("the version is written");

        (hex, version)
    }

    fn digest(hex: &str) -> [u8; 32] {
        *Key::from_str(hex)
            .expect("a version reads as a key")
            .digest()
    }

    /// A position record pinning the version `hex` and projecting to `projection`.
    fn pin(hex: &str, projection: Key) -> EntryRecord {
        let data = MutableData::new(None, digest(hex), String::new());

        EntryRecord::of(Uuid::from_u128(1), &data, projection).expect("a position record")
    }

    /// An index and a store of their own, with the root version written.
    struct Ground {
        dir: PathBuf,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
    }

    impl Ground {
        fn new(label: &str) -> Self {
            let dir = scratch(label);
            let index = VCSIndex::create(dir.join(".rola/index"));
            let store = StorageSet::sole(RorolalaStorage::create(dir.join(".rola/storage")));
            let runtime = tokio::runtime::Runtime::new().expect("a runtime");
            runtime
                .block_on(index.write(Version::root()))
                .expect("the root version");

            Self {
                dir,
                index,
                store,
                runtime,
            }
        }

        /// Writes a tree holding a file of its own and a position pinning `hex` and projecting to
        /// `projection`, and answers the tree version's digest.
        fn tree_pinning(&self, hex: &str, projection: Key) -> [u8; 32] {
            let own = self
                .runtime
                .block_on(self.store.write_object(b"the tree's own file", Codec::Raw))
                .expect("an own file");
            let structure = TreeStructure::build(
                None,
                [
                    TreeEntry::file("a.psd", FileMode::Regular, own),
                    TreeEntry::entry("held.psd", pin(hex, projection)),
                ],
            )
            .expect("a structure");
            let nodes = TreeNodes::from_structure(&structure).expect("the nodes");
            for (_, bytes) in nodes.encoded() {
                self.runtime
                    .block_on(self.store.write_tree(&bytes))
                    .expect("a node");
            }

            let (tree_hex, _) = record(
                &self.index,
                &Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
            );

            digest(&tree_hex)
        }

        fn grounded(&self, version: &[u8; 32]) -> Option<Missing> {
            self.runtime
                .block_on(grounded(&self.index, &self.store, version))
                .expect("the readings succeed")
        }
    }

    impl Drop for Ground {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn pinned_content(ground: &Ground) -> Key {
        ground
            .runtime
            .block_on(ground.store.write_object(b"the pinned file", Codec::Raw))
            .expect("a pinned file")
    }

    /// A complete tree version and the chain its position pins ground cleanly.
    #[test]
    fn a_complete_tree_and_its_positions_are_grounded() {
        let ground = Ground::new("complete");
        let content = pinned_content(&ground);
        let variant = Version::root().new_variant(*content.digest(), [0; 32], [0; 32]);
        let (hex, _) = record(&ground.index, &variant);
        let tree = ground.tree_pinning(&hex, content);

        assert_eq!(ground.grounded(&tree), None);
    }

    /// A position whose version the index does not hold leaves the tree ungrounded.
    #[test]
    fn a_position_version_missing_from_the_index_is_reported() {
        let ground = Ground::new("missing-version");
        let content = pinned_content(&ground);
        let variant = Version::root().new_variant(*content.digest(), [0; 32], [0; 32]);
        let version = variant.new_version();
        let hex = Key::new(version.compute_blake3()).hex();
        let tree = ground.tree_pinning(&hex, content);

        assert!(
            matches!(ground.grounded(&tree), Some(Missing::Version(_))),
            "a version the index does not hold is missing"
        );
    }

    /// A position whose variant the index does not hold leaves the tree ungrounded.
    #[test]
    fn a_position_variant_missing_from_the_index_is_reported() {
        let ground = Ground::new("missing-variant");
        let content = pinned_content(&ground);
        let variant = Version::root().new_variant(*content.digest(), [0; 32], [0; 32]);
        let version = variant.new_version();
        let hex = ground
            .index
            .write_version(&version)
            .expect("a lone version");
        let tree = ground.tree_pinning(&hex, content);

        assert!(
            matches!(ground.grounded(&tree), Some(Missing::Version(_))),
            "a variant the index does not hold is missing"
        );
    }

    /// A position whose content key the store does not hold leaves the tree ungrounded.
    #[test]
    fn a_position_content_missing_from_the_store_is_reported() {
        let ground = Ground::new("missing-content");
        let absent = Key::new([77_u8; 32]);
        let variant = Version::root().new_variant(*absent.digest(), [0; 32], [0; 32]);
        let (hex, _) = record(&ground.index, &variant);
        let tree = ground.tree_pinning(&hex, absent);

        assert_eq!(ground.grounded(&tree), Some(Missing::Content(absent)));
    }
}
