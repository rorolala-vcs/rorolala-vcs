//! The version control index: where a run's variants and versions are kept.
//!
//! The index is a store of its own, kept in a directory of its own and addressed by the same
//! kind of key a store is, but it is not the store: what it holds are the index objects the
//! version control logic works in, not the content a project is made of. It implements the two
//! storage traits so that the transfer two ends speak is the same one, and reuses storage's
//! framing, keys and pack directories rather than growing a second of each.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;
use std::sync::atomic::{AtomicU64, Ordering};

use rorolala_storage::{
    Blake3Hash, Codec, FRAME_HEADER_LEN, FRAME_VERSION, Frame, Layout, LockError, Lockable,
    LockingGuard,
};
use rorolala_utils_constants::{
    LOCK_FILE, VAULT_CONFIG_PATH, VAULT_INDEX_DIR, WORKSPACE_DATA_DIR, WORKSPACE_INDEX_DIR,
};
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate, LocateHelper};
use serde::Serialize;

use crate::error::{
    ParseVCSIndexObjectError, VCSIndexError, VCSIndexReadingError, VCSIndexWritingError,
};
use crate::view;
use crate::{Creator, Hash, Message, Variant, Version};

mod backend;
mod object;
mod pack;

pub use object::{VCSIndexKind, VCSWrite};
use pack::Source;
pub use pack::{CollectPlan, CollectReport, VCSIndexBatch};

// The laying-out and the collecting say their work through a `Progress`, so the type a caller
// hands in is named here rather than making a caller reach into the crate it comes from.
pub use rorolala_utils_progress::Progress;

/// The directory loose objects are kept under, inside an index.
const OBJECTS_DIR: &str = "obj";

/// How many hex characters of a key name its first directory level.
const SLICE_FIRST: usize = 2;

/// How many hex characters of a key name its second directory level.
const SLICE_SECOND: usize = 2;

/// The suffix a temporary file's name ends in.
const TEMPORARY_SUFFIX: &str = ".tmp";

/// How many bytes of an entry are read to learn what kind it is: its frame, and the first byte
/// behind it.
const KIND_HEAD: u64 = FRAME_HEADER_LEN as u64 + 1;

/// The Rorolala version control index
///
/// Records every index object of the version control system, to be queried and read.
///
/// It is the index directory of whichever the run is inside, a Vault's or a Workspace's,
/// so locating one is locating that directory, not the Vault or Workspace that holds it.
#[lazyffi(export = RolaVCSIndex)]
#[derive(Default, Clone)]
pub struct VCSIndex {
    /// The directory this index keeps its files in
    path: PathBuf,
}

/// Locates the [`VCSIndex`] the given directory is inside
///
/// Starting at `index_dir`, this walks up the directory tree looking for the marker that
/// makes a directory a Vault or a Workspace, and answers with the index directory that
/// marker names; see [`Locate::locate`]. `None` if neither is found all the way up.
#[must_use]
#[lazyffi(export = rola_vcs_index_locate)]
pub fn locate_vcs_index(index_dir: &Path) -> Option<VCSIndex> {
    VCSIndex::locate(index_dir)
}

impl Locate for VCSIndex {
    /// Finds the index directory of the nearest Vault or Workspace above `cwd`.
    ///
    /// It is one walk up the tree, not two: whichever marker is nearer is the one the run
    /// is inside, so a Workspace nested in a Vault is the Workspace's index. Where a single
    /// directory is both, it holds `vault.toml` and `.rola`, the Workspace is taken: its data
    /// directory is where the work recorded there is read from, and a Vault at the same root
    /// would put the index of that work in the work tree itself.
    fn locate(cwd: &Path) -> Option<Self> {
        let root = cwd.locate(|dir| {
            dir.join(VAULT_CONFIG_PATH).exists() || dir.join(WORKSPACE_DATA_DIR).is_dir()
        })?;

        // A Vault keeps its index at its root; a Workspace keeps it inside its data
        // directory. The path is walked back into the shape it names, so the `./` the
        // layout writes is not left in the middle of a path a reader is shown.
        let layout = if root.join(WORKSPACE_DATA_DIR).is_dir() {
            WORKSPACE_INDEX_DIR
        } else {
            VAULT_INDEX_DIR
        };

        Some(Self {
            path: root.join(layout).components().collect(),
        })
    }

    fn get_root(&self) -> &Path {
        self.path.as_path()
    }
}

impl Lockable for VCSIndex {
    /// The lock sits at the index's root, beside the objects it guards.
    ///
    /// An index is one place whether it is reached through a Vault or a Workspace, so there is one
    /// lock for it either way, and a run that holds it through a Vault holds it against a run that
    /// reached the same index directly.
    fn lock_path(&self) -> PathBuf {
        self.path.join(LOCK_FILE)
    }

    async fn lock(&self) -> Result<LockingGuard<Self>, LockError> {
        LockingGuard::acquire(self.clone(), self.lock_path()).await
    }
}

/// An object a version control index holds
///
/// The kinds of object an index can store.
#[lazyffi(export = RolaVCSIndexObject)]
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub enum VCSIndexObject {
    /// A Variant object
    Variant(Variant),
    /// A Version object
    Version(Version),
    /// A Creator object
    Creator(Creator),
    /// A Message object
    Message(Message),
}

#[lazyffi(export = rola_vcs_index_object_)]
impl VCSIndexObject {
    /// The Variant this object is, or an error if it is not one
    ///
    /// # Errors
    ///
    /// Returns [`ParseVCSIndexObjectError::ExpectVariant`] if this object is another kind.
    #[lazyffi(export = rola_vcs_index_object_variant_read)]
    pub fn expect_variant(self) -> Result<Variant, ParseVCSIndexObjectError> {
        match self {
            Self::Variant(variant) => Ok(variant),
            _ => Err(ParseVCSIndexObjectError::ExpectVariant),
        }
    }

    /// The Version this object is, or an error if it is not one
    ///
    /// # Errors
    ///
    /// Returns [`ParseVCSIndexObjectError::ExpectVersion`] if this object is another kind.
    #[lazyffi(export = rola_vcs_index_object_version_read)]
    pub fn expect_version(self) -> Result<Version, ParseVCSIndexObjectError> {
        match self {
            Self::Version(version) => Ok(version),
            _ => Err(ParseVCSIndexObjectError::ExpectVersion),
        }
    }

    /// The Creator this object is, or an error if it is not one
    ///
    /// # Errors
    ///
    /// Returns [`ParseVCSIndexObjectError::ExpectCreator`] if this object is another kind.
    #[lazyffi(export = rola_vcs_index_object_creator_read)]
    pub fn expect_creator(self) -> Result<Creator, ParseVCSIndexObjectError> {
        match self {
            Self::Creator(creator) => Ok(creator),
            _ => Err(ParseVCSIndexObjectError::ExpectCreator),
        }
    }

    /// The Message this object is, or an error if it is not one
    ///
    /// # Errors
    ///
    /// Returns [`ParseVCSIndexObjectError::ExpectMessage`] if this object is another kind.
    #[lazyffi(export = rola_vcs_index_object_message_read)]
    pub fn expect_message(self) -> Result<Message, ParseVCSIndexObjectError> {
        match self {
            Self::Message(message) => Ok(message),
            _ => Err(ParseVCSIndexObjectError::ExpectMessage),
        }
    }

    /// Whether this object is a Variant
    #[must_use]
    #[lazyffi(export = rola_vcs_index_object_is_variant)]
    pub fn is_variant(self) -> bool {
        matches!(self, Self::Variant(_))
    }

    /// Whether this object is a Version
    #[must_use]
    #[lazyffi(export = rola_vcs_index_object_is_version)]
    pub fn is_version(self) -> bool {
        matches!(self, Self::Version(_))
    }

    /// Whether this object is a Creator
    #[must_use]
    #[lazyffi(export = rola_vcs_index_object_is_creator)]
    pub fn is_creator(self) -> bool {
        matches!(self, Self::Creator(_))
    }

    /// Whether this object is a Message
    #[must_use]
    #[lazyffi(export = rola_vcs_index_object_is_message)]
    pub fn is_message(self) -> bool {
        matches!(self, Self::Message(_))
    }
}

impl TryInto<Variant> for VCSIndexObject {
    type Error = ParseVCSIndexObjectError;

    fn try_into(self) -> Result<Variant, Self::Error> {
        self.expect_variant()
    }
}

impl TryInto<Version> for VCSIndexObject {
    type Error = ParseVCSIndexObjectError;

    fn try_into(self) -> Result<Version, Self::Error> {
        self.expect_version()
    }
}

impl From<Variant> for VCSIndexObject {
    fn from(variant: Variant) -> Self {
        Self::Variant(variant)
    }
}

impl From<Version> for VCSIndexObject {
    fn from(version: Version) -> Self {
        Self::Version(version)
    }
}

impl TryInto<Creator> for VCSIndexObject {
    type Error = ParseVCSIndexObjectError;

    fn try_into(self) -> Result<Creator, Self::Error> {
        self.expect_creator()
    }
}

impl TryInto<Message> for VCSIndexObject {
    type Error = ParseVCSIndexObjectError;

    fn try_into(self) -> Result<Message, Self::Error> {
        self.expect_message()
    }
}

impl From<Creator> for VCSIndexObject {
    fn from(creator: Creator) -> Self {
        Self::Creator(creator)
    }
}

impl From<Message> for VCSIndexObject {
    fn from(message: Message) -> Self {
        Self::Message(message)
    }
}

impl VCSIndex {
    /// The index rooted at `root`, if a directory of objects is there.
    ///
    /// Nothing is made: this only reads whether the directory is an index already.
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Option<Self> {
        let root = root.into();

        root.join(OBJECTS_DIR)
            .is_dir()
            .then_some(Self { path: root })
    }

