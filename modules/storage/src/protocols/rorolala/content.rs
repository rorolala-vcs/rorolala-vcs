//! What a store keeps, and how it decides to keep it.
//!
//! Content goes down as one object or as a manifest naming chunks, and it is put back together the
//! same way whatever it was when it went in. Which of the two it becomes is settled by
//! [`choice`](super::choice) and carried in as an [`AlgorithmChoice`], so what is here is the laying
//! down of content that has already been decided about.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rorolala_utils_mapped::{Bytes, Mapped};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

use super::RorolalaStorage;
use super::consts::{HOLDS_AT_ONCE, MANIFEST_DIR, PackKind};
use super::entry::{
    collect, exists, key_of, plain_len_of, read_range, temporary_beside, verify, verify_content,
};
use crate::{
    AlgorithmChoice, Chunk, Chunker as _, Codec, Error, FRAME_HEADER_LEN, FRAME_VERSION, Frame,
    Key, Layout, Manifest, PackIndex,
};

/// What [`RorolalaStorage::publish_from`] moved.
///
/// A count of content rather than of files: an object is one key's bytes, and a chunked content is
/// its manifest plus the chunks that manifest names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublishReport {
    /// Every object key the run considered, whether it was already here or written.
    ///
    /// It is the number of `keys` that are whole content plus the chunks named by the manifests
    /// among them, counted once each.
    pub objects: u64,

    /// Every manifest key the run considered, whether it was already here or written.
    pub manifests: u64,

    /// Entries newly written into this store: objects and manifests.
    pub written: u64,
}

impl RorolalaStorage {
    /// Writes `plain` as an object of its own, encoded with `codec`, and answers with its key.
    ///
    /// The key is the hash of `plain`, so writing the same content twice writes the same object
    /// and answers with the same key either time.
    ///
    /// What is already there is taken as whole. An object that exists is not read and hashed back
    /// before a write is skipped: repairing damage here would mean paying for a read and a hash of
    /// every object the store already holds, on every write, for a case that a content-addressed
    /// store meets only once something else has damaged it. What is not taken as whole is a path
    /// that is not a file, a directory where an object belongs is not the object, so the write
    /// goes ahead and fails loudly instead of reporting a success no read could open. Damage found
    /// later is [`Error::Corrupt`] on the read, and repairing it is a cleanup's job.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the object cannot be written.
    pub async fn write_object(&self, plain: &[u8], codec: Codec) -> Result<Key, Error> {
        let key = key_of(plain);

        // A key is the hash of what is under it, so an object that is already there, loose or in a
        // pack, is the very content in hand. Writing it again would only put a loose copy beside a
        // packed one: the same bytes in two places, which is work packing would have to undo. A write
        // therefore writes what is not there, and nothing else.
        if self.holds_object(&key).await? {
            return Ok(key);
        }

        let frame = Frame {
            version: FRAME_VERSION,
            codec,
            layout: Layout::Single,
            plain_len: plain.len() as u64,
        };

        self.write_entry(&self.object_path(&key), &frame, &codec.encode(plain)?)
            .await?;

        Ok(key)
    }

    /// Plans a run of object reads as one batch: where each key is, and every pack opened once.
    ///
    /// A read of a packed entry used to open the pack, seek to the entry and read it, three
    /// hand-overs to a thread that blocks for every chunk of a content. A batch opens each pack it
    /// needs once and reads its entries where they lie, so a content of fifty thousand chunks is a
    /// handful of files opened and a read apiece.
    ///
    /// The plan is made up front rather than as each read arrives because the part that costs
    /// anything is asking the pack indexes: one lookup per key, once, rather than a search per read.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an index or a pack cannot be read.
    pub async fn open_objects(&self, keys: &[Key]) -> Result<ObjectBatch, Error> {
        let state = self.root_state();
        let mut open: BTreeMap<PathBuf, Arc<Mapped>> = BTreeMap::new();
        let mut indexes: Vec<(PathBuf, Arc<PackIndex>)> = Vec::new();

        for index in self.packs_of(&state, PackKind::Object).await? {
            let Some(directory) = self.pack_index(&state, PackKind::Object, index).await? else {
                continue;
            };
            let path = self.pack_path(index);

            // The index was read and the pack taken away before it could be mapped, what dropping a
            // pack's last entry does. A pack that is not there holds nothing, which is the same answer
            // as an index that is not there.
            let map = match Mapped::open(&path) {
                Ok(map) => map,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };

            open.insert(path.clone(), Arc::new(map));
            indexes.push((path, directory));
        }

        let mut plan = BTreeMap::new();
        for key in keys {
            let packed = indexes.iter().find_map(|(path, directory)| {
                directory
                    .find(key)
                    .map(|entry| (path.clone(), entry.offset(), entry.len()))
            });

            let source = match packed {
                Some((pack, offset, len)) => Source::Packed { pack, offset, len },
                None => Source::Loose(self.object_path(key)),
            };

            plan.insert(*key, source);
        }

        Ok(ObjectBatch { plan, open })
    }

    /// Reads the object stored under `key`, loose or in a pack, as it was written in.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if no object is stored under `key`, [`Error::Malformed`] if
    /// what is stored is not framed as this build can read, and [`Error::Corrupt`] if what comes
    /// back does not hash to `key`.
    pub async fn read_object(&self, key: &Key) -> Result<Vec<u8>, Error> {
        Ok(self.read_object_bytes(key).await?.to_vec())
    }

    /// The object stored under `key`, checked against its key, as the ranges it is read as.
    ///
    /// This is what the content paths use, and by the time they are done with it, the last copy is
    /// not one: only a caller that has to have the bytes in one buffer asks for
    /// [`read_object`](Self::read_object).
    ///
    /// # Errors
    ///
    /// As [`read_object`](Self::read_object).
    pub async fn read_object_bytes(&self, key: &Key) -> Result<Bytes, Error> {
        self.open_objects(std::slice::from_ref(key))
            .await?
            .read(key)
            .await
    }

