//! What a store answers a caller and a peer with.
//!
//! The two traits are the boundary, [`StorageBackend`] for a local caller and
//! [`TransferableBackend`] for a peer, and this is where the store keeps them, so that what a
//! caller sees is one short file rather than the working of the store behind it.

use std::collections::BTreeSet;
use std::path::Path;

use rorolala_utils_mapped::Mapped;

use super::RorolalaStorage;
use super::consts::{HOLDS_AT_ONCE, MANIFEST_DIR, OBJECTS_DIR, PackKind, SNIFF_LEN, TREE_DIR};
use super::entry::{collect, exists, verify};
use crate::{
    AlgorithmChoice, Bytes, Error, Key, Presence, ProtocolMagic, StorageBackend,
    TransferableBackend,
};

impl StorageBackend for RorolalaStorage {
    type Error = Error;

    type AlgorithmChoice = AlgorithmChoice;

    /// Chooses how `file` is written, from what the file in front of it says.
    ///
    /// The choice itself is the store's own, see the `choice` module, and this is the boundary's
    /// way in, so that a caller reaches the same deciding whether it hands over a file or the bytes
    /// of one.
    fn choose_algorithm(&self, file: &Path) -> Self::AlgorithmChoice {
        self.choose_for_file(file)
    }

    async fn write_file(
        &self,
        file: &Path,
        choice: Self::AlgorithmChoice,
    ) -> Result<Key, Self::Error> {
        // The file is mapped rather than read into a buffer: what a write cuts is the content
        // itself, and the cutting, hashing and compressing read it where the kernel already holds
        // it. The mapping lives for this call alone, so a file that is packed away after it cannot
        // meet a mapping Windows would refuse to remove.
        let content = Mapped::open(file)?;

        self.write_content(&content, choice).await
    }

    async fn extract_file(&self, key: &Key, path: &Path) -> Result<(), Self::Error> {
        // The content is written one chunk at a time, hashed as it goes and checked against the key
        // before the file is moved into place, so a large checkout costs one chunk in hand rather
        // than the whole content.
        self.extract_content(key, path).await
    }

    async fn contains_keys(&self, keys: &[Key]) -> Result<Presence, Self::Error> {
        use futures::{StreamExt as _, TryStreamExt as _};

        // A store is asked about a whole batch at once, a transfer asks about every key before it
        // moves anything, and every key of it is at least one lookup, which is where the waiting
        // is. They run a few at a time rather than one after another, and a few rather than all at
        // once: see `HOLDS_AT_ONCE`.
        let held: Vec<bool> = futures::stream::iter(keys.iter().copied())
            .map(|key| async move { self.holds_content(&key).await })
            .buffered(HOLDS_AT_ONCE)
            .try_collect()
            .await?;

        let mut presence = Presence::all_missing(keys.len());
        for (at, held) in held.into_iter().enumerate() {
            presence.set_held(at, held);
        }

        Ok(presence)
    }

    async fn list_all_keys(&self) -> Result<Vec<Key>, Self::Error> {
        let mut keys = BTreeSet::new();

        for directory in [OBJECTS_DIR, MANIFEST_DIR, TREE_DIR] {
            collect(&self.root.join(directory), &mut keys).await?;
        }

        // What a pack holds is still held, and a caller listing a store wants every key in it
        // whichever way the content happens to be kept. A manifest pack names keys of its own, and
        // a tree pack names the nodes of a version, so every kind is asked.
        let state = self.root_state();
        for kind in PackKind::ALL {
            for index in self.packs_of(&state, kind).await? {
                let Some(directory) = self.pack_index(&state, kind, index).await? else {
                    continue;
                };

                for entry in directory.entries() {
                    keys.insert(entry.key());
                }
            }
        }

        Ok(keys.into_iter().collect())
    }

    async fn list_exist_keys(&self) -> Result<Vec<Key>, Self::Error> {
        use futures::StreamExt as _;

        // The same lookups `contains_keys` makes, over every key the store names: one at a time
        // through the whole store is what made a large listing slow, so they run a few at a time and
        // the answer keeps the order the listing gave.
        let mut exist = Vec::new();
        let mut checks = futures::stream::iter(self.list_all_keys().await?)
            .map(|key| async move {
                let held = self.holds_content(&key).await?;

                Ok::<_, Error>((key, held))
            })
            .buffered(HOLDS_AT_ONCE);

        while let Some(checked) = checks.next().await {
            let (key, held) = checked?;
            if held {
                exist.push(key);
            }
        }

        Ok(exist)
    }

    async fn remove(&self, key: &Key) -> Result<(), Self::Error> {
        // Dropping from a pack changes its index in place, which is what the lock is for, see
        // `root_state`.
        let state = self.root_state();
        let _packing = state.packing.lock().await;

        // What is dropped is what the key names, and nothing is asked about who else might name it:
        // a chunk is an object like any other, so a key another manifest is speaking for would be
        // dropped out from under it. Storage keeps no account of that, finding what is still
        // spoken for is a cleanup's to do, so removing a key that is still wanted is the caller's
        // to know better than.
        //
        // A key may name an object, a manifest, or a tree node, and the three are three entries in
        // three kinds of pack, so every kind is asked and every loose file is dropped.
        let mut loose = Vec::new();
        for kind in PackKind::ALL {
            let path = self.entry_path(kind, key);

            if exists(&path).await? {
                loose.push(path);
            }
        }

        // Every pack that names the key is asked, not just the first: nothing keeps an entry out of
        // two packs, and one left behind would be a key `remove` said it had taken away and a read
        // would still answer with.
        let mut packed = Vec::new();
        for kind in PackKind::ALL {
            for index in self.packs_of(&state, kind).await? {
                if self
                    .pack_index(&state, kind, index)
                    .await?
                    .is_some_and(|directory| directory.find(key).is_some())
                {
                    packed.push((kind, index));
                }
            }
        }

        if loose.is_empty() && packed.is_empty() {
            return Err(Error::NotFound(*key));
        }

        for path in loose {
            self.drop_entry(&path).await?;
        }

        for (kind, index) in packed {
            self.remove_from_pack(&state, kind, index, key).await?;
        }

        Ok(())
    }
}

impl TransferableBackend for RorolalaStorage {
    const PROTOCOL_MAGIC: ProtocolMagic = *b"ROLASTOR";

    /// The content stored under `key`, or `None` when there is none.
    ///
    /// Content kept as chunks comes back as the whole of it: what a transfer moves is content, and
    /// how this store keeps it is not something the other end is told.
    async fn content(&self, key: &Key) -> Result<Option<Bytes>, Self::Error> {
        match self.read_content(key).await {
            Ok(content) => Ok(Some(content)),
            Err(Error::NotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Stores `content` under `key`, the way this store writes anything.
    ///
    /// The key is checked against the content before anything is written, so content that does not
    /// hash to what it was sent under is refused rather than stored under a name that would read
    /// back wrong.
    async fn accept(&self, key: &Key, content: Vec<u8>) -> Result<(), Self::Error> {
        verify(key, &content)?;

        let magic = content.get(..SNIFF_LEN).unwrap_or(&content);

        // No extension to claim: what arrives from another store is content and a key, and a key
        // names no file. So a container arrives here cut by the rules that read its bytes rather than
        // by the policy that would have claimed it on the sending side, which costs deduplication
        // between the two ends, never the content, because the key is the hash of what was sent.
        let choice = self.choose_for(magic, content.len(), None);
        self.write_content(&content, choice).await?;

        Ok(())
    }
}