    /// Makes the index rooted at `root`: somewhere for its loose objects to go.
    ///
    /// A Vault or a Workspace makes its own index when it is made, so this is for a caller that
    /// has a directory and wants one to be an index. The pack directory is made when the first
    /// pack is, so nothing else is laid down here.
    #[must_use]
    pub fn create(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let _ = std::fs::create_dir_all(root.join(OBJECTS_DIR));

        Self { path: root }
    }
}

impl VCSIndex {
    /// Writes `object` into the index, answering with the key it is stored under.
    ///
    /// The key is the object's own hash, so writing the same object twice stores it once and
    /// answers with the same key either time.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexWritingError`] if the index cannot be written to.
    pub async fn write<W: VCSWrite>(&self, object: W) -> Result<Hash, VCSIndexWritingError> {
        self.write_object_held(object).await.map_err(Into::into)
    }

    /// Reads the object stored under `key`, whichever kind it is.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError::NotFound`] if nothing is stored under `key`,
    /// [`VCSIndexReadingError::Malformed`] if what is stored is not an index object this build
    /// knows, [`VCSIndexReadingError::Corrupt`] if what came back does not hash to `key`, and
    /// [`VCSIndexReadingError::Io`] if the index itself fails.
    pub async fn read(&self, key: Hash) -> Result<VCSIndexObject, VCSIndexReadingError> {
        self.read_object_typed(key).await.map_err(Into::into)
    }

    /// Writes `object` and answers with its key, or why the index could not take it.
    async fn write_object_held<W: VCSWrite>(&self, object: W) -> Result<Hash, VCSIndexError> {
        let key = object.hash();
        self.write_object(&key, &object.encode(), Codec::Raw)
            .await?;

        Ok(key)
    }

    /// Reads the object under `key`, as the kind it is.
    ///
    /// The object is checked against the key by [`read_object_checked`](Self::read_object_checked),
    /// which every read goes through, and the object that check decoded is the one answered with,
    /// so a chain of reads does not pay for the same decode twice.
    async fn read_object_typed(&self, key: Hash) -> Result<VCSIndexObject, VCSIndexError> {
        self.read_object_checked(&key)
            .await
            .map(|(_, object)| object)
    }

    /// The number of `version` in its chain, worked out by tracing back to the root
    ///
    /// A number is derived rather than stored, so this is what a read leaves for the caller to
    /// ask: the chain is walked one link at a time, the version's variant, that variant's base
    /// version, and so on, until the root, which is one before the first version. It costs a read
    /// per link, so it is meant to be asked once and kept rather than in a loop.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if a link in the chain cannot be read or does not read as
    /// the kind it should be.
    pub async fn version_num(&self, version: &Version) -> Result<u64, VCSIndexReadingError> {
        self.trace_version(version).await.map_err(Into::into)
    }

    /// The number of the Version `variant` is based on
    ///
    /// A variant's number is the number of its base version, so this is the same trace stopped one
    /// link short; see [`version_num`](Self::version_num).
    ///
    /// # Errors
    ///
    /// As [`version_num`](Self::version_num).
    pub async fn variant_num(&self, variant: &Variant) -> Result<u64, VCSIndexReadingError> {
        let base = self
            .read_object_typed(Hash::new(*variant.base_version()))
            .await
            .and_then(expect_version)
            .map_err(VCSIndexReadingError::from)?;

        self.version_num(&base).await
    }

    /// Walks the chain back from `version` to the root, counting the links.
    async fn trace_version(&self, version: &Version) -> Result<u64, VCSIndexError> {
        let mut steps = 0_u64;
        let mut current = version.clone();

        while !current.is_root() {
            let variant = self
                .read_object_typed(Hash::new(*current.variant()))
                .await
                .and_then(expect_variant)?;
            current = self
                .read_object_typed(Hash::new(*variant.base_version()))
                .await
                .and_then(expect_version)?;
            steps = steps.wrapping_add(1);
        }

        // The root is one before the first version, so a chain of `n` links past it is numbered
        // `n - 1`: the first version a file has is numbered from nothing.
        Ok(steps.wrapping_sub(1))
    }

    /// Every object the index holds, with the key it is held under, in key order
    ///
    /// Each object is read whole, so this costs a read per object, which is what a listing is.
    /// The kinds are not told apart here: what a caller does with an object is the caller's.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if the keys cannot be listed or an object cannot be read.
    pub async fn read_objects(&self) -> Result<Vec<(Hash, VCSIndexObject)>, VCSIndexReadingError> {
        let keys = self
            .list_object_keys()
            .await
            .map_err(VCSIndexReadingError::from)?;

        let mut objects = Vec::with_capacity(keys.len());
        for key in keys {
            objects.push((key, self.read(key).await?));
        }

        Ok(objects)
    }

    /// The storage hash every Variant in the index names, in the order the keys are held in.
    ///
    /// This is a scan rather than a listing: what is wanted is which content the index points at,
    /// so an object of another kind is skipped as soon as the bytes say which kind it is, without
    /// being decoded. A Variant is decoded, since the hash is one of its fields, but the object is
    /// not checked against the key it is held under, unlike [`read`](Self::read): what is taken from
    /// it is which content it names, not the object itself.
    ///
    /// An index object is written whole and raw, so the kind is the first byte of the payload and
    /// the same scan costs one read per object. A frame written by some other codec is decoded
    /// first, since only the plain payload leads with the kind.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if the keys cannot be listed, an entry is not framed the way
    /// this build writes an index object, or a Variant does not decode.
    pub async fn variant_storage_hashes(&self) -> Result<Vec<Blake3Hash>, VCSIndexReadingError> {
        let keys = self.list_object_keys().await?;

        let mut hashes = Vec::new();
        for key in keys {
            // A key a pack names but whose pack is gone is held and not producible, which is the
            // same answer as an object that was never written: nothing is read out of it.
            let Some(bytes) = self.entry_bytes(&key).await? else {
                continue;
            };
            let (frame, header) = Frame::decode(&bytes).map_err(VCSIndexError::from)?;
            if frame.layout != Layout::Single {
                return Err(VCSIndexError::Malformed.into());
            }

            let payload = bytes.get(header..).ok_or(VCSIndexError::Malformed)?;
            let plain = if frame.codec == Codec::Raw {
                Cow::Borrowed(payload)
            } else {
                let plain_len =
                    usize::try_from(frame.plain_len).map_err(|_| VCSIndexError::Malformed)?;
                let plain = frame
                    .codec
                    .decode(payload, plain_len)
                    .map_err(VCSIndexError::from)?;

                Cow::Owned(plain)
            };

            if plain.first() != Some(&VCSIndexKind::Variant.id()) {
                continue;
            }

            // The bytes lead with the kind, and it was just read as the Variant's, so what decodes
            // is a Variant: one that is not is a kind byte this scan no longer understands, and
            // nothing is named for it rather than the whole scan failing.
            if let VCSIndexObject::Variant(variant) = VCSIndexObject::decode(&plain)? {
                hashes.push(*variant.storage_hash());
            }
        }

        Ok(hashes)
    }

    /// Every key the index holds an object under, loose or in a pack
    ///
    /// This is what a caller that has to know what the index holds, without reading any of it,
    /// asks: the keys alone, which the pack index and the loose tree name without an object being
    /// read. It is the cheap half of a listing, and what a reader compares against to see whether
    /// something built from the index still describes it.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if the keys cannot be listed.
    pub async fn object_keys(&self) -> Result<Vec<Hash>, VCSIndexReadingError> {
        self.list_object_keys().await.map_err(Into::into)
    }

    /// Where the object stored under `key` sits, once it is loose.
    ///
    /// The digest is sharded two levels deep, the way a store's is, so no directory collects
    /// an unbounded number of entries.
    fn object_path(&self, key: &Hash) -> PathBuf {
        let hex = key.hex();

        self.path
            .join(OBJECTS_DIR)
            .join(&hex[..SLICE_FIRST])
            .join(&hex[SLICE_FIRST..SLICE_FIRST + SLICE_SECOND])
            .join(&hex)
    }

    /// Writes `plain` as the object stored under `key`, if it is not held already.
    ///
    /// The key is the object's own hash, so an object that is already held is the very object
    /// in hand and writing it again would only put a second copy beside the first.
    ///
    /// What is there is taken as whole: an existing object is not read and hashed back before a
    /// write is skipped, so damage is found on the read that asks for it rather than repaired here,
    /// see [`RorolalaStorage::write_object`](rorolala_storage::RorolalaStorage::write_object) for
    /// the same bargain. A path that is not a file is not an object, so a directory where one belongs
    /// makes the write go ahead and fail rather than be skipped.
    pub(crate) async fn write_object(
        &self,
        key: &Hash,
        plain: &[u8],
        codec: Codec,
    ) -> Result<(), VCSIndexError> {
        if self.holds_object(key).await? {
            return Ok(());
        }

        let frame = Frame {
            version: FRAME_VERSION,
            codec,
            layout: Layout::Single,
            plain_len: plain.len() as u64,
        };
        let bytes = codec.encode(plain)?;

        self.write_entry(&self.object_path(key), &frame, &bytes)
            .await
    }

    /// The object stored under `key`, framed as this build writes it.
    ///
    /// The object is checked against the key it was read under before it is handed back: a key is
    /// an object's own hash, so bytes that do not hash to it are not the object that was asked for,
    /// however well they frame and decode. The check belongs here, on the one read every path goes
    /// through, rather than on the callers that happen to remember it.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::NotFound`] if nothing is stored under `key`,
    /// [`VCSIndexError::Malformed`] if what is there does not read as an object, and
    /// [`VCSIndexError::Corrupt`] if what came back does not hash to `key`.
    pub(crate) async fn read_object(&self, key: &Hash) -> Result<Vec<u8>, VCSIndexError> {
        self.read_object_checked(key).await.map(|(plain, _)| plain)
    }