    /// Reads the object stored under `key` for a transfer, without checking it against its key.
    ///
    /// The side taking a transfer checks every entry against the key it arrived under, so what is
    /// saved here is a second pass over every byte that crosses. A local read is
    /// [`read_object`](Self::read_object), which checks.
    ///
    /// # Errors
    ///
    /// Returns what [`read_object`](Self::read_object) does, except [`Error::Corrupt`].
    pub async fn read_object_unchecked(&self, key: &Key) -> Result<Vec<u8>, Error> {
        Ok(self
            .open_objects(std::slice::from_ref(key))
            .await?
            .read_unchecked(key)
            .await?
            .to_vec())
    }

    /// Writes `plain` as a tree node of its own, and answers with its key.
    ///
    /// A node is content-addressed as an object is, and it is kept apart from the objects and the
    /// manifests: a tree node is a version's own shape rather than content a file stands for, and a
    /// walk of the trees is one directory rather than every pack the store holds.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the node cannot be written.
    pub async fn write_tree(&self, plain: &[u8]) -> Result<Key, Error> {
        let key = key_of(plain);

        // A node that is already there is the very bytes in hand, since a key is the hash of what
        // lies under it, so writing it again would only put a second copy where a read finds one.
        if self.holds_tree(&key).await? {
            return Ok(key);
        }

        let frame = Frame {
            version: FRAME_VERSION,
            codec: Codec::Raw,
            layout: Layout::Single,
            plain_len: plain.len() as u64,
        };

        self.write_entry(&self.tree_path(&key), &frame, plain)
            .await?;

        Ok(key)
    }

    /// Reads the tree node stored under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if no node is stored under `key`, [`Error::Malformed`] if what
    /// is stored is not framed as this build can read, and [`Error::Corrupt`] if what comes back
    /// does not hash to `key`.
    pub async fn read_tree(&self, key: &Key) -> Result<Vec<u8>, Error> {
        let Some(mut bytes) = self.entry_of(PackKind::TreeIndex, key).await? else {
            return Err(Error::NotFound(*key));
        };
        let (frame, header) = Frame::decode(&bytes)?;
        if frame.layout != Layout::Single {
            return Err(Error::Malformed);
        }

        bytes.drain(..header);
        let plain = frame.codec.decode_moving(bytes, plain_len_of(&frame)?)?;
        verify(key, &plain)?;

        Ok(plain)
    }

    /// Whether a tree node is stored under `key`, loose or in a pack.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the node cannot be looked for.
    pub async fn holds_tree(&self, key: &Key) -> Result<bool, Error> {
        if exists(&self.tree_path(key)).await? {
            return Ok(true);
        }

        let state = self.root_state();

        Ok(self
            .find_packed_in(&state, PackKind::TreeIndex, key)
            .await?
            .is_some())
    }