    /// The object stored under `key`, as the bytes it is kept as and as the kind they name.
    ///
    /// The key is checked here, once, and both readings are answered from the same decode: a typed
    /// read used to decode the object again after this had already decoded it to check it, which is
    /// two decodes of every object a chain walk asks for. What is left in the two callers is naming
    /// which of the two they want.
    async fn read_object_checked(
        &self,
        key: &Hash,
    ) -> Result<(Vec<u8>, VCSIndexObject), VCSIndexError> {
        let bytes = self
            .entry_bytes(key)
            .await?
            .ok_or(VCSIndexError::NotFound(*key))?;
        let (frame, header) = Frame::decode(&bytes)?;

        // An index object is stored whole: it is never cut, so a frame that says otherwise is
        // not one this build wrote.
        if frame.layout != Layout::Single {
            return Err(VCSIndexError::Malformed);
        }

        let payload = bytes.get(header..).ok_or(VCSIndexError::Malformed)?;
        let plain_len = usize::try_from(frame.plain_len).map_err(|_| VCSIndexError::Malformed)?;
        let plain = frame.codec.decode(payload, plain_len)?;
        let object = VCSIndexObject::decode(&plain)?;

        if object.hash() != *key {
            return Err(VCSIndexError::Corrupt(*key));
        }

        Ok((plain, object))
    }