    /// The framed entry of `kind` stored under `key`, loose or in a pack.
    async fn entry_of(&self, kind: PackKind, key: &Key) -> Result<Option<Vec<u8>>, Error> {
        match tokio::fs::read(self.entry_path(kind, key)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.packed_head(kind, key, u64::MAX).await
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Writes the manifest of the content stored under `key`, framed as a chunked entry.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the manifest cannot be written.
    pub(crate) async fn write_manifest(
        &self,
        key: &Key,
        manifest: &Manifest,
        codec: Codec,
    ) -> Result<(), Error> {
        // A manifest that is already held, loose or in a manifest pack, says how this content is put
        // back together, and the content under a key is the content the key names, so it is not written
        // again. Writing it again would only put a loose copy beside a packed one. A manifest that is
        // there but does not read is written over: what this leaves behind is one that reads.
        if self.holds_manifest(key).await? {
            return Ok(());
        }

        let plain = manifest.encode();
        let frame = Frame {
            version: FRAME_VERSION,
            codec,
            layout: Layout::Chunked,
            plain_len: plain.len() as u64,
        };

        self.write_entry(&self.manifest_path(key), &frame, &codec.encode(&plain)?)
            .await
    }

    /// Reads the manifest of the content stored under `key`, if it was stored chunked.
    ///
    /// A manifest is read loose where it is loose and out of a manifest pack where it was packed, and
    /// `None` is a content that was stored as one object rather than a manifest, which is not a failure:
    /// how it was cut is not something the key says.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Malformed`] if what is stored is not framed as this build can read.
    pub(crate) async fn read_manifest(&self, key: &Key) -> Result<Option<Manifest>, Error> {
        let Some(mut bytes) = self.manifest_entry(key).await? else {
            return Ok(None);
        };
        let (frame, header) = Frame::decode(&bytes)?;

        if frame.layout != Layout::Chunked {
            return Err(Error::Malformed);
        }

        // The payload is moved down inside the buffer it arrived in rather than copied out of it.
        // A manifest is small, so the move is small, and the alternative is an allocation and a copy
        // of every manifest this store reads.
        bytes.drain(..header);
        let plain = frame.codec.decode_moving(bytes, plain_len_of(&frame)?)?;

        Ok(Some(Manifest::decode(&plain)?))
    }

    /// The content stored under `key`, put back together however it was laid down.
    ///
    /// A manifest is what a cut content has and an object is what a whole one has, and both may be
    /// there at once, a chunk is an object, and a chunk's bytes may be the very content some key
    /// names. The manifest is read first, so which of the two answers is never left to chance; but a
    /// manifest that does not *read* does not decide anything either, and the object under the same
    /// key is the same content, so it is answered with rather than the key being lost to a stray
    /// file beside it.
    ///
    /// The content a manifest makes is checked against the key before it is handed over: a manifest
    /// is not covered by the key, so it may name the right chunks in the wrong order, or chunks of
    /// something else, and what a key promises is the content, not the reading of a manifest.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if no manifest and no object is stored under `key`,
    /// [`Error::Corrupt`] if what is stored does not make the content the key names,
    /// [`Error::Malformed`] if a manifest will not read and there is no object to answer with, and
    /// [`Error::Io`] if the store cannot be read at all.
    pub(super) async fn read_content(&self, key: &Key) -> Result<Bytes, Error> {
        let manifest = match self.read_manifest(key).await {
            Ok(Some(manifest)) => manifest,
            // No manifest at all: the content is whatever is under the key as an object.
            Ok(None) => return self.read_object_bytes(key).await,
            // A manifest that will not read is one nothing can be put back together from; the object
            // under the key is the same content, so it is answered with. What the fallback fails
            // with decides what is reported: only a key with nothing under it leaves the manifest's
            // own failure as the account, while a store that cannot be read and an object that does
            // not hash are both more telling than "malformed".
            Err(Error::Malformed) => return self.whole_or_malformed(key).await,
            Err(error) => return Err(error),
        };

        match self.assemble(&manifest).await {
            // Every chunk is whole in itself, `read_object` checked that, but the manifest that
            // put them in order is not covered by the key, so the whole is checked on its own. A
            // per-chunk check that passed is not the check a key promises.
            Ok(content) if verify_content(key, &content).is_ok() => Ok(content),
            Ok(_) => self.whole_or_corrupt(key).await,
            // The chunks cannot be put back together, one is gone, or longer than the manifest says.
            // The whole content may still be under the key, beside the manifest (see `write_content`),
            // and a key is the hash of the whole content, so what is there is the same content the
            // manifest would have made. If it is not there, what went wrong with the manifest is what
            // is reported, unless the fallback itself failed in a way that says more: a store that
            // cannot be read is not content that does not add up, and an object that does not hash is
            // not a manifest that reads wrong.
            Err(error) => match self.read_object_bytes(key).await {
                Ok(content) => Ok(content),
                Err(Error::Io(failure)) => Err(Error::Io(failure)),
                Err(Error::Corrupt(corrupt)) => Err(Error::Corrupt(corrupt)),
                Err(_) => Err(error),
            },
        }
    }

    /// The object stored under `key`, or the malformed manifest there is nothing else to report.
    ///
    /// This is what a manifest that will not read is answered with. The object beside it is the same
    /// content, so a read that works answers the key; a read that fails for its own reason is the
    /// better account of the store (an unreadable disk, or an object that does not hash) and only
    /// a key with no object under it leaves the manifest's failure as what is reported.
    async fn whole_or_malformed(&self, key: &Key) -> Result<Bytes, Error> {
        match self.read_object_bytes(key).await {
            Ok(content) => Ok(content),
            Err(Error::NotFound(_)) => Err(Error::Malformed),
            Err(error) => Err(error),
        }
    }

    /// The object stored under `key`, or a corruption of it when no such object is there.
    ///
    /// This is what a manifest that does not make the content the key names is answered with: the
    /// content may still be under the key as one object, and a whole write leaves it there beside a
    /// manifest, see `write_content`. If it is not, what the key promises is not in the store, and
    /// the key is corrupt rather than missing: a manifest for it is there, and says it was stored.
    async fn whole_or_corrupt(&self, key: &Key) -> Result<Bytes, Error> {
        match self.read_object_bytes(key).await {
            Ok(content) => Ok(content),
            // The fallback's own failure is the more telling one for an I/O problem: the store is
            // failing rather than holding content that does not add up.
            Err(Error::Io(error)) => Err(Error::Io(error)),
            Err(_) => Err(Error::Corrupt(*key)),
        }
    }

    /// The content a manifest names, put back together from the objects it names.
    ///
    /// What the manifest says each chunk should be long is checked against what comes back: a
    /// manifest is the only place that is written down, and one that disagrees with the objects it
    /// names is a store that does not hold together rather than content to be handed on.
    ///
    /// The pieces are laid end to end as they are, and none of them is copied: a chunk stored as it
    /// is comes back as a range of the pack it sits in, so putting a content together costs the
    /// lengths and nothing of the bytes.
    async fn assemble(&self, manifest: &Manifest) -> Result<Bytes, Error> {
        // The chunks are planned as one read rather than one read each: a batch finds every chunk
        // and maps every pack once, where a read per chunk would walk the packs again for each of
        // them. A content of fifty thousand chunks is fifty thousand walks otherwise.
        //
        // Each chunk is checked against its own key, and the whole is checked against the content's
        // key after this returns. Neither check can stand in for the other: a chunk that reads but
        // holds another content is corrupt under its own key, and chunks that are each whole can
        // still be in the wrong order, which only the whole check sees.
        let keys: Vec<Key> = manifest.chunks().iter().map(Chunk::key).collect();
        let batch = self.open_objects(&keys).await?;
        let mut content = Bytes::default();

        for chunk in manifest.chunks() {
            let piece = batch.read(&chunk.key()).await?;
            if piece.len() != chunk.len() {
                return Err(Error::Malformed);
            }

            content.push(piece);
        }

        Ok(content)
    }

    /// Writes the content stored under `key` to `path`, one chunk at a time where it is cut.
    ///
    /// This is what a checkout does, and it is [`read_content`](Self::read_content) without the whole
    /// content in hand: each chunk is written as it is read and hashed as it goes, so a large content
    /// costs a buffer the size of one chunk rather than the size of the content. The file is laid
    /// down beside where it belongs and moved into place only once the whole hashes to `key`, so a
    /// failed extract leaves no half file.
    ///
    /// Which of the two a key is kept as is decided the same way a read decides it, and a chunked
    /// content that cannot be put together falls back to the object beside it, the same way round.
    ///
    /// # Errors
    ///
    /// Returns what [`read_content`](Self::read_content) returns, and [`Error::Io`] if the file cannot
    /// be written.
    pub(super) async fn extract_content(&self, key: &Key, path: &Path) -> Result<(), Error> {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let manifest = match self.read_manifest(key).await {
            Ok(manifest) => manifest,
            // A manifest that will not read is answered with the object under the key, the same way
            // round a read takes the two: only a key with nothing under it leaves the manifest's
            // failure as the account.
            Err(Error::Malformed) => {
                return match self.extract_whole(key, path).await {
                    Ok(()) => Ok(()),
                    Err(Error::NotFound(_)) => Err(Error::Malformed),
                    Err(error) => Err(error),
                };
            }
            Err(error) => return Err(error),
        };

        if let Some(manifest) = manifest {
            match self.extract_chunked(&manifest, key, path).await {
                Ok(()) => return Ok(()),
                // The chunks cannot be put back together, or what they make does not hash to the key.
                // The object under the key is the same content, so it is tried, and its own failure
                // decides what is reported, the same way `read_content` decides.
                Err(error) => {
                    return match self.extract_whole(key, path).await {
                        Ok(()) => Ok(()),
                        Err(Error::Io(failure)) => Err(Error::Io(failure)),
                        Err(Error::Corrupt(corrupt)) => Err(Error::Corrupt(corrupt)),
                        Err(_) => Err(error),
                    };
                }
            }
        }

        self.extract_whole(key, path).await
    }

    /// Writes the content a manifest names to `path`, one chunk at a time.
    async fn extract_chunked(
        &self,
        manifest: &Manifest,
        key: &Key,
        path: &Path,
    ) -> Result<(), Error> {
        let keys: Vec<Key> = manifest.chunks().iter().map(Chunk::key).collect();
        let batch = self.open_objects(&keys).await?;
        let temporary = temporary_beside(path)?;
        let mut file = tokio::fs::File::create(&temporary).await?;
        let mut hasher = blake3::Hasher::new();

        let result = self
            .write_chunks(manifest, &batch, &mut file, &mut hasher)
            .await;

        // The whole is checked against the key: a manifest is not covered by the key, so chunks that
        // are each whole can still be in the wrong order, and the whole is what the key promises and
        // the whole is what is checked.
        let result = match result {
            Ok(()) if Key::new(*hasher.finalize().as_bytes()) != *key => Err(Error::Corrupt(*key)),
            result => result,
        };

        finish(temporary, path, file, result).await
    }

    /// Writes each chunk of `manifest` to `file`, hashing the bytes as they go.
    async fn write_chunks(
        &self,
        manifest: &Manifest,
        batch: &ObjectBatch,
        file: &mut tokio::fs::File,
        hasher: &mut blake3::Hasher,
    ) -> Result<(), Error> {
        for chunk in manifest.chunks() {
            let piece = batch.read(&chunk.key()).await?;
            if piece.len() != chunk.len() {
                return Err(Error::Malformed);
            }

            for part in piece.parts() {
                hasher.update(part);
                file.write_all(part).await?;
            }
        }

        Ok(())
    }

    /// Writes the whole object stored under `key` to `path`, streaming it when it is stored as it is.
    async fn extract_whole(&self, key: &Key, path: &Path) -> Result<(), Error> {
        let batch = self.open_objects(std::slice::from_ref(key)).await?;
        let temporary = temporary_beside(path)?;
        let mut file = tokio::fs::File::create(&temporary).await?;
        let mut hasher = blake3::Hasher::new();

        match batch.stream_raw(key, &mut hasher, &mut file).await {
            Ok(true) => {
                let result = if Key::new(*hasher.finalize().as_bytes()) == *key {
                    Ok(())
                } else {
                    Err(Error::Corrupt(*key))
                };

                finish(temporary, path, file, result).await
            }
            // The bytes are not the content as they lie, a compressed entry, so the entry is read and
            // decoded whole: a compressed object is the case a stream cannot serve, and it is the
            // smaller of the two on disk for that reason.
            Ok(false) => {
                drop(file);
                let _ = tokio::fs::remove_file(&temporary).await;

                let content = batch.read(key).await?;
                let bytes = content.as_slice().ok_or(Error::Malformed)?;

                super::entry::write_whole(path, bytes).await
            }
            Err(error) => {
                drop(file);
                let _ = tokio::fs::remove_file(&temporary).await;

                Err(error)
            }
        }
    }

    /// Which of `keys` this store cannot produce again.
    ///
    /// This is what a side says when it is asked whether it holds what it was just given: a key is
    /// confirmed only when the content under it reads back, a content kept as chunks is put back
    /// together, every chunk read, and the whole checked against its key. A manifest that reads
    /// while the chunks it names are gone is **not** confirmed: a manifest is how content is put
    /// back together, and content that cannot be put back together is what a sync carried nothing
    /// for. A caller that means to ask about a manifest and nothing else asks
    /// [`manifest_of`](Self::manifest_of) instead.
    ///
    /// What it costs is a read of every content asked about: this is a check, not a lookup, and a
    /// lookup is the thing whose answer was not trusted in the first place.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the store cannot be read at all, which is a store that is failing
    /// rather than a key that is not here.
    pub async fn unreadable(&self, keys: &[Key]) -> Result<Vec<Key>, Error> {
        let mut missing = Vec::new();

        for key in keys {
            match self.read_content(key).await {
                Ok(_) => {}
                // A store that cannot be read is not content that is not here: the first says the
                // answer is not known, and reporting it as a missing key would say it is.
                Err(Error::Io(error)) => return Err(Error::Io(error)),
                // Anything else, nothing under the key, a manifest that will not read, a chunk that
                // is gone, content that does not hash to its key, is a key this store cannot produce.
                Err(_) => missing.push(*key),
            }
        }

        Ok(missing)
    }

    /// Carries content from another store of the same kind into this one.
    ///
    /// It is how a staging store's content is made part of the work's own store: what is named here
    /// is moved by content, so a key this store already holds is not written again and a key it does
    /// not hold is read from `source` and written here. A chunked content is carried as its manifest
    /// and the chunks the manifest names, and a whole one as the object under the key.
    ///
    /// The copy is by content rather than by file layout: the bytes are read back through `source`
    /// and written this store's own way, so a source kept with another codec is a key that still
    /// names the same content. What is written is compacted by this store's own codec choice.
    ///
    /// `keys` names content, not chunks: a chunk named by a manifest is carried with it, and naming
    /// one on its own carries that chunk's bytes as an object.
    ///
    /// What has to cross is worked out before a byte of it is read, and then read through one batch
    /// of the source and written through one batch of this store: a content of ten thousand chunks
    /// is a handful of files opened per store and two packs, rather than a walk of every pack per
    /// chunk and ten thousand loose files. The manifest is written loose, after the chunks it names
    /// are published, so a manifest a reader can find is one whose content can be put together.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] when `source` cannot produce a key or a chunk it names,
    /// [`Error::Corrupt`] when what it produces does not hash to its key, and whatever reading or
    /// writing fails with. A key that is already here is not read at all.
    pub async fn publish_from(&self, source: &Self, keys: &[Key]) -> Result<PublishReport, Error> {
        let mut report = PublishReport::default();
        let mut objects = BTreeSet::new();
        let mut manifests = BTreeSet::new();

        // What has to cross, decided without reading a byte of it. A key is looked up once against
        // this store's packs, which is what a publish of many chunks spends its time in otherwise.
        let state = self.root_state();
        let mut plans: Vec<Planned> = Vec::new();

        for key in keys {
            let mut entries = Vec::new();

            if let Some(manifest) = source.read_manifest(key).await? {
                for chunk in manifest.chunks() {
                    let chunk_key = chunk.key();
                    if !objects.insert(chunk_key) {
                        continue;
                    }

                    if !self.holds_object_in(&state, &chunk_key).await? {
                        entries.push(chunk_key);
                    }
                }

                plans.push(Planned {
                    key: *key,
                    manifest: Some(manifest),
                    entries,
                });
            } else {
                if objects.insert(*key) && !self.holds_object_in(&state, key).await? {
                    entries.push(*key);
                }

                plans.push(Planned {
                    key: *key,
                    manifest: None,
                    entries,
                });
            }
        }

        // One batch of the source for every entry that is to cross, and one batch here for what
        // arrives: each store's packs are opened once, and the entries are laid down in the order the
        // manifests name them.
        let needed: Vec<Key> = plans
            .iter()
            .flat_map(|plan| plan.entries.iter().copied())
            .collect();
        let reads = if needed.is_empty() {
            None
        } else {
            Some(source.open_objects(&needed).await?)
        };
        let mut write = self.begin_batch_with_codec(self.codec).await;
        let mut broken: BTreeSet<Key> = BTreeSet::new();

        if let Some(reads) = &reads {
            for plan in &plans {
                for entry in &plan.entries {
                    match reads.read(entry).await {
                        Ok(bytes) => {
                            // A written entry is one object, so what was read is one range or one
                            // buffer, and the batch takes it as it is rather than as a copy.
                            let plain = bytes.as_slice().ok_or(Error::Malformed)?;

                            write.add(entry, plain).await?;
                            report.written += 1;
                        }
                        // A chunk that is not there is the manifest not making a content, which the
                        // object beside it may still do: the same answer a read takes.
                        Err(Error::NotFound(_)) => {
                            broken.insert(plan.key);
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
        }

        write.publish().await?;

        for plan in &plans {
            let Some(manifest) = &plan.manifest else {
                continue;
            };

            if !broken.contains(&plan.key) {
                if manifests.insert(plan.key) && !self.holds_manifest(&plan.key).await? {
                    self.put_manifest(&plan.key, manifest).await?;
                    report.written += 1;
                }

                continue;
            }

            // The manifest does not make a content: the object under the key may still be the
            // content, and it is asked for only here, on the path where the chunks did not come.
            if !objects.insert(plan.key) || self.holds_object_in(&state, &plan.key).await? {
                continue;
            }

            let bytes = source.read_object(&plan.key).await?;
            self.write_object(&bytes, self.codec).await?;
            report.written += 1;
        }

        report.objects = u64::try_from(objects.len()).unwrap_or(u64::MAX);
        report.manifests = u64::try_from(manifests.len()).unwrap_or(u64::MAX);

        Ok(report)
    }

    /// How many bytes the content stored under `key` is carried to another store as, read without
    /// taking the content apart.
    ///
    /// A content kept as chunks is carried as its manifest and then the chunks it names, whose
    /// lengths the manifest already says; one kept whole is carried as the object itself, whose
    /// length the frame in front of it records. Neither path reads the content, so a caller that
    /// only wants to say how much is going to move does not pay for the moving.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if nothing is stored under `key`, [`Error::Malformed`] if what
    /// is stored is not framed as this build can read, and [`Error::Io`] if it cannot be read.
    pub async fn carried_len(&self, key: &Key) -> Result<u64, Error> {
        if let Some(manifest) = self.read_manifest(key).await? {
            // The manifest and the content are carried one after the other, so the sum is checked
            // rather than left to wrap: a manifest read here has lengths that add up, but what is
            // being added to them is the manifest's own encoding, which is on top of that.
            let content = manifest.checked_content_len().ok_or(Error::Malformed)?;
            let encoded = u64::try_from(manifest.encode().len()).map_err(|_| Error::Malformed)?;

            return content.checked_add(encoded).ok_or(Error::Malformed);
        }

        let Some(head) = self.entry_head(PackKind::Object, key).await? else {
            return Err(Error::NotFound(*key));
        };
        let (frame, _) = Frame::decode(&head)?;

        Ok(frame.plain_len)
    }

    /// The front of the entry of `kind` stored under `key`: enough of its frame to read its length.
    ///
    /// The entry is read loose where it is loose and out of a pack where it was packed, and only as
    /// much of it as a frame takes, see [`FRAME_HEADER_LEN`], so an object too small to hold one is
    /// the whole of what is read.
    async fn entry_head(&self, kind: PackKind, key: &Key) -> Result<Option<Vec<u8>>, Error> {
        let path = self.entry_path(kind, key);

        match tokio::fs::metadata(&path).await {
            Ok(metadata) => {
                let take = metadata.len().min(FRAME_HEADER_LEN as u64);

                Ok(Some(read_range(&path, 0, take).await?))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.packed_head(kind, key, FRAME_HEADER_LEN as u64).await
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Stores `content`, written with `choice`, and answers with its key.
    ///
    /// This is a write with the file already in hand: what a caller has is bytes rather than a path
    /// to them, which is what a transfer has.
    ///
    /// The chunks are laid down through a [batch](RorolalaStorage::begin_batch), not one file each:
    /// a content cut into thousands of chunks would otherwise be thousands of creates and renames,
    /// which is where a large write spends its time. The manifest is written afterwards, and loose,
    /// so that it is readable as soon as the chunks it names are published rather than before.
    pub(super) async fn write_content(
        &self,
        content: &[u8],
        choice: AlgorithmChoice,
    ) -> Result<Key, Error> {
        let key = key_of(content);
        let ranges = choice.chunking().split(content);

        // One chunk is not a cutting: it is the content itself, laid down as a single object.
        if ranges.len() < 2 {
            self.write_object(content, choice.codec()).await?;
            // The object is the entry now, so a manifest that put the content together another way
            // is not. A manifest is safe to drop where an object is not: nothing ever refers to
            // one, while an object may be a chunk some other manifest is speaking for.
            self.drop_entry(&self.manifest_path(&key)).await?;

            return Ok(key);
        }

        let mut manifest = Manifest::default();
        let mut batch = self.begin_batch_with_codec(choice.codec()).await;
        // The store is looked at once rather than once a chunk: every lookup a run makes shares the
        // same root and the same packs, and `root_state` canonicalises the root for every call.
        let state = self.root_state();

        for range in ranges {
            let chunk = &content[range];
            let chunk_key = key_of(chunk);

            // A chunk the store already holds is not written again, wherever it is held: a chunk is
            // an object like any other, and writing it a second time would leave the same bytes in
            // two places. The batch checks the run it is writing for the same reason.
            if !self.holds_object_in(&state, &chunk_key).await? {
                batch.add(&chunk_key, chunk).await?;
            }

            manifest.push(Chunk::new(chunk_key, chunk.len() as u64));
        }

        // The chunks are published before the manifest is written: a manifest a reader can find
        // before the chunks it names is a content the store claims and cannot put back together,
        // while chunks with no manifest are objects nothing refers to.
        batch.publish().await?;

        // The object a whole write would have left is deliberately left where it is: it may be a
        // chunk another manifest is speaking for, and a chunk is an object like any other.
        self.write_manifest(&key, &manifest, choice.codec()).await?;

        Ok(key)
    }

    /// Whether the content stored under `key` can be put back together.
    ///
    /// A cut content is held when its chunks are, not when a file with its name is: what a key
    /// promises is the content, and the content is the chunks. A manifest that does not read, or one
    /// whose chunks are not all there, does not decide anything either, so what the key promises
    /// rests on the object beside it, the same answer a read gives, and the same way round. A key
    /// that names a tree node is held as well: a node is what a tree version is made of, and a
    /// transfer asks about keys rather than about kinds.
    pub(super) async fn holds_content(&self, key: &Key) -> Result<bool, Error> {
        use futures::StreamExt as _;

        // A key names a tree node as readily as it names content: a transfer asks about keys, and
        // which kind holds one is the store's business rather than the asker's.
        if self.holds_tree(key).await? {
            return Ok(true);
        }

        let manifest = match self.read_manifest(key).await {
            Ok(manifest) => manifest,
            Err(Error::Malformed) => None,
            Err(error) => return Err(error),
        };

        let Some(manifest) = manifest else {
            return self.holds_object(key).await;
        };

        // A content of many chunks is a run of lookups and nothing else, and this is the loop a
        // large one spends its time in. They run a few at a time, see `HOLDS_AT_ONCE`, and a chunk
        // that is not there ends the run rather than waiting for the rest to be asked about.
        let mut checks = futures::stream::iter(manifest.chunks().iter().map(Chunk::key))
            .map(|chunk| async move { self.holds_object(&chunk).await })
            .buffered(HOLDS_AT_ONCE);

        while let Some(held) = checks.next().await {
            if !held? {
                return self.holds_object(key).await;
            }
        }

        Ok(true)
    }

    /// Whether an object is stored under `key`, loose or in a pack.
    ///
    /// A packed object is held when a pack's index names it, whether or not the pack's file is still
    /// there: the index is what a lookup reads, and what a read does with a pack that has gone is
    /// answer with nothing rather than claim the object is there. See
    /// [`StorageBackend::contains_keys`](crate::StorageBackend::contains_keys).
    pub(super) async fn holds_object(&self, key: &Key) -> Result<bool, Error> {
        self.holds_object_in(&self.root_state(), key).await
    }

    /// Whether an object is stored under `key`, under a state the caller already holds.
    ///
    /// It is [`holds_object`](Self::holds_object) for a run of lookups that shares one
    /// [`root_state`](RorolalaStorage::root_state) rather than canonicalising the root once a chunk.
    pub(super) async fn holds_object_in(
        &self,
        state: &super::pack::RootState,
        key: &Key,
    ) -> Result<bool, Error> {
        if exists(&self.object_path(key)).await? {
            return Ok(true);
        }

        Ok(self
            .find_packed_in(state, PackKind::Object, key)
            .await?
            .is_some())
    }

    /// Whether the content stored under `key` is kept as a manifest of chunks.
    ///
    /// A manifest is what a cut content has and an object is what a whole one has, and the two are
    /// stored apart, see [`Manifest`], so this says which of the two a key is kept as. A manifest
    /// that is there but does not read is not one anything can be put back together from, so it is
    /// answered as an object, the same way round a read takes the two.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the manifest cannot be looked for.
    pub async fn holds_manifest(&self, key: &Key) -> Result<bool, Error> {
        match self.read_manifest(key).await {
            Ok(manifest) => Ok(manifest.is_some()),
            Err(Error::Malformed) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The manifest kept under `key`, if the content is kept as chunks.
    ///
    /// A manifest is what says how a cut content is put back together, so this is what a caller
    /// needs to carry a content that is kept as chunks to another store, rather than carrying the
    /// content and letting the other end cut it all over again. What it names are the chunks, which
    /// are objects like any other and are read with `read_object`.
    ///
    /// [`put_manifest`](Self::put_manifest) is the other half: a manifest that came from another
    /// store is written down with it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the manifest cannot be looked for, and [`Error::Malformed`] if what
    /// is there does not read as a manifest.
    pub async fn manifest_of(&self, key: &Key) -> Result<Option<Manifest>, Error> {
        self.read_manifest(key).await
    }

    /// Keeps `manifest` as how the content under `key` is put back together.
    ///
    /// This is how a manifest that arrived from another store is written down: the chunks it names
    /// are the other store's to send, and until they are here the store does not hold the content
    /// the key promises. What is written is framed the store's own way, so a manifest from a store
    /// that was told to cut differently still reads here as a manifest.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the manifest cannot be written.
    pub async fn put_manifest(&self, key: &Key, manifest: &Manifest) -> Result<(), Error> {
        self.write_manifest(key, manifest, self.codec).await
    }

    /// Every key the store keeps a manifest for, and nothing else.
    ///
    /// A manifest is kept apart from the objects, see [`Manifest`], so what is here is the whole of
    /// what the store was told to cut, whether each manifest is loose or in a pack, and nothing of what
    /// it was told to keep whole. A manifest whose chunks have gone is still listed: it is still what
    /// the store was told to keep, and what is missing is found on the read that asks for it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the manifests cannot be listed.
    pub async fn list_manifest_keys(&self) -> Result<Vec<Key>, Error> {
        let mut keys = BTreeSet::new();
        collect(&self.root.join(MANIFEST_DIR), &mut keys).await?;

        let state = self.root_state();
        for index in self.packs_of(&state, PackKind::Manifest).await? {
            let Some(directory) = self.pack_index(&state, PackKind::Manifest, index).await? else {
                continue;
            };

            for entry in directory.entries() {
                keys.insert(entry.key());
            }
        }

        Ok(keys.into_iter().collect())
    }
}

/// One key's share of a publish, as it was worked out before any byte was read.
///
/// See [`RorolalaStorage::publish_from`], which reads the manifest of every key once, plans the
/// entries that have to cross, and then reads and writes them as two batches rather than a file at a
/// time.
struct Planned {
    /// The key being carried.
    key: Key,
    /// How the source keeps it cut, when it keeps it cut at all.
    manifest: Option<Manifest>,
    /// The entries to read from the source and write here, in the manifest's order.
    ///
    /// Empty is every entry already held: a key this store holds is not read at all.
    entries: Vec<Key>,
}

/// Where one object's bytes are, as [`RorolalaStorage::open_objects`] planned them.
enum Source {
    /// A file of its own, under the store's loose layout.
    Loose(PathBuf),
    /// A run of a pack, at `offset` and `len` bytes long.
    Packed {
        /// The pack the entry is in.
        pack: PathBuf,
        /// Where the entry starts in it.
        offset: u64,
        /// How long the entry is, frame and payload together.
        len: u64,
    },
}

/// One entry read, carried to a thread that may block.
///
/// A mapping faults a page at a time on the thread that touches it, so the read is made where a
/// blocking read was made before it: the batch's chunks then overlap rather than queue.
enum Read {
    /// An entry of its own, mapped when it is read.
    Loose(PathBuf),
    /// A range of a pack the batch has already mapped.
    Packed {
        /// The mapped pack.
        map: Arc<Mapped>,
        /// Where the entry begins.
        offset: u64,
        /// How long it is, frame and payload together.
        len: u64,
    },
}

impl Read {
    /// The content this read names, handed back as the ranges of the file it lies in.
    fn of(self, key: &Key) -> Result<Bytes, Error> {
        let (map, at, total) = match self {
            Self::Loose(path) => {
                let map = match Mapped::open(&path) {
                    Ok(map) => Arc::new(map),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Err(Error::NotFound(*key));
                    }
                    Err(error) => return Err(error.into()),
                };
                let total = map.len();

                (map, 0, total)
            }
            Self::Packed { map, offset, len } => {
                let at = usize::try_from(offset).map_err(|_| Error::Malformed)?;
                let total = usize::try_from(len).map_err(|_| Error::Malformed)?;

                (map, at, total)
            }
        };

        let end = at.checked_add(total).ok_or(Error::Malformed)?;
        let head_end = at
            .checked_add(total.min(FRAME_HEADER_LEN))
            .ok_or(Error::Malformed)?;
        let head = map.get(at..head_end).ok_or(Error::Malformed)?;
        let (frame, header) = Frame::decode(head)?;
        if header > total {
            return Err(Error::Malformed);
        }

        // An object is the content itself; a manifest is how content was put together, and it is
        // not stored where an object is.
        if frame.layout != Layout::Single {
            return Err(Error::Malformed);
        }

        let plain_len = plain_len_of(&frame)?;
        let payload = at.saturating_add(header)..end;

        match frame.codec {
            Codec::Raw => {
                // What is stored as it is is the content as it lies, so the range is the content: a
                // length the frame disagrees with is a store that does not hold together.
                if payload.end.saturating_sub(payload.start) != plain_len {
                    return Err(Error::Malformed);
                }

                Bytes::mapped(map, payload).ok_or(Error::Malformed)
            }
            codec => {
                let encoded = map.get(payload).ok_or(Error::Malformed)?;

                Ok(Bytes::from(codec.decode(encoded, plain_len)?))
            }
        }
    }
}

/// A run of object reads planned as one batch, with every pack they need mapped once.
///
/// This is what a content of many chunks is read through: the packs are mapped here rather than per
/// chunk, and each read is a range of the mapping the batch holds. See
/// [`RorolalaStorage::open_objects`].
pub struct ObjectBatch {
    /// Where each key's bytes are.
    plan: BTreeMap<Key, Source>,
    /// The packs the plan names, mapped.
    open: BTreeMap<PathBuf, Arc<Mapped>>,
}

impl ObjectBatch {
    /// The content stored under `key`, read where the plan says it is.
    ///
    /// A key the batch was not planned for is [`Error::NotFound`], as is one planned for that turns
    /// out to have nothing under it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if nothing is stored under `key`, [`Error::Malformed`] if what is
    /// stored is not framed as this build can read, [`Error::Corrupt`] if it does not hash to `key`,
    /// and [`Error::Io`] if a read failed.
    pub async fn read(&self, key: &Key) -> Result<Bytes, Error> {
        self.read_where(key, true).await
    }

    /// Reads `key`, checking it against its key when `verify` says to.
    ///
    /// The bytes come back as the ranges of the files they were read from rather than as a copy of
    /// them: an entry stored as it is *is* its payload, so the range of the pack, or of the loose
    /// file, is the content. Only an entry a codec has to undo becomes a buffer of its own.
    ///
    /// The read itself is handed to a thread that may block, as the `pread` it replaces was: a
    /// mapping faults a page at a time on the thread that touches it, and a batch of chunks is read
    /// for the reads to overlap rather than to wait one behind another.
    async fn read_where(&self, key: &Key, check: bool) -> Result<Bytes, Error> {
        let Some(source) = self.plan.get(key) else {
            return Err(Error::NotFound(*key));
        };
        let key = *key;

        let read = match source {
            Source::Loose(path) => Read::Loose(path.clone()),
            Source::Packed { pack, offset, len } => Read::Packed {
                map: Arc::clone(self.open.get(pack).ok_or(Error::NotFound(key))?),
                offset: *offset,
                len: *len,
            },
        };

        let content = tokio::task::spawn_blocking(move || read.of(&key))
            .await
            .map_err(|error| Error::Io(std::io::Error::other(error)))??;

        if check {
            verify_content(&key, &content)?;
        }

        Ok(content)
    }

    /// As [`read`](Self::read), without checking the content against its key.
    ///
    /// What this is for is the side sending a transfer: the side taking it checks every entry against
    /// the key it arrived under, which is the boundary that matters, and hashing it again here is a
    /// second pass over every byte that crosses. What a corrupt local entry costs is that the other
    /// side refuses it, which is the same answer this side's own check would give, one call later.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read), except [`Corrupt`](Error::Corrupt).
    pub async fn read_unchecked(&self, key: &Key) -> Result<Bytes, Error> {
        self.read_where(key, false).await
    }

    /// Streams the object stored under `key` into `file` when it is stored as it is.
    ///
    /// `true` is the object having been written and every byte of it fed to `hasher`. `false` is an
    /// entry whose bytes are not the content as they lie, a compressed one, which the caller has to
    /// read and decode instead: this is the whole-object case of an extract, and the caller falls
    /// back to [`read`](Self::read).
    async fn stream_raw(
        &self,
        key: &Key,
        hasher: &mut blake3::Hasher,
        file: &mut tokio::fs::File,
    ) -> Result<bool, Error> {
        let Some(source) = self.plan.get(key) else {
            return Err(Error::NotFound(*key));
        };

        let (mut reader, offset, total) = match source {
            Source::Loose(path) => {
                let file = match tokio::fs::File::open(path).await {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Err(Error::NotFound(*key));
                    }
                    Err(error) => return Err(error.into()),
                };
                let total = file.metadata().await?.len();

                (file, 0, total)
            }
            Source::Packed { pack, offset, len } => {
                // Opened afresh rather than shared with the batch's handles: this reads in order and
                // moves the cursor, and a second stream over the same handle would share it.
                let file = match tokio::fs::File::open(pack).await {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Err(Error::NotFound(*key));
                    }
                    Err(error) => return Err(error.into()),
                };

                (file, *offset, *len)
            }
        };

        reader.seek(std::io::SeekFrom::Start(offset)).await?;

        let total = usize::try_from(total).map_err(|_| Error::Malformed)?;
        let mut header = vec![0_u8; total.min(FRAME_HEADER_LEN)];
        reader.read_exact(&mut header).await?;
        let (frame, header) = Frame::decode(&header)?;
        if frame.layout != Layout::Single || frame.codec != Codec::Raw {
            return Ok(false);
        }
        if header > total {
            return Err(Error::Malformed);
        }

        let mut left = total - header;
        if u64::try_from(left).unwrap_or(u64::MAX) != frame.plain_len {
            return Err(Error::Malformed);
        }

        let mut buffer = vec![0_u8; 64 * 1024];
        while left > 0 {
            let take = left.min(buffer.len());
            let read = reader.read(&mut buffer[..take]).await?;
            if read == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }

            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read]).await?;
            left -= read;
        }

        Ok(true)
    }
}

/// Flushes `file` and moves the temporary into place when the write succeeded, and drops it when it
/// did not, so a failed extract leaves no half file and no temporary beside it.
async fn finish(
    temporary: PathBuf,
    path: &Path,
    mut file: tokio::fs::File,
    result: Result<(), Error>,
) -> Result<(), Error> {
    let result = match result {
        Ok(()) => file.flush().await.map_err(Error::from),
        Err(error) => Err(error),
    };
    drop(file);

    match result {
        Ok(()) => match tokio::fs::rename(&temporary, path).await {
            Ok(()) => Ok(()),
            // A move that fails, the target being a directory or on another filesystem, leaves the
            // written temporary beside it, which nothing will ever read.
            Err(error) => {
                let _ = tokio::fs::remove_file(&temporary).await;

                Err(error.into())
            }
        },
        Err(error) => {
            let _ = tokio::fs::remove_file(&temporary).await;

            Err(error)
        }
    }
}