    /// Whether an object is stored under `key`, loose or in a pack.
    ///
    /// A packed object is held when a pack's index names it, whether or not the pack's file is still
    /// there: the index is what a lookup reads, and a pack that has gone is found on the read rather
    /// than here. See [`StorageBackend::contains_keys`](rorolala_storage::StorageBackend::contains_keys).
    ///
    /// A loose object is held when there is a file at its path. A directory where one belongs is not
    /// an object, the same rule [`write_object`](Self::write_object) goes by, so the two do not
    /// disagree about what the index holds.
    pub(crate) async fn holds_object(&self, key: &Hash) -> Result<bool, VCSIndexError> {
        match tokio::fs::metadata(self.object_path(key)).await {
            Ok(metadata) if metadata.is_file() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        Ok(self.find_packed(key).await?.is_some())
    }

    /// Every key the index holds an object under, loose or in a pack.
    ///
    /// A pack whose index does not read is skipped rather than failing the whole listing: one index
    /// gone wrong must not hide every other pack, and what the store holds is what can be found. It
    /// is not skipped silently, [`broken_packs`](Self::broken_packs) is where it is reported, which
    /// is what keeps a pack a listing cannot see from disappearing without a word.
    pub(crate) async fn list_object_keys(&self) -> Result<Vec<Hash>, VCSIndexError> {
        let mut keys = BTreeSet::new();
        collect(&self.path.join(OBJECTS_DIR), &mut keys).await?;

        // A pack holds objects too, so what a caller listing the index wants is every key in it
        // whichever way the object happens to be kept.
        for index in self.packs().await? {
            match self.read_pack_index(index).await {
                Ok(Some(directory)) => {
                    for entry in directory.entries() {
                        keys.insert(entry.key());
                    }
                }
                // An index that does not decode is one nothing can be found in; `broken_packs`
                // names it. A pack taken away between the scan and the read holds nothing, which is
                // the same answer as an index that was never there.
                Ok(None) | Err(VCSIndexError::Malformed) => {}
                Err(VCSIndexError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }

        Ok(keys.into_iter().collect())
    }

    /// Drops the object stored under `key`, loose and in a pack.
    ///
    /// Every representation is dropped rather than the first one found: an entry can be loose and
    /// packed at once, an old pack beside a later loose write, and a removal that answered `Ok`
    /// while a copy was still readable would be saying it had taken away what it had not. The loose
    /// file goes first, then the packs are asked; `NotFound` from either only says that way of
    /// keeping the object was not there.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::NotFound`] if nothing is stored under `key`.
    pub(crate) async fn remove_object(&self, key: &Hash) -> Result<(), VCSIndexError> {
        let mut found = false;

        match tokio::fs::remove_file(self.object_path(key)).await {
            Ok(()) => found = true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        // Nothing may be loose under the key, and a pack may still name it, so the pack is asked
        // whichever the loose tree said. Taking it out of a pack fails with `NotFound` when there is
        // no packed copy, which is one more way of not being there rather than a failure.
        match self.remove_object_packed(key).await {
            Ok(()) => found = true,
            Err(VCSIndexError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }

        if found {
            Ok(())
        } else {
            Err(VCSIndexError::NotFound(*key))
        }
    }

    /// The framed bytes of the entry stored under `key`, loose or in a pack, or `None` when there
    /// is none.
    ///
    /// A pack that its index names but that is not there is answered as `None` rather than as a
    /// failure: nothing can be read out of a pack that has gone, which is the same answer as a pack
    /// that was never there. The key is still *held*, an index record is what held means, see
    /// [`StorageBackend::contains_keys`](rorolala_storage::StorageBackend::contains_keys), so this
    /// is where "held but not producible" is turned into the `None` a caller can act on.
    async fn entry_bytes(&self, key: &Hash) -> Result<Option<Vec<u8>>, VCSIndexError> {
        if let Some(bytes) = self.read_entry(key).await? {
            return Ok(Some(bytes));
        }

        match self.find_packed(key).await? {
            Some(source) => match self.read_source(&source).await {
                Ok(bytes) => Ok(Some(bytes)),
                Err(VCSIndexError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    Ok(None)
                }
                Err(error) => Err(error),
            },
            None => Ok(None),
        }
    }

    /// Writes an entry, its frame and its payload, where `path` says.
    ///
    /// It is written beside where it belongs and moved into place, so a write that is cut
    /// short leaves the index as it was rather than one holding half an entry.
    async fn write_entry(
        &self,
        path: &Path,
        frame: &Frame,
        payload: &[u8],
    ) -> Result<(), VCSIndexError> {
        use tokio::io::AsyncWriteExt as _;

        let parent = path.parent().ok_or(VCSIndexError::Malformed)?;
        tokio::fs::create_dir_all(parent).await?;

        // The frame and the payload are written one after the other rather than joined into one
        // buffer first: index objects are small, but there is no reason for a copy of one to exist
        // only to put a header in front of it. The flush completes the write that tokio's file has
        // taken but not yet landed and closes the handle, so what the rename moves is the whole
        // entry, see `RorolalaStorage::write_entry` for the same rule.
        let temporary = temporary_beside(path)?;
        let mut file = tokio::fs::File::create(&temporary).await?;
        file.write_all(&frame.encode()).await?;
        file.write_all(payload).await?;
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&temporary, path).await?;

        Ok(())
    }

    /// The bytes of the entry stored under `key`, or `None` when there is none.
    async fn read_entry(&self, key: &Hash) -> Result<Option<Vec<u8>>, VCSIndexError> {
        match tokio::fs::read(self.object_path(key)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The kind the object stored under `key` is, or `None` when nothing is stored under it.
    ///
    /// It is what a listing that filters by kind needs, and a read would answer with the whole
    /// object: what tells a variant from a version is the first byte of the payload, right behind the
    /// frame, so only that much of the entry is read, one short read out of a pack rather than the
    /// entry's worth of bytes, its decode and its hash check.
    ///
    /// An entry written under a codec other than raw is the one case that has to be read whole: what
    /// kind it is then sits behind an encoding rather than at the front of it.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexError::Io`] if the index cannot be read, and [`VCSIndexError::Malformed`] if
    /// an entry that is there does not lead with a frame this build writes.
    pub async fn kind_of(&self, key: &Hash) -> Result<Option<VCSIndexKind>, VCSIndexError> {
        let Some(head) = self.entry_head(key).await? else {
            return Ok(None);
        };
        let (frame, header) = Frame::decode(&head)?;

        if frame.codec == Codec::Raw
            && let Some(&kind) = head.get(header)
        {
            return Ok(VCSIndexKind::from_id(kind));
        }

        let Some(bytes) = self.entry_bytes(key).await? else {
            return Ok(None);
        };
        let (frame, header) = Frame::decode(&bytes)?;
        let payload = bytes.get(header..).ok_or(VCSIndexError::Malformed)?;
        let plain_len = usize::try_from(frame.plain_len).map_err(|_| VCSIndexError::Malformed)?;
        let plain = frame.codec.decode(payload, plain_len)?;

        Ok(plain.first().copied().and_then(VCSIndexKind::from_id))
    }

    /// The first bytes of the entry stored under `key`, loose or in a pack, or `None` when there is
    /// none.
    async fn entry_head(&self, key: &Hash) -> Result<Option<Vec<u8>>, VCSIndexError> {
        if let Some(head) = self.read_entry_head(key).await? {
            return Ok(Some(head));
        }

        let Some(source @ Source::Packed(..)) = self.find_packed(key).await? else {
            return Ok(None);
        };
        let head = self.read_source_head(&source, KIND_HEAD).await?;

        Ok((!head.is_empty()).then_some(head))
    }

    /// The first bytes of the loose entry stored under `key`, or `None` when there is none.
    async fn read_entry_head(&self, key: &Hash) -> Result<Option<Vec<u8>>, VCSIndexError> {
        use tokio::io::AsyncReadExt as _;

        let mut file = match tokio::fs::File::open(self.object_path(key)).await {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };

        let mut head = vec![0_u8; usize::try_from(KIND_HEAD).unwrap_or(FRAME_HEADER_LEN + 1)];
        let mut read = 0;
        while read < head.len() {
            match file.read(&mut head[read..]).await? {
                0 => break,
                more => read += more,
            }
        }
        head.truncate(read);

        Ok(Some(head))
    }
}

#[lazyffi(export = rola_vcs_index_)]
impl VCSIndex {
    /// Writes `variant` into the index, answering with the key it is stored under.
    ///
    /// The write is asynchronous and this cannot be, so the two meet here: a runtime of this
    /// call's own waits for it. C is handed the key in the hex it is written down by.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexWritingError`] if the index cannot be written to.
    ///
    /// # FFI
    /// Blocks until the write is done, and answers with a `char *` the caller releases with
    /// `free_string`.
    #[lazyffi(export = rola_vcs_index_variant_write)]
    pub fn write_variant(&self, variant: &Variant) -> Result<String, VCSIndexWritingError> {
        let key = run(self.write(variant.clone()))
            .map_err(|error| VCSIndexWritingError::Io(error.into()))??;

        Ok(key.to_string())
    }

    /// Writes `version` into the index, answering with the key it is stored under.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexWritingError`] if the index cannot be written to.
    ///
    /// # FFI
    /// Blocks until the write is done, and answers with a `char *` the caller releases with
    /// `free_string`.
    #[lazyffi(export = rola_vcs_index_version_write)]
    pub fn write_version(&self, version: &Version) -> Result<String, VCSIndexWritingError> {
        let key = run(self.write(version.clone()))
            .map_err(|error| VCSIndexWritingError::Io(error.into()))??;

        Ok(key.to_string())
    }

    /// Reads the Variant stored under `hash`, which is the hex a write answered with.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if nothing is stored under `hash`, what is stored is
    /// not an index object, what came back does not hash to it, or the index fails.
    ///
    /// # FFI
    /// Blocks until the read is done.
    #[lazyffi(export = rola_vcs_index_variant_read)]
    pub fn read_variant(&self, hash: &str) -> Result<Variant, VCSIndexReadingError> {
        let key = Hash::from_str(hash).map_err(|_| VCSIndexReadingError::Malformed)?;
        let object =
            run(self.read(key)).map_err(|error| VCSIndexReadingError::Io(error.into()))??;

        object
            .expect_variant()
            .map_err(|_| VCSIndexReadingError::Malformed)
    }

    /// Reads the Version stored under `hash`, which is the hex a write answered with.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if nothing is stored under `hash`, what is stored is
    /// not an index object, what came back does not hash to it, or the index fails.
    ///
    /// # FFI
    /// Blocks until the read is done.
    #[lazyffi(export = rola_vcs_index_version_read)]
    pub fn read_version(&self, hash: &str) -> Result<Version, VCSIndexReadingError> {
        let key = Hash::from_str(hash).map_err(|_| VCSIndexReadingError::Malformed)?;
        let object =
            run(self.read(key)).map_err(|error| VCSIndexReadingError::Io(error.into()))??;

        object
            .expect_version()
            .map_err(|_| VCSIndexReadingError::Malformed)
    }

    /// Writes `creator` into the index, answering with the key it is stored under.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexWritingError`] if the index cannot be written to.
    ///
    /// # FFI
    /// Blocks until the write is done, and answers with a `char *` the caller releases with
    /// `free_string`.
    #[lazyffi(export = rola_vcs_index_creator_write)]
    pub fn write_creator(&self, creator: &Creator) -> Result<String, VCSIndexWritingError> {
        let key = run(self.write(creator.clone()))
            .map_err(|error| VCSIndexWritingError::Io(error.into()))??;

        Ok(key.to_string())
    }

    /// Writes `message` into the index, answering with the key it is stored under.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexWritingError`] if the index cannot be written to.
    ///
    /// # FFI
    /// Blocks until the write is done, and answers with a `char *` the caller releases with
    /// `free_string`.
    #[lazyffi(export = rola_vcs_index_message_write)]
    pub fn write_message(&self, message: &Message) -> Result<String, VCSIndexWritingError> {
        let key = run(self.write(message.clone()))
            .map_err(|error| VCSIndexWritingError::Io(error.into()))??;

        Ok(key.to_string())
    }

    /// Reads the Creator stored under `hash`, which is the hex a write answered with.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if nothing is stored under `hash`, what is stored is not
    /// a creator, or the index fails.
    ///
    /// # FFI
    /// Blocks until the read is done.
    #[lazyffi(export = rola_vcs_index_creator_read)]
    pub fn read_creator(&self, hash: &str) -> Result<Creator, VCSIndexReadingError> {
        let key = Hash::from_str(hash).map_err(|_| VCSIndexReadingError::Malformed)?;
        let object =
            run(self.read(key)).map_err(|error| VCSIndexReadingError::Io(error.into()))??;

        object
            .expect_creator()
            .map_err(|_| VCSIndexReadingError::Malformed)
    }

    /// Reads the Message stored under `hash`, which is the hex a write answered with.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if nothing is stored under `hash`, what is stored is not
    /// a message, or the index fails.
    ///
    /// # FFI
    /// Blocks until the read is done.
    #[lazyffi(export = rola_vcs_index_message_read)]
    pub fn read_message(&self, hash: &str) -> Result<Message, VCSIndexReadingError> {
        let key = Hash::from_str(hash).map_err(|_| VCSIndexReadingError::Malformed)?;
        let object =
            run(self.read(key)).map_err(|error| VCSIndexReadingError::Io(error.into()))??;

        object
            .expect_message()
            .map_err(|_| VCSIndexReadingError::Malformed)
    }

    /// One index object, as `rola vcs-index read` shows it.
    ///
    /// The object is read whole and handed over as the view the command shows, so a caller reads the
    /// same fields whether it asked the command line or the library.
    ///
    /// # Errors
    ///
    /// Returns [`VCSIndexReadingError`] if nothing is stored under `hash`, what is stored is not an
    /// index object this build knows, what came back does not hash to it, or the index fails.
    ///
    /// # FFI
    ///
    /// Blocks until the read is done. The answer is a `RolaVCSIndexObjectView *` the caller releases
    /// with `free_rola_vcs_index_object_view` after releasing each `char *` it carries with
    /// `free_string`; a failure is a `RolaVCSIndexReadingError *` the caller releases with
    /// `free_rola_vcs_index_reading_error`.
    #[lazyffi(export = rola_vcs_index_object_view)]
    pub fn object_view(
        &self,
        hash: &str,
    ) -> Result<crate::view::ReadObjectView, VCSIndexReadingError> {
        let key = Hash::from_str(hash).map_err(|_| VCSIndexReadingError::Malformed)?;
        let object =
            run(self.read(key)).map_err(|error| VCSIndexReadingError::Io(error.into()))??;
        let number = match &object {
            VCSIndexObject::Version(version) => {
                run(self.version_num(version)).ok().and_then(Result::ok)
            }
            _ => None,
        };

        Ok(view::ReadObjectView::of(view::view_of(object, number)))
    }

    /// Every object the index holds, as the three listings `rola vcs-index ls-*` write.
    ///
    /// The versions carry the number traced for each and the variant it points at when that is
    /// stored, the variants carry the version they are based on when that is stored, and the text
    /// objects are their hashes, which is what `ls-str` lists.
    ///
    /// # FFI
    ///
    /// Blocks until the listing is read. A `RolaVCSIndexListing *` the caller releases with
    /// `free_rola_vcs_index_listing`, whose `_version_*`, `_variant_*` and `_string_*` accessors
    /// answer each array; a null is answered when the keys cannot be listed or an object cannot be
    /// read.
    #[must_use]
    #[lazyffi(export = rola_vcs_index_list)]
    pub fn list(&self) -> Option<VCSIndexListing> {
        let runtime = tokio::runtime::Runtime::new().ok()?;
        let objects = runtime.block_on(self.read_objects()).ok()?;

        let mut versions = Vec::new();
        let mut variants = Vec::new();
        let mut strings = Vec::new();

        for (key, object) in objects {
            match object {
                VCSIndexObject::Version(version) => {
                    let number = runtime.block_on(self.version_num(&version)).ok();
                    let variant = runtime
                        .block_on(self.read(Hash::new(*version.variant())))
                        .ok()
                        .and_then(|object| object.expect_variant().ok());
                    versions.push(VCSIndexVersionItem {
                        number,
                        version: version.hash().hex(),
                        variant: variant.map_or_else(String::new, |variant| variant.hash().hex()),
                    });
                }
                VCSIndexObject::Variant(variant) => {
                    let version = runtime
                        .block_on(self.read(Hash::new(*variant.base_version())))
                        .ok()
                        .and_then(|object| object.expect_version().ok());
                    variants.push(VCSIndexVariantItem {
                        variant: variant.hash().hex(),
                        version: version.map_or_else(String::new, |version| version.hash().hex()),
                    });
                }
                VCSIndexObject::Creator(_) | VCSIndexObject::Message(_) => {
                    strings.push(key.hex());
                }
            }
        }

        Some(VCSIndexListing {
            versions,
            variants,
            strings,
        })
    }

    /// The root version's hash, as the hex it is written down by.
    ///
    /// # FFI
    ///
    /// An owned string the caller releases with `free_string`, the hex of the root version, or the
    /// JSON `null` when the index does not hold it.
    #[must_use]
    #[lazyffi(export = rola_vcs_index_root_version)]
    pub fn rootver(&self) -> String {
        let hash = Version::root().hash();

        match run(self.read(hash)) {
            Ok(Ok(_)) => hash.hex(),
            _ => "null".to_owned(),
        }
    }
}

/// The three listings one index has, as `vcs-index ls-versions`, `ls-variants` and `ls-str` name
/// them.
#[lazyffi(export = RolaVCSIndexListing)]
#[derive(Debug, Clone, Default)]
pub struct VCSIndexListing {
    /// The versions, with the number traced for each and the variant it points at.
    versions: Vec<VCSIndexVersionItem>,
    /// The variants, with the version each is based on.
    variants: Vec<VCSIndexVariantItem>,
    /// The hashes of the text objects, which is what `ls-str` lists.
    strings: Vec<String>,
}

#[lazyffi(export = rola_)]
impl VCSIndexListing {
    /// How many versions the index holds.
    #[must_use]
    pub const fn version_count(&self) -> usize {
        self.versions.len()
    }

    /// The version at `index`, or null past the end.
    #[must_use]
    pub fn version_at(&self, index: usize) -> Option<VCSIndexVersionItem> {
        self.versions.get(index).cloned()
    }

    /// How many variants the index holds.
    #[must_use]
    pub const fn variant_count(&self) -> usize {
        self.variants.len()
    }

    /// The variant at `index`, or null past the end.
    #[must_use]
    pub fn variant_at(&self, index: usize) -> Option<VCSIndexVariantItem> {
        self.variants.get(index).cloned()
    }

    /// How many text objects the index holds.
    #[must_use]
    pub const fn string_count(&self) -> usize {
        self.strings.len()
    }

    /// The text object's hash at `index`, or an empty string past the end.
    #[must_use]
    pub fn string_at(&self, index: usize) -> String {
        self.strings.get(index).cloned().unwrap_or_default()
    }
}

/// One version, its number, and the variant it points at when it can be read.
#[lazyffi(export = RolaVCSIndexVersionItem)]
#[derive(Debug, Clone)]
pub struct VCSIndexVersionItem {
    /// The number worked out for the version, or nothing when the chain could not be traced.
    number: Option<u64>,
    /// The version's hash, as hex.
    version: String,
    /// The variant it points at, as hex, or an empty string when none is stored.
    variant: String,
}

#[lazyffi(export = rola_)]
impl VCSIndexVersionItem {
    /// Whether a number was traced for the version.
    #[must_use]
    pub const fn version_num_present(&self) -> bool {
        self.number.is_some()
    }

    /// The number worked out for the version, or 0 when the chain could not be traced.
    #[must_use]
    pub const fn version_num(&self) -> u64 {
        match self.number {
            Some(number) => number,
            None => 0,
        }
    }

    /// The version's hash, as hex.
    #[must_use]
    pub fn version(&self) -> String {
        self.version.clone()
    }

    /// The variant it points at, as hex, or an empty string when none is stored.
    #[must_use]
    pub fn variant(&self) -> String {
        self.variant.clone()
    }
}

/// One variant, with the version it is based on when it can be read.
#[lazyffi(export = RolaVCSIndexVariantItem)]
#[derive(Debug, Clone)]
pub struct VCSIndexVariantItem {
    /// The variant's hash, as hex.
    variant: String,
    /// The version it is based on, as hex, or an empty string when none is stored.
    version: String,
}

#[lazyffi(export = rola_)]
impl VCSIndexVariantItem {
    /// The variant's hash, as hex.
    #[must_use]
    pub fn variant(&self) -> String {
        self.variant.clone()
    }

    /// The version it is based on, as hex, or an empty string when none is stored.
    #[must_use]
    pub fn version(&self) -> String {
        self.version.clone()
    }
}

/// The Variant `object` is, or a read that did not hold one.
fn expect_variant(object: VCSIndexObject) -> Result<Variant, VCSIndexError> {
    object
        .expect_variant()
        .map_err(|_| VCSIndexError::Malformed)
}

/// The Version `object` is, or a read that did not hold one.
fn expect_version(object: VCSIndexObject) -> Result<Version, VCSIndexError> {
    object
        .expect_version()
        .map_err(|_| VCSIndexError::Malformed)
}

/// Waits for `future` on a runtime of this call's own, so a synchronous export can drive an
/// asynchronous write or read.
fn run<T>(future: impl Future<Output = T>) -> Result<T, io::Error> {
    let runtime = tokio::runtime::Runtime::new()?;

    Ok(runtime.block_on(future))
}

/// The temporary name a write to `path` is laid down under before it is moved into place.
///
/// The name is unique among every write in this process, so two of them writing one path never
/// write through each other's file.
fn temporary_beside(path: &Path) -> Result<PathBuf, VCSIndexError> {
    /// How many temporaries this process has named, so that no two are the same.
    static NAMED: AtomicU64 = AtomicU64::new(0);

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(VCSIndexError::Malformed)?;
    let unique = NAMED.fetch_add(1, Ordering::Relaxed);

    Ok(path.with_file_name(format!(
        "{name}.{}.{unique}{TEMPORARY_SUFFIX}",
        std::process::id()
    )))
}

/// Every key named by a file under `directory`, which is laid out two levels deep by digest.
async fn collect(directory: &Path, keys: &mut BTreeSet<Hash>) -> Result<(), VCSIndexError> {
    for first in entries(directory).await? {
        if !is_directory(&first).await? {
            continue;
        }

        for second in entries(&first).await? {
            for file in entries(&second).await? {
                if let Some(name) = file.file_name().and_then(|name| name.to_str())
                    && let Ok(key) = Hash::from_str(name)
                {
                    keys.insert(key);
                }
            }
        }
    }

    Ok(())
}

/// The paths directly inside `directory`, or none when there is no directory there.
async fn entries(directory: &Path) -> Result<Vec<PathBuf>, VCSIndexError> {
    let mut entries = match tokio::fs::read_dir(directory).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };

    let mut paths = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        paths.push(entry.path());
    }

    Ok(paths)
}

/// Whether there is a directory at `path`.
async fn is_directory(path: &Path) -> Result<bool, VCSIndexError> {
    match tokio::fs::metadata(path).await {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

impl From<rorolala_storage::Error> for VCSIndexError {
    fn from(error: rorolala_storage::Error) -> Self {
        match error {
            rorolala_storage::Error::NotFound(key) => Self::NotFound(key),
            rorolala_storage::Error::Corrupt(key) => Self::Corrupt(key),
            rorolala_storage::Error::Io(source) => Self::Io(source),
            _ => Self::Malformed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_storage::{
        AlgorithmChoice, Chunking, Codec, StorageBackend as _, TransferableBackend as _, transfer,
    };
    use rorolala_utils_constants::{
        VAULT_CONFIG_PATH, VAULT_INDEX_DIR, WORKSPACE_DATA_DIR, WORKSPACE_INDEX_DIR,
    };
    use rorolala_utils_location::Locate;

    use super::{VCSIndex, VCSWrite, run};
    use crate::error::{VCSIndexError, VCSIndexReadingError};
    use crate::{Creator, Hash, Message, Variant, Version};

    /// A progress nobody hears, for a laying-out a test is not watching.
    fn silent() -> rorolala_utils_progress::Progress {
        rorolala_utils_progress::Progress::silent()
    }

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-vcs-index-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// Where a layout names its index, with the `./` walked back out.
    fn laid_out(root: &Path, layout: &str) -> PathBuf {
        root.join(layout).components().collect()
    }

    /// An index rooted at a directory of its own.
    fn index(label: &str) -> VCSIndex {
        VCSIndex {
            path: scratch(label),
        }
    }

    /// A Variant that is progressive (nothing joined in).
    fn variant() -> Variant {
        Variant::new_bare_variant([0_u8; 32], [1_u8; 32], None, [0_u8; 32], [0_u8; 32], 0)
    }

    #[test]
    fn locating_nothing_hands_back_none() {
        let dir = scratch("absent");

        assert!(VCSIndex::locate(&dir).is_none(), "{dir:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vault_is_found_by_its_configuration_and_indexes_at_its_root() {
        let dir = scratch("vault");
        let nested = dir.join("deep").join("down");
        fs::create_dir_all(&nested).unwrap();
        fs::write(dir.join(VAULT_CONFIG_PATH), b"").unwrap();

        let index = VCSIndex::locate(&nested).unwrap();

        assert_eq!(index.get_root(), laid_out(&dir, VAULT_INDEX_DIR).as_path());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_workspace_is_found_by_its_data_directory_and_indexes_inside_it() {
        let dir = scratch("workspace");
        let nested = dir.join("deep").join("down");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(dir.join(WORKSPACE_DATA_DIR)).unwrap();

        let index = VCSIndex::locate(&nested).unwrap();

        assert_eq!(
            index.get_root(),
            laid_out(&dir, WORKSPACE_INDEX_DIR).as_path()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_marker_nearest_the_directory_asked_about_wins() {
        // A Vault at the outer directory with a Workspace nested inside it: a run here is
        // in the Workspace, so it is the Workspace's index that is located.
        let vault = scratch("nearest");
        fs::write(vault.join(VAULT_CONFIG_PATH), b"").unwrap();
        let workspace = vault.join("inner");
        fs::create_dir_all(workspace.join(WORKSPACE_DATA_DIR)).unwrap();

        let index = VCSIndex::locate(&workspace).unwrap();

        assert_eq!(
            index.get_root(),
            laid_out(&workspace, WORKSPACE_INDEX_DIR).as_path()
        );

        let _ = fs::remove_dir_all(&vault);
    }

    #[test]
    fn a_workspace_is_taken_where_one_directory_is_both() {
        let dir = scratch("both");
        fs::write(dir.join(VAULT_CONFIG_PATH), b"").unwrap();
        fs::create_dir_all(dir.join(WORKSPACE_DATA_DIR)).unwrap();

        let index = VCSIndex::locate(&dir).unwrap();

        assert_eq!(
            index.get_root(),
            laid_out(&dir, WORKSPACE_INDEX_DIR).as_path()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_variant_round_trips_through_the_index() {
        let index = index("variant-round-trip");
        let variant = variant();

        let key = run(index.write(variant.clone())).unwrap().unwrap();
        let read = run(index.read(key)).unwrap().unwrap();

        assert_eq!(read, crate::VCSIndexObject::Variant(variant));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_version_round_trips_through_the_index() {
        let index = index("version-round-trip");
        let version = Version::new_bare_version([2_u8; 32], 0);

        let key = run(index.write(version.clone())).unwrap().unwrap();
        let read = run(index.read(key)).unwrap().unwrap();

        assert_eq!(read, crate::VCSIndexObject::Version(version));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn writing_one_object_twice_stores_it_once_under_one_key() {
        let index = index("idempotent");

        let first = run(index.write(variant())).unwrap().unwrap();
        let second = run(index.write(variant())).unwrap().unwrap();

        assert_eq!(first, second);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn reading_a_key_nothing_is_stored_under_says_not_found() {
        let index = index("missing");
        let absent = variant().hash();

        let read = run(index.read(absent)).unwrap();

        assert!(matches!(read, Err(VCSIndexReadingError::NotFound { .. })));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn an_object_moves_between_two_indexes_over_a_transfer() {
        let left = index("transfer-left");
        let right = index("transfer-right");
        let variant = variant();
        let key = run(left.write(variant.clone())).unwrap().unwrap();

        // The two ends are driven over a pair of buffers in one process, which is all a
        // transfer needs: the stream is the caller's, not the store's.
        let (one, other) = tokio::io::duplex(4096);
        let keys = [key];
        run(async {
            let (left_side, right_side) = tokio::join!(
                transfer::initiate(&left, one, &keys),
                transfer::respond(&right, other),
            );
            left_side.unwrap();
            right_side.unwrap();
        })
        .unwrap();

        assert!(run(right.holds_object(&key)).unwrap().unwrap());

        // What the index wrote is the object's canonical encoding, the same bytes a file write puts
        // down: the key is the meaning, and the bytes under it are one spelling of that meaning
        // whatever spelling a peer happened to send.
        assert_eq!(
            run(right.read_object(&key)).unwrap().unwrap(),
            variant.encode()
        );
        assert_eq!(
            run(right.read(key)).unwrap().unwrap(),
            crate::VCSIndexObject::Variant(variant)
        );
    }

    #[test]
    fn repacking_lays_loose_objects_into_one_pack() {
        let index = index("repack");
        let one = variant();
        let other = Version::new_bare_version([3_u8; 32], 0);
        run(index.write(one.clone())).unwrap().unwrap();
        run(index.write(other.clone())).unwrap().unwrap();
        assert_ne!(
            run(index.list_loose_keys()).unwrap().unwrap(),
            Vec::<Hash>::new()
        );

        // The first repacking moves both loose objects into one pack; the second finds them there
        // already and changes nothing.
        assert!(run(index.repack(&silent())).unwrap().unwrap());
        assert_eq!(run(index.packs()).unwrap().unwrap(), vec![0]);
        assert_eq!(
            run(index.list_loose_keys()).unwrap().unwrap(),
            Vec::<Hash>::new()
        );
        assert!(!run(index.repack(&silent())).unwrap().unwrap());

        // What each object is does not change: every read that worked before works after.
        assert_eq!(
            run(index.read(one.hash())).unwrap().unwrap(),
            crate::VCSIndexObject::Variant(one)
        );
        assert_eq!(
            run(index.read(other.hash())).unwrap().unwrap(),
            crate::VCSIndexObject::Version(other)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_batch_writes_what_it_took_as_one_pack() {
        let index = index("batch-pack");
        let one = variant();
        let other = Version::new_bare_version([4_u8; 32], 0);

        let mut batch = index.batch();
        let one_key = batch.add(&one);
        let other_key = batch.add(&other);
        assert_eq!(batch.len(), 2);

        // Nothing is visible until the batch is published: what it holds is written as one pack, and
        // a pack is found by its index, which is written after the pack.
        assert!(!run(index.holds_object(&one_key)).unwrap().unwrap());
        assert_eq!(run(batch.publish()).unwrap().unwrap(), 2);

        assert_eq!(run(index.packs()).unwrap().unwrap(), vec![0]);
        assert_eq!(
            run(index.list_loose_keys()).unwrap().unwrap(),
            Vec::<Hash>::new(),
            "a batch that writes a pack leaves nothing loose"
        );
        assert!(run(index.holds_object(&one_key)).unwrap().unwrap());
        assert_eq!(
            run(index.read(one_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Variant(one)
        );
        assert_eq!(
            run(index.read(other_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Version(other)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_batch_takes_the_same_key_once_and_writes_nothing_for_nothing() {
        let index = index("batch-dedup");
        let object = variant();

        // A batch of nothing is a batch that writes no pack: an empty pack is a file nothing names.
        assert_eq!(run(index.batch().publish()).unwrap().unwrap(), 0);
        assert_eq!(run(index.packs()).unwrap().unwrap(), Vec::<u64>::new());

        let mut batch = index.batch();
        let key = batch.add(&object);
        let again = batch.add(&object);
        assert_eq!(key, again);
        assert_eq!(batch.len(), 1);
        assert_eq!(run(batch.publish()).unwrap().unwrap(), 1);
        assert_eq!(
            run(index.read_pack_index(0))
                .unwrap()
                .unwrap()
                .unwrap()
                .len(),
            1
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_batch_takes_what_a_transfer_accepts_and_refuses_what_is_not_that_object() {
        let index = index("batch-accept");
        let object = variant();
        let key = object.hash();

        // What a peer sends is decoded and held to the key it came under, as one object's own accept
        // does; what is not that object is refused rather than written under a name that would read
        // back wrong.
        let mut batch = index.batch();
        assert!(matches!(
            batch.accept(&key, b"not an index object"),
            Err(VCSIndexError::Malformed)
        ));
        let other = Version::new_bare_version([5_u8; 32], 0);
        assert!(matches!(
            batch.accept(&key, &other.encode()),
            Err(VCSIndexError::Corrupt(corrupt)) if corrupt == key
        ));
        batch.accept(&key, &object.encode()).unwrap();
        assert_eq!(batch.len(), 1);
        run(batch.publish()).unwrap().unwrap();

        assert_eq!(
            run(index.read(key)).unwrap().unwrap(),
            crate::VCSIndexObject::Variant(object)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_batch_that_finds_a_pack_under_a_number_takes_the_one_after() {
        let index = index("batch-claim");
        let packed = variant();
        let packed_key = run(index.write(packed)).unwrap().unwrap();
        run(index.repack(&silent())).unwrap().unwrap();

        // Pack 0 is there, so what a batch claims is 1: two writers never take one number for two
        // packs, which is what keeps a pack from being written over while another names it.
        let mut batch = index.batch();
        let other = Version::new_bare_version([6_u8; 32], 0);
        let other_key = batch.add(&other);
        run(batch.publish()).unwrap().unwrap();

        assert_eq!(run(index.packs()).unwrap().unwrap(), vec![0, 1]);
        assert!(run(index.holds_object(&packed_key)).unwrap().unwrap());
        assert!(run(index.holds_object(&other_key)).unwrap().unwrap());
        assert_eq!(
            run(index.read(other_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Version(other)
        );

        // A repacking gathers both packs into one, and every object is still where it was.
        assert!(run(index.repack(&silent())).unwrap().unwrap());
        assert_eq!(run(index.packs()).unwrap().unwrap().len(), 1);
        assert!(run(index.holds_object(&packed_key)).unwrap().unwrap());
        assert!(run(index.holds_object(&other_key)).unwrap().unwrap());

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_pack_whose_index_does_not_read_does_not_hide_the_other_keys() {
        let index = index("broken-pack");
        let packed = variant();
        let packed_key = run(index.write(packed)).unwrap().unwrap();
        run(index.repack(&silent())).unwrap().unwrap();

        // Something loose written after the pack, so a listing has something it must still find.
        let loose = Version::new_bare_version([8_u8; 32], 0);
        let loose_key = run(index.write(loose.clone())).unwrap().unwrap();

        // The index of the pack, overwritten with bytes that do not decode.
        let broken = index.get_root().join("packed").join("packed_0.idx");
        fs::write(&broken, b"not a pack index").unwrap();

        // The listing still answers with what it can see, and the pack it could not read is
        // reported rather than silently gone. A lookup answers the same way: nothing can be found
        // through that index, so the key it held is answered as one the index does not hold, one
        // bad pack must not make every other answer an error.
        assert_eq!(
            run(index.list_object_keys()).unwrap().unwrap(),
            vec![loose_key]
        );
        assert_eq!(run(index.broken_packs()).unwrap().unwrap(), vec![0]);
        assert!(!run(index.holds_object(&packed_key)).unwrap().unwrap());
        assert!(matches!(
            run(index.read(packed_key)).unwrap(),
            Err(VCSIndexReadingError::NotFound { .. })
        ));
        assert_eq!(run(index.content(&packed_key)).unwrap().unwrap(), None);
        assert_eq!(
            run(index.read(loose_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Version(loose)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_batch_presence_is_read_from_the_packs_and_the_loose_tree_once() {
        let held = index("batch-presence");
        let packed_key = run(held.write(variant())).unwrap().unwrap();
        run(held.repack(&silent())).unwrap().unwrap();

        // Two keys laid into the pack, and one written after it, which is the loose tree, and one
        // this index has never held.
        let also_packed = Version::new_bare_version([8_u8; 32], 0);
        let loose = Version::new_bare_version([9_u8; 32], 0);
        let also_packed_key = run(held.write(also_packed)).unwrap().unwrap();
        run(held.repack(&silent())).unwrap().unwrap();
        let loose_key = run(held.write(loose)).unwrap().unwrap();

        let elsewhere = index("batch-presence-elsewhere");
        let missing = Version::new_bare_version([7_u8; 32], 0);
        let missing_key = run(elsewhere.write(missing)).unwrap().unwrap();
        let elsewhere_root = elsewhere.get_root().to_path_buf();

        let asked = [packed_key, loose_key, also_packed_key, missing_key];

        let presence = run(held.contains_keys(&asked)).unwrap().unwrap();

        assert_eq!(
            presence.iter().collect::<Vec<_>>(),
            vec![true, true, true, false]
        );

        // A pack whose index does not decode is passed over rather than failing the whole batch:
        // what is loose is still found, and what was only in that pack is answered as not held.
        let packed = held.get_root().join("packed");
        let index_file = fs::read_dir(&packed)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension == "idx"))
            .expect("the pack's index");
        fs::write(&index_file, b"not a pack index").unwrap();

        let presence = run(held.contains_keys(&asked)).unwrap().unwrap();

        assert_eq!(
            presence.iter().collect::<Vec<_>>(),
            vec![false, true, false, false]
        );

        let _ = fs::remove_dir_all(held.get_root());
        let _ = fs::remove_dir_all(elsewhere_root);
    }

    #[test]
    fn a_key_a_pack_names_is_held_though_the_pack_file_is_gone() {
        let index = index("pack-gone");
        let key = run(index.write(variant())).unwrap().unwrap();
        run(index.repack(&silent())).unwrap().unwrap();

        // The index still names the key; the pack file is what a read opens. Held is the index's
        // answer, so the key is held and not producible, a transfer asks for it and is told there
        // is nothing to send rather than being failed a lookup.
        let pack = index.get_root().join("packed").join("packed_0.pack");
        fs::remove_file(&pack).unwrap();

        assert!(run(index.holds_object(&key)).unwrap().unwrap());
        assert_eq!(run(index.list_exist_keys()).unwrap().unwrap(), vec![key]);
        assert_eq!(run(index.content(&key)).unwrap().unwrap(), None);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn extracting_an_object_makes_the_directory_it_is_written_into() {
        let index = index("extract-dir");
        let object = variant();
        let key = run(index.write(object.clone())).unwrap().unwrap();

        // A caller names a path, not a path whose way has been made: the extract makes it, and what
        // lands there is the object whole.
        let out = index.get_root().join("deeper").join("out");
        run(index.extract_file(&key, &out)).unwrap().unwrap();
        assert_eq!(fs::read(&out).unwrap(), object.encode());

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn an_extract_that_cannot_land_leaves_no_temporary() {
        let index = index("extract-failed");
        let key = run(index.write(variant())).unwrap().unwrap();

        // Something where the file is to go that the move cannot land on: the target is left as it
        // was, and what was written beside it is taken back rather than left behind.
        let out = index.get_root().join("out");
        fs::create_dir_all(&out).unwrap();

        assert!(matches!(
            run(index.extract_file(&key, &out)).unwrap(),
            Err(VCSIndexError::Io(_))
        ));
        assert!(out.is_dir());

        let strays = fs::read_dir(index.get_root())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(strays, 0, "a failed extract left a temporary behind");

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_directory_where_an_object_belongs_is_not_an_object() {
        let index = index("object-dir");
        let object = variant();
        let key = object.hash();

        // Something that is not a file where the object belongs: not held, so a write tries rather
        // than skipping, and the failure says the entry could not be put there.
        fs::create_dir_all(index.object_path(&key)).unwrap();
        assert!(!run(index.holds_object(&key)).unwrap().unwrap());
        assert!(matches!(
            run(index.write_object(&key, &object.encode(), Codec::Raw)).unwrap(),
            Err(VCSIndexError::Io(_))
        ));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn removing_a_packed_object_takes_it_out_of_the_pack() {
        let index = index("remove-packed");
        let kept = variant();
        let removed = Version::new_bare_version([4_u8; 32], 0);
        let kept_key = run(index.write(kept.clone())).unwrap().unwrap();
        let removed_key = run(index.write(removed)).unwrap().unwrap();
        run(index.repack(&silent())).unwrap().unwrap();

        run(index.remove_object(&removed_key)).unwrap().unwrap();

        assert!(!run(index.holds_object(&removed_key)).unwrap().unwrap());
        assert!(matches!(
            run(index.read(removed_key)).unwrap(),
            Err(VCSIndexReadingError::NotFound { .. })
        ));
        assert_eq!(
            run(index.read(kept_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Variant(kept)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn removing_an_object_takes_away_both_representations() {
        let index = index("remove-both");
        let kept = Version::new_bare_version([6_u8; 32], 0);
        let removed = variant();
        let kept_key = run(index.write(kept.clone())).unwrap().unwrap();
        let removed_key = run(index.write(removed)).unwrap().unwrap();

        // An object loose and packed at once: the framed entry is kept beside the pack, then laid
        // down again where a loose copy lives.
        let entry = fs::read(index.object_path(&removed_key)).unwrap();
        run(index.repack(&silent())).unwrap().unwrap();
        let loose = index.object_path(&removed_key);
        fs::create_dir_all(loose.parent().unwrap()).unwrap();
        fs::write(&loose, &entry).unwrap();
        assert!(run(index.holds_object(&removed_key)).unwrap().unwrap());

        run(index.remove_object(&removed_key)).unwrap().unwrap();

        // `Ok` is a promise that nothing is stored under the key any more, whichever way it was kept.
        assert!(!run(index.holds_object(&removed_key)).unwrap().unwrap());
        assert!(!loose.exists());
        assert!(matches!(
            run(index.read(removed_key)).unwrap(),
            Err(VCSIndexReadingError::NotFound { .. })
        ));
        // What removal did not name is still there.
        assert_eq!(
            run(index.read(kept_key)).unwrap().unwrap(),
            crate::VCSIndexObject::Version(kept)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn an_object_that_is_not_what_its_key_names_is_corrupt() {
        let index = index("corrupt-object");
        let key = run(index.write(variant())).unwrap().unwrap();

        // Another object, whole and readable, laid where the first one belongs. Every read that
        // hands bytes back has to refuse it: the key is the object's own hash, so bytes that hash
        // to something else are not the object that was asked for.
        let other = Version::new_bare_version([5_u8; 32], 0);
        let other_key = run(index.write(other)).unwrap().unwrap();
        fs::copy(index.object_path(&other_key), index.object_path(&key)).unwrap();

        assert!(matches!(
            run(index.read(key)).unwrap(),
            Err(VCSIndexReadingError::Corrupt { .. })
        ));

        let out = index.get_root().join("out");
        assert!(matches!(
            run(index.extract_file(&key, &out)).unwrap(),
            Err(VCSIndexError::Corrupt(_))
        ));
        assert!(
            !out.exists(),
            "an object that is not the key's was written out"
        );
        assert!(matches!(
            run(index.content(&key)).unwrap(),
            Err(VCSIndexError::Corrupt(_))
        ));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_choice_the_index_does_not_write_is_refused() {
        let index = index("unsupported-choice");
        let file = index.get_root().join("object");
        fs::create_dir_all(index.get_root()).unwrap();
        fs::write(&file, variant().encode()).unwrap();

        // An index object is kept whole; a caller asking for it to be cut asked for something the
        // index has nowhere to record, and is told so rather than written a whole object quietly.
        let cut = run(index.write_file(
            &file,
            AlgorithmChoice::new(Codec::Raw, Chunking::Fixed { size: 64 }),
        ))
        .unwrap();
        assert!(matches!(cut, Err(VCSIndexError::UnsupportedChoice)));
        assert_eq!(
            run(index.list_object_keys()).unwrap().unwrap(),
            Vec::<Hash>::new()
        );

        // The same bytes with the choice the index makes are written.
        let whole = run(index.write_file(&file, AlgorithmChoice::new(Codec::Raw, Chunking::Whole)))
            .unwrap()
            .unwrap();
        assert_eq!(whole, variant().hash());

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_key_is_the_object_and_not_the_bytes_it_was_written_as() {
        let index = index("semantic-key");
        let object = crate::VCSIndexObject::Variant(variant());
        let plain = object.encode();

        let file = index.get_root().join("object");
        fs::create_dir_all(index.get_root()).unwrap();
        fs::write(&file, &plain).unwrap();
        let key = run(index.write_file(&file, AlgorithmChoice::new(Codec::Raw, Chunking::Whole)))
            .unwrap()
            .unwrap();

        // The key is what the object says, taken through the salt its kind is hashed with, not the
        // hash of the bytes the file held. That is what a variant or a version can point at.
        assert_eq!(key, object.hash());
        assert_ne!(key, Hash::new(*blake3::hash(&plain).as_bytes()));

        // And one key still names one byte string: what is filed is the object's canonical
        // encoding, which is what makes the read-back check meaningful.
        assert_eq!(run(index.read_object(&key)).unwrap().unwrap(), plain);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_creator_and_a_message_round_trip_through_the_index() {
        let index = index("text");
        let creator = Creator::try_from("Wei Cao").unwrap();
        let message = Message::try_from("made the first cut").unwrap();

        let creator_key = run(index.write(creator.clone())).unwrap().unwrap();
        let message_key = run(index.write(message.clone())).unwrap().unwrap();

        let read_creator = run(index.read(creator_key)).unwrap().unwrap();
        let read_message = run(index.read(message_key)).unwrap().unwrap();

        assert_eq!(read_creator, crate::VCSIndexObject::Creator(creator));
        assert_eq!(read_message, crate::VCSIndexObject::Message(message));

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_creator_and_a_message_survive_a_pack() {
        let index = index("text-pack");
        let creator = Creator::try_from("Wei Cao").unwrap();
        let message = Message::try_from("packed, still there").unwrap();
        run(index.write(creator.clone())).unwrap().unwrap();
        run(index.write(message.clone())).unwrap().unwrap();

        run(index.repack(&silent())).unwrap().unwrap();

        assert_eq!(run(index.list_loose_keys()).unwrap().unwrap(), Vec::new());
        assert_eq!(
            run(index.read(creator.hash())).unwrap().unwrap(),
            crate::VCSIndexObject::Creator(creator)
        );
        assert_eq!(
            run(index.read(message.hash())).unwrap().unwrap(),
            crate::VCSIndexObject::Message(message)
        );

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_text_object_longer_than_it_may_be_is_refused() {
        let too_long = "x".repeat(300);

        assert!(Creator::try_from(too_long.clone()).is_err());
        assert!(Message::try_from(too_long).is_err());
    }

    #[test]
    fn a_text_object_only_round_trips_through_utf8() {
        // A name read from bytes that are not UTF-8 is refused rather than guessed at.
        assert!(Creator::try_from(vec![0xff_u8, 0xfe]).is_err());
        assert_eq!(
            Message::try_from("你好，世界".as_bytes().to_vec())
                .unwrap()
                .read_to_string(),
            "你好，世界"
        );
    }

    #[test]
    fn a_version_number_is_worked_out_by_tracing_the_chain() {
        let index = index("chain");

        // root -> variant -> version 0 -> variant -> version 1, and a merge off the second
        // variant that stands where the variant it merges stands.
        let root = Version::root();
        run(index.write(root.clone())).unwrap().unwrap();

        let first_variant = root.new_variant([0x11; 32], [0xaa; 32], [0xbb; 32]);
        run(index.write(first_variant.clone())).unwrap().unwrap();
        let first = first_variant.new_version();
        run(index.write(first.clone())).unwrap().unwrap();

        let second_variant = first.new_variant([0x22; 32], [0xcc; 32], [0xdd; 32]);
        run(index.write(second_variant.clone())).unwrap().unwrap();
        let second = second_variant.new_version();
        run(index.write(second.clone())).unwrap().unwrap();

        let merge = second_variant.new_merge_variant([0x33; 32], &first_variant);
        run(index.write(merge.clone())).unwrap().unwrap();
        let merged = merge.new_version();
        run(index.write(merged.clone())).unwrap().unwrap();

        // In memory, the number is carried as the objects are made: only `new_version` moves it.
        assert_eq!(root.version_num(), crate::ROOT_VERSION);
        assert_eq!(first.version_num(), 0);
        assert_eq!(second.version_num(), 1);
        assert_eq!(merge.base_version_num(), second_variant.base_version_num());
        assert_eq!(merged.version_num(), 1);

        // Out of the index, it is derived by walking the chain back to the root.
        assert_eq!(
            run(index.version_num(&root)).unwrap().unwrap(),
            crate::ROOT_VERSION
        );
        assert_eq!(run(index.version_num(&first)).unwrap().unwrap(), 0);
        assert_eq!(run(index.version_num(&second)).unwrap().unwrap(), 1);
        assert_eq!(run(index.version_num(&merged)).unwrap().unwrap(), 1);
        assert_eq!(run(index.variant_num(&second_variant)).unwrap().unwrap(), 0);
        assert_eq!(run(index.variant_num(&merge)).unwrap().unwrap(), 0);

        let _ = fs::remove_dir_all(index.get_root());
    }

    /// The scan answers with the content every Variant names and nothing of the other kinds.
    #[test]
    fn a_scan_names_the_content_of_every_variant() {
        let index = index("scan-variants");
        let one = variant();
        let other =
            Variant::new_bare_variant([9_u8; 32], [2_u8; 32], None, [0_u8; 32], [0_u8; 32], 0);
        let version = Version::new_bare_version([2_u8; 32], 0);
        let message = Message::try_from(b"a message".to_vec()).unwrap();

        // The kinds are written in an order that puts the Variants between objects of the others,
        // so a scan that stopped at the first key it could not decode as a Variant would be found.
        run(index.write(version)).unwrap().unwrap();
        run(index.write(one.clone())).unwrap().unwrap();
        run(index.write(message)).unwrap().unwrap();
        run(index.write(other.clone())).unwrap().unwrap();

        let mut named = run(index.variant_storage_hashes()).unwrap().unwrap();
        named.sort_unstable();

        let mut wanted = vec![*one.storage_hash(), *other.storage_hash()];
        wanted.sort_unstable();

        assert_eq!(named, wanted);

        let _ = fs::remove_dir_all(index.get_root());
    }

    /// A Variant like any other, whose storage hash names it apart.
    fn variant_named(tag: u8) -> Variant {
        Variant::new_bare_variant([tag; 32], [1_u8; 32], None, [0_u8; 32], [0_u8; 32], 0)
    }

    /// Moves the loose object of `key` back in time, so a collecting run counts it as stale.
    ///
    /// The grace is measured from the entry file's modification time, so a test that wants an
    /// object taken away sets the time back rather than waiting a day for it to be one.
    fn stale(index: &VCSIndex, key: &Hash) {
        let file = fs::File::options()
            .write(true)
            .open(index.object_path(key))
            .unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
    }

    /// The grace a test that does not name one keeps to.
    fn grace() -> std::time::Duration {
        std::time::Duration::from_hours(24)
    }

    #[test]
    fn a_collecting_takes_what_the_plan_names_and_keeps_the_rest_readable() {
        let index = index("collect");
        let keys: Vec<Hash> = [1_u8, 2, 3]
            .into_iter()
            .map(|tag| run(index.write(variant_named(tag))).unwrap().unwrap())
            .collect();
        stale(&index, &keys[2]);

        let keep: BTreeSet<Hash> = keys[..2].iter().copied().collect();
        let plan = run(index.collect_plan(&keep, grace())).unwrap().unwrap();
        assert_eq!(plan.removed(), 1);
        assert_eq!(plan.kept_by_grace(), 0);

        // A plan changes nothing: everything written is still there to read.
        for key in &keys {
            run(index.read(*key)).unwrap().unwrap();
        }

        let report = run(index.collect(&plan, &silent())).unwrap().unwrap();
        assert_eq!(report.removed(), 1);
        assert!(report.changed());

        // What the plan took away is gone, and what it kept reads back as it was.
        assert!(matches!(
            run(index.read(keys[2])).unwrap(),
            Err(VCSIndexReadingError::NotFound { .. })
        ));
        for key in &keys[..2] {
            run(index.read(*key)).unwrap().unwrap();
        }

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn an_object_just_written_is_kept_by_the_grace() {
        let index = index("collect-grace");
        run(index.write(variant_named(7))).unwrap().unwrap();

        // Nothing names the object, but it was written inside the grace, so the plan keeps it and
        // says so rather than taking it away.
        let plan = run(index.collect_plan(&BTreeSet::new(), grace()))
            .unwrap()
            .unwrap();
        assert_eq!(plan.removed(), 0);
        assert_eq!(plan.kept_by_grace(), 1);

        // The grace reaches packed objects through the pack file's own modification time: the
        // object packed here is as fresh as the pack that holds it.
        run(index.repack(&silent())).unwrap().unwrap();
        let packed = run(index.collect_plan(&BTreeSet::new(), grace()))
            .unwrap()
            .unwrap();
        assert_eq!(packed.removed(), 0);
        assert_eq!(packed.kept_by_grace(), 1);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_grace_of_zero_suppresses_the_keeping() {
        let index = index("collect-suppressed");
        run(index.write(variant_named(7))).unwrap().unwrap();

        // Nothing names the object, and the run asked for no grace at all: what was written a
        // moment ago is what the plan takes, the caller having said it wants nothing held back.
        let plan = run(index.collect_plan(&BTreeSet::new(), std::time::Duration::ZERO))
            .unwrap()
            .unwrap();
        assert_eq!(plan.removed(), 1);
        assert_eq!(plan.kept_by_grace(), 0);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn a_collecting_that_keeps_nothing_empties_the_index() {
        let index = index("collect-empty");
        let keys: Vec<Hash> = [1_u8, 2, 3]
            .into_iter()
            .map(|tag| run(index.write(variant_named(tag))).unwrap().unwrap())
            .collect();
        for key in &keys {
            stale(&index, key);
        }

        let plan = run(index.collect_plan(&BTreeSet::new(), grace()))
            .unwrap()
            .unwrap();
        assert_eq!(plan.removed(), 3);

        let report = run(index.collect(&plan, &silent())).unwrap().unwrap();
        assert_eq!(report.removed(), 3);
        assert!(report.changed());

        // Nothing is held any more, and the packs that held what went away went with it.
        assert_eq!(
            run(index.list_object_keys()).unwrap().unwrap(),
            [] as [Hash; 0]
        );
        assert_eq!(run(index.packs()).unwrap().unwrap(), [] as [u64; 0]);

        let _ = fs::remove_dir_all(index.get_root());
    }

    #[test]
    fn an_object_gone_between_the_plan_and_the_collecting_is_skipped() {
        let index = index("collect-gone");
        let keys: Vec<Hash> = [1_u8, 2]
            .into_iter()
            .map(|tag| run(index.write(variant_named(tag))).unwrap().unwrap())
            .collect();
        stale(&index, &keys[1]);

        let keep: BTreeSet<Hash> = keys[..1].iter().copied().collect();
        let plan = run(index.collect_plan(&keep, grace())).unwrap().unwrap();
        assert_eq!(plan.removed(), 1);

        // The object the plan names goes away by hand, the way another run's removal would: the
        // collecting that carries the plan out finds nothing under the key and takes nothing.
        fs::remove_file(index.object_path(&keys[1])).unwrap();

        let report = run(index.collect(&plan, &silent())).unwrap().unwrap();
        assert_eq!(report.removed(), 0);
        assert!(report.changed());

        // What was to be kept was still written, so it reads back as it was.
        run(index.read(keys[0])).unwrap().unwrap();

        let _ = fs::remove_dir_all(index.get_root());
    }
}
