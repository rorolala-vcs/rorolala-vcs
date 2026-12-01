//! Packs: many entries in one file, and the index that says where each one sits.
//!
//! A pack is a place entries live rather than a thing a caller knows about, so it holds them exactly
//! as they sat loose and is found, and committed, by its index. The work here is keeping that true
//! when packs are written, read, and taken apart again.
//!
//! A pack holds one [kind](PackKind) of entry: objects, which are the content itself, manifests,
//! which say how a chunked content was cut, or tree nodes, which are what a tree version is made of.
//! A pack number names one pack of one kind, the kinds are told apart by where their indexes sit, and
//! by nothing else, so an object and a manifest under one key are two entries in two packs, and
//! neither is mistaken for the other.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, SystemTime};

use rorolala_chunking::Chunker as _;
use rorolala_utils_mapped::{Bytes, Mapped};
use rorolala_utils_progress::{Progress, Task};
use tokio::sync::Mutex as AsyncMutex;

use super::RorolalaStorage;
use super::consts::{MANIFEST_DIR, OBJECTS_DIR, PACKED_DIR, PackKind, TREE_DIR};
use super::entry::{
    collect, is_directory, key_of, read_range, sync_directory, write_whole_durably,
};
use super::paths::index_of_pack;
use crate::{
    AlgorithmChoice, Chunk as ManifestChunk, Codec, Error, FRAME_VERSION, Frame, Key, Layout,
    LockingGuard, Manifest, PackEntry, PackIndex,
};

impl LockingGuard<RorolalaStorage> {
    /// Packs the loose entries stored under `keys`, of either kind, into packs of their own.
    ///
    /// This is packing with the store's lock held, and the lock is what this is for: a pack is read,
    /// changed and written back, so two runs doing that at once would each write a pack that had
    /// forgotten the other's. The guard holds the lock for the whole of the packing, so a run with a
    /// guard is the only one packing, a run that would rather not wait for another finds the store
    /// locked and is told so.
    ///
    /// What a pack holds is each entry exactly as it sat loose, the frame and all, so an entry that
    /// moves into a pack is the same bytes in a different place, and every read that worked before it
    /// moved works after. This is the whole of why packing is safe to do at any time and safe to leave
    /// undone: nothing about an entry depends on how many of them share a file.
    ///
    /// A key may be loose as an object, as a manifest, or as both, and the two are different entries:
    /// each is packed unless a pack of its own kind already names it. What is written goes into as many
    /// packs as the store's `max_pack_size` allows, one kind of entry to a pack, so a batch larger
    /// than that limit is laid down as several packs rather than one file no bound holds. A batch with
    /// nothing loose among it makes no pack at all.
    ///
    /// Whether a pack was made is all this answers: the number a pack was given is the store's own
    /// business, and what a caller wanted to know is whether the entries it handed over changed
    /// anything.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack or its index cannot be written, and [`Error::Malformed`]
    /// if a path it needs cannot be named.
    pub async fn pack(&self, keys: &[Key]) -> Result<bool, Error> {
        let store: &RorolalaStorage = self;

        store.pack(keys).await
    }

    /// Lays the store's entries out afresh, so that as few packs hold them as the size limit allows.
    ///
    /// This is [`pack`](Self::pack) widened to the whole store, and it is held the same way: the
    /// laying out happens with the store's lock on, so it is not done twice at once, and a run that
    /// cannot take the lock is told rather than left to write over another's work.
    ///
    /// Where packing puts the loose entries of a batch into packs, this takes the whole of what the
    /// store holds (the entries of every pack, and every loose entry, of either kind) and writes it
    /// again, merging the packs there are into one wherever they fit under the store's `max_pack_size`
    /// and starting another where they do not. What each entry *is* does not change: an entry is
    /// written byte for byte as it was, so every read that worked before works after, whatever packs
    /// there were.
    ///
    /// A store already laid out the way this would lay it out is left alone and answered with `false`,
    /// so running this twice in a row rewrites nothing the second time. A pack whose index does not
    /// read is left where it is: what it holds cannot be read here to be written again, and dropping it
    /// would drop the only copy.
    ///
    /// The new packs are written and made durable before any old one is dropped, so a reader that
    /// arrives in the middle of this finds every entry in the packs it already knew; the old packs go
    /// last, their indexes first. A store interrupted here is a store holding a pack too many rather
    /// than one holding an entry too few.
    ///
    /// What the store is left with is numbered from nothing and without a gap, so packing a store over
    /// and over does not climb a number that says how often it was packed. The directories the loose
    /// entries sat in, empty once they moved, go as well.
    ///
    /// The work is said to `progress` as one task the length of the entries being written, begun once
    /// the enumeration has said how many there are.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry cannot be read or a pack or index cannot be written, and
    /// [`Error::Malformed`] if a path it needs cannot be named.
    pub async fn repack(&self, progress: &Progress) -> Result<bool, Error> {
        let store: &RorolalaStorage = self;

        store.repack(progress).await
    }

    /// Takes away the entries a collecting plan says nothing wants, and lays the rest out afresh.
    ///
    /// This is [`collect_plan`](RorolalaStorage::collect_plan) carried out, under the store's lock:
    /// the entries the plan names are the ones the packs written here leave out, and everything
    /// else the store holds, whatever was written since the plan was made included, is written
    /// into the packs again. The packs are written and made durable before any old one is dropped,
    /// their indexes first, and the numbering is started over, so a run cut short is a store
    /// holding a pack too many rather than an entry too few, the same bargain the laying-out
    /// strikes.
    ///
    /// The plan is executed against the store as it stands when this runs, not as it stood when the
    /// plan was made: an entry that arrived since is kept, one that is already gone is skipped, so
    /// a plan made a while ago is safe to carry out.
    ///
    /// A plan that takes nothing away and a store already laid out as its kept entries would be
    /// laid out is left alone. A plan that takes nothing away and a store holding loose entries is
    /// laid out as a packing would, moving them into packs and taking nothing away.
    ///
    /// What was taken away, and whether anything changed, is all this answers; the work itself is
    /// said to `progress` as one task the length of the entries being written, begun once the
    /// enumeration has said how many there are.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry cannot be read or a pack or index cannot be written, and
    /// [`Error::Malformed`] if a path it needs cannot be named.
    pub async fn collect(
        &self,
        plan: &CollectPlan,
        progress: &Progress,
    ) -> Result<CollectReport, Error> {
        let store: &RorolalaStorage = self;

        store.collect(plan, progress).await
    }
}

impl RorolalaStorage {
    /// The packing itself, with no lock around it: reach it through [`LockingGuard::pack`], which
    /// holds the store against another run for the whole of the work.
    ///
    /// Packs the loose entries stored under `keys`, of either kind, into packs of their own.
    ///
    /// What a pack holds is each entry exactly as it sat loose, the frame and all, so an entry that
    /// moves into a pack is the same bytes in a different place, and every read that worked before it
    /// moved works after. This is the whole of why packing is safe to do at any time and safe to leave
    /// undone: nothing about an entry depends on how many of them share a file.
    ///
    /// A key may be loose as an object, as a manifest, or as both, and the two are different entries:
    /// each is packed unless a pack of its own kind already names it. What is written goes into as many
    /// packs as the store's [`max_pack_size`](Self::max_pack_size) allows, one kind of entry to a pack
    ///, so a batch larger than that limit is laid down as several packs rather than one file no bound
    /// holds. A batch with nothing loose among it makes no pack at all.
    ///
    /// Packs are changed under one lock in this process, see `root_state`, so two packings here
    /// cannot both take one key. Keeping two *processes* apart is the caller's side of it, which is
    /// what [`LockingGuard::pack`] is: what holds a store together when an entry is taken away while
    /// another run reads is [`remove`](crate::StorageBackend::remove), which asks every pack that
    /// names the key rather than the first.
    ///
    /// Whether a pack was made is all this answers: the number a pack was given is the store's own
    /// business, and what a caller wanted to know is whether the entries it handed over changed
    /// anything.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack or its index cannot be written, and [`Error::Malformed`]
    /// if a path it needs cannot be named.
    pub(crate) async fn pack(&self, keys: &[Key]) -> Result<bool, Error> {
        // Changing a store's packs is one at a time within this process: what a pack holds is read,
        // changed and written back, so two changes at once would each write one that has forgotten
        // the other. See `root_state`.
        let state = self.root_state();
        let _packing = state.packing.lock().await;

        // The keys are taken in order so that two packs of the same entries are the same file down to
        // the byte, which is what makes a pack something a transfer can compare rather than merely
        // read. A key named twice is one entry of its kind, so it is taken once.
        let mut ordered = keys.to_vec();
        ordered.sort_unstable();
        ordered.dedup();

        let packed: [(PackKind, BTreeSet<Key>); 3] = [
            (PackKind::Object, self.packed_keys(PackKind::Object).await?),
            (
                PackKind::Manifest,
                self.packed_keys(PackKind::Manifest).await?,
            ),
            (
                PackKind::TreeIndex,
                self.packed_keys(PackKind::TreeIndex).await?,
            ),
        ];
        let mut entries = Vec::new();

        for key in ordered {
            for (kind, held) in &packed {
                // An entry a pack of its kind already names is not one to pack again: one in two packs
                // would be one `remove` could not take away, since it would be found in the first and
                // left in the second.
                if held.contains(&key) {
                    continue;
                }

                let path = self.entry_path(*kind, &key);
                match tokio::fs::metadata(&path).await {
                    Ok(metadata) => entries.push((*kind, key, metadata.len(), Source::Loose(path))),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }

        // A pack holds one kind, so the entries are taken kind by kind.
        entries.sort_unstable_by_key(|(kind, key, _, _)| (*kind, *key));

        // A packing that is a step of a write nobody asked to watch lays its packs out silently: a
        // sync or a track carrying the keys is the run a reader is watching, and the packs written
        // here are part of that run's work rather than a show of their own.
        let progress = Progress::silent();
        let mut task = progress.begin("", None);
        let written = self.write_packs(&entries, &mut task).await?;
        task.finish();

        // What moved into a pack is not loose any more. This is a move rather than a drop: what the key
        // promises is still held, in another place, and a read finds it either way.
        for (_, kind, keys) in &written {
            for key in keys {
                self.drop_entry(&self.entry_path(*kind, key)).await?;
            }
        }

        if !written.is_empty() {
            // The directories the loose entries sat in are empty now, so they go with them.
            self.prune_empty_directories().await?;
        }

        Ok(!written.is_empty())
    }

    /// The laying out itself, with no lock around it: reach it through [`LockingGuard::repack`].
    ///
    /// Lays the store's entries out afresh, so that as few packs hold them as the size limit allows.
    ///
    /// Where [`pack`](Self::pack) puts the loose entries of a batch into packs, this takes the whole of
    /// what the store holds (the entries of every pack, and every loose entry, of either kind) and
    /// writes it again, merging the packs there are into one wherever they fit under
    /// [`max_pack_size`](Self::max_pack_size) and starting another where they do not. What each entry
    /// *is* does not change: an entry is written byte for byte as it was, so every read that worked
    /// before works after, whatever packs there were.
    ///
    /// A store already laid out the way this would lay it out is left alone and answered with `false`,
    /// so running this twice in a row rewrites nothing the second time. A pack whose index does not
    /// read is left where it is: what it holds cannot be read here to be written again, and dropping it
    /// would drop the only copy.
    ///
    /// The new packs are written and made durable before any old one is dropped, so a reader that
    /// arrives in the middle of this finds every entry in the packs it already knew; the old packs go
    /// last, their indexes first. A store interrupted here is a store holding a pack too many rather
    /// than one holding an entry too few.
    ///
    /// What the store is left with is numbered from nothing and without a gap, see `renumber`, so
    /// packing a store over and over does not climb a number that says how often it was packed. The
    /// directories the loose entries sat in, empty once they moved, go as well.
    ///
    /// The work is said to `progress` as one task the length of the entries being written, begun
    /// once the enumeration has said how many there are.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry cannot be read or a pack or index cannot be written, and
    /// [`Error::Malformed`] if a path it needs cannot be named.
    pub(crate) async fn repack(&self, progress: &Progress) -> Result<bool, Error> {
        // Packs are changed one at a time within this process, the same as any other change to them,
        // see `root_state`.
        let state = self.root_state();
        let _packing = state.packing.lock().await;

        // Everything the store holds, wherever it holds it, under the kind and key it is held by: an
        // entry named by two packs, or one both packed and loose, is one entry here and is written once.
        let (entries, existing) = self.survey(&state).await?;
        let ordered: Vec<Planned> = entries
            .into_iter()
            .map(|((kind, key), (len, source))| (kind, key, len, source))
            .collect();

        // What the store would look like written afresh, against what it looks like now: a store that is
        // already that (every pack a group of this plan, and nothing loose) is left alone rather than
        // written over as it stands.
        let mut planned = planned_groups(&ordered, self.max_pack_size().await);
        let mut current: Vec<Vec<Key>> = existing
            .iter()
            .map(|(_, _, directory)| directory.entries().iter().map(PackEntry::key).collect())
            .collect();
        planned.sort();
        current.sort();

        let loose = ordered
            .iter()
            .any(|(_, _, _, source)| matches!(source, Source::Loose(_)));
        if !loose && planned == current {
            return Ok(false);
        }

        // The writing is the part worth watching, and its length is known only once the enumeration
        // has said how many entries there are, so the task is begun here rather than by the caller,
        // who cannot know the number either.
        let total = u64::try_from(ordered.len()).unwrap_or(u64::MAX);
        let mut task = progress.begin("", Some(total));
        let written = self.write_packs(&ordered, &mut task).await?;
        task.finish();

        // Nothing could be read to write again, every source was gone between being listed and being
        // read. The store is left as it is rather than having packs dropped that what is here could not
        // rebuild.
        if written.is_empty() {
            return Ok(false);
        }

        // What is in a pack now is not loose any more; a key that was already packed is not loose at
        // all, so the drop is a no-op for it.
        for (_, kind, keys) in &written {
            for key in keys {
                self.drop_entry(&self.entry_path(*kind, key)).await?;
            }
        }

        // The old packs go last, and only once the new ones are there. Their indexes go first, since a
        // pack is found by its index, and a `.pack` left behind by a write cut short is garbage rather
        // than a store that does not hold together.
        for (kind, index, _) in &existing {
            self.drop_pack(&state, *kind, *index).await?;
        }

        // The packs the store is left with are numbered from nothing, without a gap: what packs there
        // are is the store's own business, and a number that only ever grows says how many times a
        // store has been packed rather than what it holds.
        self.renumber(&state, &written).await?;

        // What the packing left behind is the shape of what the store used to hold, directories with
        // nothing left in them, so those go with it.
        self.prune_empty_directories().await?;

        Ok(true)
    }

    /// Everything the store holds, wherever it holds it, and the packs that hold it.
    ///
    /// An entry named by two packs, or one both packed and loose, is one entry in the map: the
    /// loose copy wins, the two are the same bytes, and the loose one is the one a laying-out reads
    /// and drops afterwards. The pack indexes read on the way come back too, since a laying-out
    /// that replaces them wants the list it replaces them by, and a collecting wants the packs it
    /// is to drop.
    async fn survey(
        &self,
        state: &RootState,
    ) -> Result<
        (
            BTreeMap<(PackKind, Key), (u64, Source)>,
            Vec<(PackKind, u64, Arc<PackIndex>)>,
        ),
        Error,
    > {
        let mut existing: Vec<(PackKind, u64, Arc<PackIndex>)> = Vec::new();
        let mut entries: BTreeMap<(PackKind, Key), (u64, Source)> = BTreeMap::new();

        for kind in PackKind::ALL {
            for index in self.packs_of(state, kind).await? {
                let Some(directory) = self.pack_index(state, kind, index).await? else {
                    continue;
                };

                for entry in directory.entries() {
                    entries.insert(
                        (kind, entry.key()),
                        (
                            entry.len(),
                            Source::Packed {
                                index,
                                offset: entry.offset(),
                                len: entry.len(),
                            },
                        ),
                    );
                }

                existing.push((kind, index, directory));
            }
        }

        // A loose entry is read from the file it is in, and it is written in place of a pack entry
        // that names the same kind and key: the two are the same bytes, so this decides only which
        // copy is dropped afterwards.
        for kind in PackKind::ALL {
            for key in self.loose_keys(kind).await? {
                let path = self.entry_path(kind, &key);

                match tokio::fs::metadata(&path).await {
                    Ok(metadata) => {
                        entries.insert((kind, key), (metadata.len(), Source::Loose(path)));
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }

        Ok((entries, existing))
    }

    /// Works out what a collecting run that keeps `objects`, `manifests` and `trees` would take away.
    ///
    /// Every entry the store holds is asked whether one of the keys handed in names it: an object
    /// entry survives on `objects`, a manifest entry on `manifests`, and a tree node on `trees`. What
    /// survives on none of them is what the plan takes away, with one exception: an entry whose bytes
    /// were written within the `grace` is kept all the same, and counted in
    /// [`kept_by_grace`](CollectPlan::kept_by_grace) instead.
    ///
    /// The grace is what keeps a run that wrote an entry after the references were read from
    /// losing that entry: an ordinary write holds the store's lock for no part of itself, so the
    /// lock cannot keep the write out of the window between the reading and the taking away. The
    /// next collecting run arrives after the write's reference has landed, and keeps or takes the
    /// entry on the reference's own merit; a grace of zero suppresses the keeping, and how long
    /// the grace is is the caller's to say rather than this store's.
    ///
    /// This reads the store and changes nothing, so a run can show what a collecting would do and
    /// ask before it does it. The collecting that carries a plan out enumerates the store again,
    /// so what arrives or vanishes between this and the collecting is the collecting's to find: an
    /// entry that arrives is kept, one already gone is skipped.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry or a pack index cannot be read, and [`Error::Malformed`]
    /// if a path it needs cannot be named.
    pub async fn collect_plan(
        &self,
        objects: &BTreeSet<Key>,
        manifests: &BTreeSet<Key>,
        trees: &BTreeSet<Key>,
        grace: Duration,
    ) -> Result<CollectPlan, Error> {
        let state = self.root_state();
        let (entries, _) = self.survey(&state).await?;

        // The grace is measured from now, backwards: an entry written after this moment less the
        // grace is one the collecting keeps whatever the references say. A clock that cannot
        // answer keeps everything on the grace, which is the safe side of the two mistakes: taking
        // an entry that was just written costs the entry, keeping one that is truly dead costs
        // only the space until the next collecting run.
        let fresh_since = SystemTime::now().checked_sub(grace);

        let mut plan = CollectPlan::default();
        for ((kind, key), (len, source)) in entries {
            let named = match kind {
                PackKind::Object => objects.contains(&key),
                PackKind::Manifest => manifests.contains(&key),
                PackKind::TreeIndex => trees.contains(&key),
            };
            if named {
                continue;
            }

            let fresh = match fresh_since {
                Some(fresh_since) => self.written_since(&source, fresh_since).await?,
                None => true,
            };

            if fresh {
                plan.kept_by_grace += 1;
            } else {
                plan.removed.push((kind, key, len, source));
            }
        }

        Ok(plan)
    }

    /// Whether the entry `source` names was written after `since`.
    ///
    /// A loose entry carries its own file's modification time, a packed entry the pack file's: a
    /// pack written recently counts as recent all through, which keeps whole packs of fresh
    /// entries rather than asking one file for each of them.
    async fn written_since(&self, source: &Source, since: SystemTime) -> Result<bool, Error> {
        let path = match source {
            Source::Loose(path) => path.clone(),
            Source::Packed { index, .. } => self.pack_path(*index),
        };

        Ok(tokio::fs::metadata(&path)
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .is_some_and(|modified| modified > since))
    }

    /// The collecting itself, with no lock around it: reach it through
    /// [`LockingGuard::collect`], which holds the store against another run for the whole of the
    /// work.
    ///
    /// The plan is executed against the store as it stands now: everything that is not what the
    /// plan takes away is written into packs again, the packs the store held before go last, and
    /// the numbering starts over. A run cut short is a store holding a pack too many rather than
    /// an entry too few, the same bargain the laying-out strikes, and a store that could not be
    /// written again is left as it stands rather than having packs dropped that what is here could
    /// not rebuild.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry cannot be read or a pack or index cannot be written, and
    /// [`Error::Malformed`] if a path it needs cannot be named.
    pub(crate) async fn collect(
        &self,
        plan: &CollectPlan,
        progress: &Progress,
    ) -> Result<CollectReport, Error> {
        // Packs are changed one at a time within this process, the same as any other change to
        // them, see `root_state`.
        let state = self.root_state();
        let _packing = state.packing.lock().await;

        let (entries, existing) = self.survey(&state).await?;
        let dead = plan.dead();
        let ordered: Vec<Planned> = entries
            .iter()
            .filter(|(named, _)| !dead.contains(named))
            .map(|((kind, key), (len, source))| (*kind, *key, *len, source.clone()))
            .collect();

        // What the store would look like written afresh, against what it looks like now: a plan
        // that takes nothing away and a store already laid out as its kept entries would be laid
        // out is left alone rather than written over as it stands. A plan that takes something
        // away always writes, since the packs standing hold what it takes away.
        if dead.is_empty() {
            let mut planned = planned_groups(&ordered, self.max_pack_size().await);
            let mut current: Vec<Vec<Key>> = existing
                .iter()
                .map(|(_, _, directory)| directory.entries().iter().map(PackEntry::key).collect())
                .collect();
            planned.sort();
            current.sort();

            let loose = ordered
                .iter()
                .any(|(_, _, _, source)| matches!(source, Source::Loose(_)));
            if !loose && planned == current {
                return Ok(CollectReport {
                    kept_by_grace: plan.kept_by_grace,
                    ..CollectReport::default()
                });
            }
        }

        // The writing is the part worth watching, and its length is known only once the
        // enumeration has said how many entries there are, so the task is begun here rather than
        // by the caller, who cannot know the number either.
        let total = u64::try_from(ordered.len()).unwrap_or(u64::MAX);
        let mut task = progress.begin("", Some(total));
        let written = self.write_packs(&ordered, &mut task).await?;
        task.finish();

        // What was actually taken: the entries the plan names that were still here when this run
        // enumerated, and the bytes they occupy. One already gone between the plan and this run is
        // not taken and not counted, there is nothing left of it.
        let mut taken = 0_usize;
        let mut taken_len = 0_u64;
        for (named, (len, _)) in &entries {
            if dead.contains(named) {
                taken += 1;
                taken_len = taken_len.saturating_add(*len);
            }
        }

        // Nothing that was to be kept could be read to write again, every kept source was gone
        // between being listed and being read. The store is left as it is rather than having packs
        // dropped that what is here could not rebuild. A store with nothing kept has nothing to
        // lose: its packs are taken away whole, which is the collecting it asked for.
        if written.is_empty() && !ordered.is_empty() {
            return Ok(CollectReport {
                kept_by_grace: plan.kept_by_grace,
                ..CollectReport::default()
            });
        }

        // What is in a pack now is not loose any more; a key that was already packed is not loose
        // at all, so the drop is a no-op for it.
        for (_, kind, keys) in &written {
            for key in keys {
                self.drop_entry(&self.entry_path(*kind, key)).await?;
            }
        }

        // What the plan takes away goes last: the packs holding it are dropped just below, but an
        // entry sitting loose has only this to go by. One already gone drops as nothing.
        for (kind, key) in &dead {
            self.drop_entry(&self.entry_path(*kind, key)).await?;
        }

        // The old packs go last, and only once the new ones are there. Their indexes go first,
        // since a pack is found by its index, and a `.pack` left behind by a write cut short is
        // garbage rather than a store that does not hold together.
        for (kind, index, _) in &existing {
            self.drop_pack(&state, *kind, *index).await?;
        }

        // The packs the store is left with are numbered from nothing, without a gap, the same way
        // a laying-out leaves them.
        self.renumber(&state, &written).await?;
        self.prune_empty_directories().await?;

        Ok(CollectReport {
            removed: taken,
            removed_len: taken_len,
            kept_by_grace: plan.kept_by_grace,
            changed: true,
        })
    }

    /// Renames the packs that were just written to the numbers they belong at, from nothing up.
    ///
    /// What a pack is found by is its index, and an index names the pack of its number, so the index
    /// has to be at its final name before the pack is: an index whose pack is not there yet reads as a
    /// pack holding nothing, and every entry is still found in the pack it is named by until then. The
    /// other way round would leave an index naming a pack that is no longer there, which is every entry
    /// in it unreachable.
    ///
    /// The packs are taken in the order they were written and given the numbers from nothing, so the
    /// renaming never steps on a pack still to be moved: a pack's final number is always one that an
    /// earlier pack has already left.
    async fn renumber(
        &self,
        state: &RootState,
        written: &[(u64, PackKind, Vec<Key>)],
    ) -> Result<(), Error> {
        for (at, (index, kind, _)) in written.iter().enumerate() {
            let wanted = at as u64;
            if wanted == *index {
                continue;
            }

            let from_index = self.index_path(*kind, *index);
            let to_index = self.index_path(*kind, wanted);
            let bytes = tokio::fs::read(&from_index).await?;
            write_whole_durably(&to_index, &bytes).await?;

            tokio::fs::rename(self.pack_path(*index), self.pack_path(wanted)).await?;
            sync_directory(&self.root.join(PACKED_DIR)).await?;

            forget_pack_index(state, *kind, *index);
            self.drop_entry(&from_index).await?;
            Self::forget_packs(state, *kind);
            sync_directory(&self.index_directory(*kind)).await?;
        }

        Ok(())
    }

    /// Removes the directories the store left empty, so that a store that was packed is not one still
    /// shaped like what it used to hold.
    ///
    /// Only what is under the layout's own directories is taken: those stay, since a store is one with
    /// somewhere to put everything, see `create`.
    async fn prune_empty_directories(&self) -> Result<(), Error> {
        for directory in [OBJECTS_DIR, MANIFEST_DIR, PACKED_DIR] {
            self.prune_empty_under(&self.root.join(directory)).await?;
        }

        Ok(())
    }

    /// Removes the empty directories under `directory`, leaving `directory` itself.
    async fn prune_empty_under(&self, directory: &Path) -> Result<(), Error> {
        for child in super::entry::entries(directory).await? {
            if !is_directory(&child).await? {
                continue;
            }

            Box::pin(self.prune_empty_under(&child)).await?;

            // Nothing is left under it, so it is nothing the store has a use for.
            if super::entry::entries(&child).await?.is_empty() {
                tokio::fs::remove_dir(&child).await?;
            }
        }

        Ok(())
    }

    /// Writes `entries` into packs, each of at most the size the store allows.
    ///
    /// A pack holds one kind of entry, so the entries of one kind are written to a pack of their own;
    /// `entries` is in kind then key order, which is what makes each kind one run.
    ///
    /// A pack's number is claimed by creating its file before a byte is written, so nothing else can
    /// take it while this pack is being written, and no reader can reach a pack that is not finished,
    /// a pack is found by its index, which is written last.
    ///
    /// The work is said to `task` as it goes, one step per entry this attempts to write, whether or
    /// not the entry is still there when it is read: a store losing entries between listing and
    /// reading does not strand the bar short of its end.
    ///
    /// What is answered is each pack that was written, its kind, and the keys it holds, in the order
    /// they were written. A pack whose entries all turned out to be gone is given back rather than left
    /// empty: a pack nothing names is not a pack.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if an entry cannot be read or a pack or index cannot be written.
    async fn write_packs(
        &self,
        entries: &[Planned],
        task: &mut Task,
    ) -> Result<Vec<(u64, PackKind, Vec<Key>)>, Error> {
        use tokio::io::AsyncWriteExt as _;

        let max = self.max_pack_size().await;
        let mut written = Vec::new();

        // Each pack is mapped once and read through its slices rather than opened and copied once
        // per entry: a repack walks every entry the store holds, and most of them sit in a pack
        // already. The mappings live until this returns, and the packs they name are dropped after
        // it, so no removal meets a mapping Windows would refuse.
        let mut mapped: BTreeMap<u64, Arc<Mapped>> = BTreeMap::new();

        for run in kind_runs(entries) {
            let part = &entries[run];
            let kind = part[0].0;

            for range in pack_ranges(part, max) {
                let mut packing = self.begin_pack(kind).await?;
                let index = packing.index;
                let mut keys = Vec::new();

                for (_, key, _, source) in &part[range] {
                    // An entry the store stopped holding between being listed and being read is left
                    // out: it is gone, so there is nothing to move and no entry to name.
                    let Some(bytes) = self.read_source(source, &mut mapped)? else {
                        task.advance_by(1);

                        continue;
                    };

                    for piece in bytes.parts() {
                        packing.file.write_all(piece).await?;
                    }

                    packing
                        .directory
                        .push(PackEntry::new(*key, packing.size, bytes.len()));
                    packing.size += bytes.len();
                    keys.push(*key);
                    task.advance_by(1);
                }

                // Every entry vanished, so the number is given back rather than a pack made of nothing.
                if keys.is_empty() {
                    drop(packing);
                    self.drop_entry(&self.pack_path(index)).await?;
                    sync_directory(&self.root.join(PACKED_DIR)).await?;

                    continue;
                }

                self.finish_pack(packing).await?;
                written.push((index, kind, keys));
            }
        }

        Ok(written)
    }

    /// Claims a pack's number and opens it for writing.
    async fn begin_pack(&self, kind: PackKind) -> Result<Packing, Error> {
        let (index, file) = self.claim_pack().await?;

        Ok(Packing {
            kind,
            index,
            file,
            directory: PackIndex::default(),
            size: 0,
            staging: Vec::new(),
        })
    }

    /// Makes a written pack durable and gives it its index.
    ///
    /// The pack's bytes are on the disk before its name is made durable, and its name before the index
    /// is written: a reader that finds this index after a crash has to find a pack that is there and
    /// all there, and bytes on the disk are not the same as a name in the directory.
    async fn finish_pack(&self, mut packing: Packing) -> Result<(), Error> {
        packing.flush_staged().await?;
        packing.file.sync_all().await?;
        drop(packing.file);
        sync_directory(&self.root.join(PACKED_DIR)).await?;

        let index_path = self.index_path(packing.kind, packing.index);

        write_whole_durably(&index_path, &packing.directory.encode()).await
    }

    /// Begins a run of entries written into packs rather than one file each.
    ///
    /// What a batch is for is the case one file per entry cannot serve: a sync of many small
    /// contents arrives as thousands of entries, and each one laid down as a loose object costs a
    /// file of its own, a create, a write and a rename per chunk, which is where a store of small
    /// chunks spends nearly all of a sync's time. A batch writes them into the packs they would have
    /// been moved into anyway, and gives those packs their indexes once, at the end.
    ///
    /// Nothing a batch writes is visible to a lookup until it is
    /// [published](Batch::publish): a pack is found by its index, so entries written but not
    /// published are, to every reader, a pack that is not there. A batch dropped unpublished
    /// therefore leaves `.pack` files no reader can reach, the same garbage a write cut short
    /// leaves, rather than a store holding half of something.
    ///
    /// A batch is not a transaction against what the store already holds: it is the caller's
    /// [`contains_keys`](crate::StorageBackend::contains_keys) that says what is worth writing, and
    /// asking again here would be the per-entry cost the batch exists to avoid.
    #[must_use]
    pub async fn begin_batch(&self) -> Batch {
        self.begin_batch_with_codec(self.codec).await
    }

    /// Begins a run of entries framed with `codec` rather than the store's own.
    ///
    /// The codec and the cut are two decisions taken together, see
    /// [`AlgorithmChoice`](crate::AlgorithmChoice): text is compressed, a container is not, and a
    /// content written as chunks is framed the one way throughout. A caller writing content that was
    /// already decided about therefore brings that codec with it rather than letting the store's own
    /// stand in for it.
    #[must_use]
    pub async fn begin_batch_with_codec(&self, codec: Codec) -> Batch {
        Batch {
            store: self.clone(),
            objects: None,
            manifests: None,
            trees: None,
            written: BTreeSet::new(),
            max: self.max_pack_size().await,
            codec,
            entries: 0,
        }
    }

    /// The bytes of one entry, wherever it is being read from.
    ///
    /// `None` is an entry that is not there any more, which is not a failure: what is gone cannot be
    /// written again, and a pack is not made to name it.
    ///
    /// `mapped` holds the packs opened so far in this run, so that an entry already in a pack is a
    /// range of one mapping rather than a fresh copy of it.
    fn read_source(
        &self,
        source: &Source,
        mapped: &mut BTreeMap<u64, Arc<Mapped>>,
    ) -> Result<Option<Bytes>, Error> {
        match source {
            Source::Loose(path) => match Mapped::open(path) {
                Ok(map) => Ok(Some(Bytes::from(map))),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            },
            Source::Packed { index, offset, len } => {
                if !mapped.contains_key(index) {
                    let opened = match Mapped::open(&self.pack_path(*index)) {
                        Ok(map) => map,
                        // A pack taken away between being listed and being read holds nothing.
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            return Ok(None);
                        }
                        Err(error) => return Err(error.into()),
                    };

                    mapped.insert(*index, Arc::new(opened));
                }

                // The key was just put there, so the mapping is one of the run's own.
                let map = Arc::clone(mapped.get(index).ok_or(Error::Malformed)?);
                let start = usize::try_from(*offset).map_err(|_| Error::Malformed)?;
                let end = start
                    .checked_add(usize::try_from(*len).map_err(|_| Error::Malformed)?)
                    .ok_or(Error::Malformed)?;

                // A range the pack does not hold says the store does not hold together, which is
                // the answer `read_range` gave for the same bytes.
                Bytes::mapped(map, start..end)
                    .map(Some)
                    .ok_or(Error::Malformed)
            }
        }
    }

    /// The keys of the loose entries of `kind` the store holds.
    async fn loose_keys(&self, kind: PackKind) -> Result<Vec<Key>, Error> {
        let mut keys = BTreeSet::new();
        collect(&self.loose_directory(kind), &mut keys).await?;

        Ok(keys.into_iter().collect())
    }

    /// Drops the pack of `index`: its index first, then the pack.
    ///
    /// The index is what a pack is found by, so it goes before the pack does, a crash between the two
    /// leaves a `.pack` no reader reaches rather than an index naming a pack that is not there.
    async fn drop_pack(&self, state: &RootState, kind: PackKind, index: u64) -> Result<(), Error> {
        let pack_path = self.pack_path(index);
        let index_path = self.index_path(kind, index);

        forget_pack_index(state, kind, index);
        self.drop_entry(&index_path).await?;
        // The pack is no longer one a listing may answer with. A directory's stamp is not enough to
        // notice a file taken out of it on every filesystem, so the listing is forgotten here rather
        // than left to a timestamp that may not have moved.
        Self::forget_packs(state, kind);
        sync_directory(&self.index_directory(kind)).await?;
        self.drop_entry(&pack_path).await?;

        sync_directory(&self.root.join(PACKED_DIR)).await
    }

    /// Claims the next pack's number by creating its file, and answers the number and that file.
    ///
    /// The number is taken by **creating the pack file**, which succeeds for one writer and fails with
    /// [`AlreadyExists`](io::ErrorKind::AlreadyExists) for the rest, who move on to the next number. A
    /// number reached by a directory scan alone would be a number two ends could both reach, and the
    /// second pack would write over the first, losing every entry the first one moved, since by then
    /// its loose copies are gone.
    ///
    /// The file is handed back open for writing and as empty as it was created: the caller streams the
    /// pack into it rather than holding the whole of it to write in one go. Nothing is written beside it
    /// and moved into place, because a pack no index names is a pack no reader can reach, a write cut
    /// short leaves an unreachable file rather than a reachable one that is half there, and the index
    /// the caller writes afterwards is what makes it a pack.
    async fn claim_pack(&self) -> Result<(u64, tokio::fs::File), Error> {
        tokio::fs::create_dir_all(self.root.join(PACKED_DIR)).await?;

        let mut candidate = self.next_pack_index().await?;
        loop {
            let pack_path = self.pack_path(candidate);
            match tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&pack_path)
                .await
            {
                Ok(file) => return Ok((candidate, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    candidate = candidate.saturating_add(1);
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The packs of `kind` this store holds, lowest index first.
    ///
    /// A pack counts as held once its index is there, which is what the pack is found by.
    ///
    /// The list is one this process remembers: a lookup walks every pack of its kind, so a store
    /// whose entries are packed was listing the directory once per entry read. What is kept goes with
    /// the directory's stamp, the way a pack's index goes with the file's, a pack is begun by
    /// creating its file here and finished by renaming its index into here, so a directory that has
    /// not changed still names the packs it named, and one that has is listed again.
    ///
    /// The state is passed in rather than looked up here, so that a lookup walking over many
    /// packs asks for it once rather than once a pack, looking one up means resolving the store's
    /// root, which is a walk of the path rather than a read of anything.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the directory the indexes are kept in cannot be read.
    pub(super) async fn packs_of(
        &self,
        state: &RootState,
        kind: PackKind,
    ) -> Result<Vec<u64>, Error> {
        let directory = self.index_directory(kind);

        let stamp = match tokio::fs::metadata(&directory).await {
            Ok(metadata) => Stamp {
                modified: metadata.modified().ok(),
                len: metadata.len(),
            },
            // No directory is no pack: a store that has never been packed has not one either, and
            // asking again is how a directory that arrives later is seen.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Self::forget_packs(state, kind);

                return Ok(Vec::new());
            }
            Err(error) => return Err(error.into()),
        };

        let kept = state
            .packs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&kind)
            .filter(|kept| kept.stamp == stamp)
            .map(|kept| Arc::clone(&kept.indices));

        if let Some(kept) = kept {
            return Ok(kept.as_ref().clone());
        }

        let mut indices = Vec::new();
        for path in super::entry::entries(&directory).await? {
            if let Some(index) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(index_of_pack)
            {
                indices.push(index);
            }
        }

        indices.sort_unstable();
        indices.dedup();

        state
            .packs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                kind,
                KeptPacks {
                    stamp,
                    indices: Arc::new(indices.clone()),
                },
            );

        Ok(indices)
    }

    /// Drops what was listed of the packs of `kind`, since there is no directory to have listed.
    fn forget_packs(state: &RootState, kind: PackKind) {
        state
            .packs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&kind);
    }

    /// Every pack this store holds, of either kind, lowest index first.
    ///
    /// This is the numbering a new pack is given a number past, see `next_pack_index`, so it is one
    /// sequence over both kinds: a number names one pack of one kind, and a pack file is one file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if a directory an index is kept in cannot be read.
    pub(crate) async fn packs(&self) -> Result<Vec<u64>, Error> {
        let state = self.root_state();
        let mut indices = Vec::new();
        for kind in PackKind::ALL {
            indices.extend(self.packs_of(&state, kind).await?);
        }
        indices.sort_unstable();
        indices.dedup();

        Ok(indices)
    }

    /// The directory of the pack of `index`, saying what it holds and where.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the index cannot be read and [`Error::Malformed`] if it does not read
    /// as an index.
    pub(crate) async fn read_pack_index(&self, index: u64) -> Result<PackIndex, Error> {
        let bytes = tokio::fs::read(self.index_path(PackKind::Object, index)).await?;

        PackIndex::decode(&bytes)
    }

    /// The packs whose index does not read, of either kind.
    ///
    /// A lookup answers "not found" for a pack whose index does not read, so that one index gone wrong
    /// does not hide every other pack, see `pack_index`. That is the right answer for a read and a poor
    /// one for anyone looking after the store: nothing on the ordinary path says the pack is there at
    /// all. This is where that is asked, and it is asked of every pack in the store rather than of one
    /// lookup's, and it reads each index for itself rather than being answered from what a lookup
    /// remembered, since a check that can be answered from a memory is not one.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if a directory an index is kept in or a pack's file cannot be read at all,
    /// which is a store that is failing rather than one holding a bad file.
    pub(crate) async fn broken_packs(&self) -> Result<Vec<u64>, Error> {
        let state = self.root_state();
        let mut broken = Vec::new();

        for kind in PackKind::ALL {
            for index in self.packs_of(&state, kind).await? {
                let index_path = self.index_path(kind, index);
                let bytes = match tokio::fs::read(&index_path).await {
                    Ok(bytes) => bytes,
                    // A pack taken away between the scan and the read is one that is simply not there.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        forget_pack_index(&state, kind, index);

                        continue;
                    }
                    Err(error) => return Err(error.into()),
                };

                if PackIndex::decode(&bytes).is_err() {
                    broken.push(index);
                }
            }
        }

        broken.sort_unstable();
        broken.dedup();

        Ok(broken)
    }

    /// Takes the entry stored under `key` out of the pack of `kind` and `index`.
    ///
    /// Only the pack's index is rewritten: the entry is dropped from it, and the bytes it occupied are
    /// left where they are. A pack and its index are two files, and a reader reads the index to find out
    /// where the pack's bytes are, so rewriting the pack as well would leave a window in which the
    /// index describes a pack that is already another one, and every entry in it would be read wrong.
    /// Dropping the entry from the index is the whole removal: nothing reaches the bytes afterwards.
    ///
    /// What the bytes keep costing is not reclaimed here. A pack that had something removed from it is
    /// still as large as it was; [`repack`](RorolalaStorage::repack) is what writes packs afresh and
    /// retires the old ones.
    ///
    /// A pack left holding nothing is dropped whole, the index first, a pack is found by its index, so
    /// a pack without one is a pack no reader reaches, and a `.pack` left behind by a write cut short is
    /// garbage rather than a store that does not hold together.
    pub(super) async fn remove_from_pack(
        &self,
        state: &RootState,
        kind: PackKind,
        index: u64,
        key: &Key,
    ) -> Result<(), Error> {
        let pack_path = self.pack_path(index);
        let index_path = self.index_path(kind, index);
        let Some(directory) = self.pack_index(state, kind, index).await? else {
            return Ok(());
        };

        let kept = PackIndex::new(
            directory
                .entries()
                .iter()
                .copied()
                .filter(|entry| entry.key() != *key)
                .collect(),
        );

        if kept.is_empty() {
            // The index goes first, since it is what a pack is found by, and what was read of it goes
            // with it, so that the number it frees is not answered with it. See `forget_pack_index`.
            forget_pack_index(state, kind, index);
            self.drop_entry(&index_path).await?;
            // The listing may still name this index: a directory's stamp is length and modification
            // time, and a file taken out of one does not move either on every filesystem.
            Self::forget_packs(state, kind);
            // The index going is made durable before the pack itself goes, so that a crash cannot leave
            // an index naming a pack that is not there.
            sync_directory(&self.index_directory(kind)).await?;
            self.drop_entry(&pack_path).await?;

            // The pack is gone once the directory says so.
            return sync_directory(&self.root.join(PACKED_DIR)).await;
        }

        write_whole_durably(&index_path, &kept.encode()).await
    }

    /// The framed manifest stored under `key`, read loose where it is loose and out of a manifest pack
    /// where it was packed.
    ///
    /// A manifest is read the same way an object is, and out of a pack of its own kind: a key may name
    /// both, and the manifest of a content is not the content.
    pub(super) async fn manifest_entry(&self, key: &Key) -> Result<Option<Vec<u8>>, Error> {
        match tokio::fs::read(self.manifest_path(key)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.packed_entry(PackKind::Manifest, key).await
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The framed entry stored under `key` in whichever pack of `kind` holds it, if any does.
    async fn packed_entry(&self, kind: PackKind, key: &Key) -> Result<Option<Vec<u8>>, Error> {
        let state = self.root_state();

        for index in self.packs_of(&state, kind).await? {
            let Some(directory) = self.pack_index(&state, kind, index).await? else {
                continue;
            };

            if let Some(entry) = directory.find(key) {
                let pack_path = self.pack_path(index);

                match read_range(&pack_path, entry.offset(), entry.len()).await {
                    Ok(bytes) => return Ok(Some(bytes)),
                    // The index was read and the pack taken away before it was opened, what dropping a
                    // pack's last entry does. A pack that is not there holds nothing, which is the same
                    // answer as an index that is not there.
                    Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }

        Ok(None)
    }

    /// The first `want` bytes, or all of them when the entry is shorter, of the framed entry stored
    /// under `key` in whichever pack of `kind` holds it, if any does.
    ///
    /// A caller wanting how an entry was written rather than what it holds reads only the head of
    /// it: the frame is at the front, and reading the payload behind it would be paying for content
    /// the caller is not asking for.
    pub(super) async fn packed_head(
        &self,
        kind: PackKind,
        key: &Key,
        want: u64,
    ) -> Result<Option<Vec<u8>>, Error> {
        let state = self.root_state();

        for index in self.packs_of(&state, kind).await? {
            let Some(directory) = self.pack_index(&state, kind, index).await? else {
                continue;
            };

            if let Some(entry) = directory.find(key) {
                let pack_path = self.pack_path(index);

                match read_range(&pack_path, entry.offset(), entry.len().min(want)).await {
                    Ok(bytes) => return Ok(Some(bytes)),
                    // As above: a pack taken away after its index was read holds nothing.
                    Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }

        Ok(None)
    }

    /// Every key the packs of `kind` name.
    ///
    /// This is what tells a packing from a batch of keys already packed: a key a pack of its kind names
    /// is not one to pack a second time.
    async fn packed_keys(&self, kind: PackKind) -> Result<BTreeSet<Key>, Error> {
        let state = self.root_state();
        let mut keys = BTreeSet::new();

        for index in self.packs_of(&state, kind).await? {
            let Some(directory) = self.pack_index(&state, kind, index).await? else {
                continue;
            };

            for entry in directory.entries() {
                keys.insert(entry.key());
            }
        }

        Ok(keys)
    }

    /// The number of the pack of `kind` holding `key`, under a state the caller already holds.
    ///
    /// What a run of lookups shares is this: [`root_state`](Self::root_state) canonicalises the
    /// store's root for every call, and a content of a thousand chunks would pay that a thousand
    /// times for one answer.
    pub(super) async fn find_packed_in(
        &self,
        state: &RootState,
        kind: PackKind,
        key: &Key,
    ) -> Result<Option<u64>, Error> {
        for index in self.packs_of(state, kind).await? {
            if self
                .pack_index(state, kind, index)
                .await?
                .is_some_and(|directory| directory.find(key).is_some())
            {
                return Ok(Some(index));
            }
        }

        Ok(None)
    }

    /// The lock this store's mutating operations are held under.
    ///
    /// A pack's index is read, changed and written back rather than replaced in one step, so two changes
    /// to one pack have to take turns: without that, two `remove`s could each write an index that has
    /// forgotten the other's, and the pack would go on naming an entry the store said it had dropped.
    /// The lock is shared by every store *in this process* that names the same root, since `at` and
    /// `create` each hand back a store of their own for one directory.
    ///
    /// It reaches no further than this process. Two processes working one store are not made to take
    /// turns, the design keeps no cross-process lock, and what holds there is the pack *number* being
    /// claimed by creating its file, which is what stops two packings from writing one pack.
    pub(super) fn root_state(&self) -> Arc<RootState> {
        let root = self.root_key();
        let mut states = root_states()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        Arc::clone(states.entry(root).or_default())
    }

    /// The key a root is known by when this process is deciding which stores describe one directory.
    ///
    /// `canonicalize` makes two spellings of one directory one key, and needs the directory to be there
    /// to do it. A store that is not on disk yet, or one rooted at `""`, is keyed by where it would be
    /// instead, which is lexical and so never needs the disk to be readable for two stores of one
    /// directory to agree.
    fn root_key(&self) -> PathBuf {
        fs::canonicalize(&self.root)
            .or_else(|_| std::path::absolute(&self.root))
            .unwrap_or_else(|_| self.root.clone())
    }

    /// The pack of `kind` and `index` as it was last read, if that reading still describes the file.
    ///
    /// A pack's index is read again for every entry a lookup walks past, which for a content of many
    /// chunks is a great many decodings of the same file. What is kept is the decoded index together
    /// with how the file looked when it was read, so a file that has not changed is not read again, and
    /// one that has is. The stamp is the file's length and modification time: an index is only ever
    /// rewritten to name fewer entries, so a change shortens it, and a stamp that is the same is a file
    /// that is the same.
    ///
    /// `None` is a pack that holds nothing: there is no index, or what is there does not read. Both are
    /// the same answer to a lookup, and neither is kept, a pack that comes back is read afresh.
    ///
    /// The state is passed in rather than looked up here, so that a lookup walking over many packs asks
    /// for it once rather than once a pack.
    pub(super) async fn pack_index(
        &self,
        state: &RootState,
        kind: PackKind,
        index: u64,
    ) -> Result<Option<Arc<PackIndex>>, Error> {
        let index_path = self.index_path(kind, index);
        let metadata = match tokio::fs::metadata(&index_path).await {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                forget_pack_index(state, kind, index);

                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        let stamp = Stamp {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        };
        let known = (kind, index);

        let kept = state
            .indices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&known)
            .filter(|kept| kept.stamp == stamp)
            .map(|kept| Arc::clone(&kept.index));

        if let Some(kept) = kept {
            return Ok(Some(kept));
        }

        let bytes = match tokio::fs::read(&index_path).await {
            Ok(bytes) => bytes,
            // The index was statted and then taken away before it was read, what dropping a pack's last
            // entry does. A pack that is not there is a pack that holds nothing, which is the same answer
            // as an index that is not there.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                forget_pack_index(state, kind, index);

                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };

        let Ok(decoded) = PackIndex::decode(&bytes) else {
            return Ok(None);
        };
        let decoded = Arc::new(decoded);

        state
            .indices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                known,
                KeptIndex {
                    stamp,
                    index: Arc::clone(&decoded),
                },
            );

        Ok(Some(decoded))
    }

    /// The number the next pack is given: one past the highest there is.
    async fn next_pack_index(&self) -> Result<u64, Error> {
        Ok(self
            .packs()
            .await?
            .last()
            .map_or(0, |last| last.saturating_add(1)))
    }

    /// The directory the loose entries of `kind` are kept in.
    ///
    /// A manifest pack keeps its index beside the loose manifests rather than beside the packs, see
    /// [`index_path`](RorolalaStorage::index_path), so for a manifest this and
    /// [`index_directory`](RorolalaStorage::index_directory) are one directory, and for an object they
    /// are two.
    fn loose_directory(&self, kind: PackKind) -> PathBuf {
        self.root.join(match kind {
            PackKind::Object => OBJECTS_DIR,
            PackKind::Manifest => MANIFEST_DIR,
            PackKind::TreeIndex => TREE_DIR,
        })
    }

    /// The directory the indexes of the packs of `kind` are kept in.
    fn index_directory(&self, kind: PackKind) -> PathBuf {
        self.root.join(match kind {
            PackKind::Object => PACKED_DIR,
            PackKind::Manifest => MANIFEST_DIR,
            PackKind::TreeIndex => TREE_DIR,
        })
    }
}

/// A run of entries being written into packs, rather than one file each.
///
/// It is what [`RorolalaStorage::begin_batch`] hands back, and what a sync of many small contents
/// writes what arrived through. The entries of one kind share a pack, and the pack is closed once the
/// next entry would take it over the size the store allows, the same bound
/// [`pack`](LockingGuard::pack) keeps, so a store filled by batches is one packing is not surprised by.
///
/// What is written is what a loose entry would have been, frame and all: packing changes where an
/// entry lives and nothing else, so everything that reads a store back reads a batch's packs the way
/// it reads any other.
pub struct Batch {
    /// The store the packs are written into.
    store: RorolalaStorage,
    /// The object pack being written, once an object has arrived.
    objects: Option<Packing>,
    /// The manifest pack being written, once a manifest has arrived.
    manifests: Option<Packing>,
    /// The tree node pack being written, once a node has arrived.
    trees: Option<Packing>,
    /// Every entry this batch has already written, as its kind and its key.
    ///
    /// One key has one entry *per kind*: an object and a manifest under the same key are two
    /// entries, a chunk whose bytes are the very content some key names is exactly that case, and
    /// a key this batch was handed twice would otherwise have the pack name it twice, which an index
    /// refuses.
    written: BTreeSet<(PackKind, Key)>,
    /// How large a pack may grow before another is started.
    max: u64,
    /// The codec arrived content is framed with.
    codec: Codec,
    /// How many entries have been written, which is what publishing answers with.
    entries: usize,
}

impl Batch {
    /// Writes `plain` as the object kept under `key`.
    ///
    /// The key must be the hash of `plain`, what a caller of a batch has is a key and the bytes it
    /// arrived with, so hashing again would be a hash of every byte that crosses for the sake of
    /// what the caller already knew.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack cannot be written.
    pub async fn add(&mut self, key: &Key, plain: &[u8]) -> Result<(), Error> {
        self.put(PackKind::Object, key, Layout::Single, plain).await
    }

    /// Writes `plain` as the object kept under `key`, encoded with `codec`.
    ///
    /// A caller that has the choice the content would have been written with uses this rather than
    /// [`add`](Self::add): a batch's own codec is one answer for every entry, while a store writing a
    /// file chooses a codec per file, and a pack is read back by the frame's own codec.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack cannot be written.
    pub async fn add_with_codec(
        &mut self,
        codec: Codec,
        key: &Key,
        plain: &[u8],
    ) -> Result<(), Error> {
        self.put_with_codec(PackKind::Object, key, Layout::Single, plain, codec)
            .await
    }

    /// Writes `content` as the store would, but into this batch's packs.
    ///
    /// The cut is the choice's, not the batch's, so a caller that read a file and chose how it is
    /// written gets the same chunks and manifest a loose write would have made. Both go into packs:
    /// a run of many small files is then a few pack files rather than two loose entries each, which
    /// is where a first staging of a tree spends its time.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if a pack cannot be written.
    pub async fn add_content(
        &mut self,
        content: &[u8],
        choice: AlgorithmChoice,
    ) -> Result<Key, Error> {
        let key = key_of(content);
        let ranges = choice.chunking().split(content);

        if ranges.len() < 2 {
            self.add_with_codec(choice.codec(), &key, content).await?;

            return Ok(key);
        }

        let mut manifest = Manifest::default();

        for range in ranges {
            let chunk = &content[range];
            let chunk_key = key_of(chunk);

            self.add_with_codec(choice.codec(), &chunk_key, chunk)
                .await?;
            manifest.push(ManifestChunk::new(chunk_key, chunk.len() as u64));
        }

        self.add_manifest_with_codec(choice.codec(), &key, &manifest)
            .await?;

        Ok(key)
    }

    /// Writes `plain` as the tree node kept under `key`.
    ///
    /// The key must be the hash of `plain`, which the side taking a transfer checks before it
    /// writes what arrived, so what a batch holds is one entry a reader can believe.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack cannot be written.
    pub async fn add_tree(&mut self, key: &Key, plain: &[u8]) -> Result<(), Error> {
        self.put(PackKind::TreeIndex, key, Layout::Single, plain)
            .await
    }

    /// Writes `manifest` as how the content under `key` is put back together.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack cannot be written.
    pub async fn add_manifest(&mut self, key: &Key, manifest: &Manifest) -> Result<(), Error> {
        let plain = manifest.encode();

        self.put(PackKind::Manifest, key, Layout::Chunked, &plain)
            .await
    }

    /// Writes `manifest` as how the content under `key` is put back together, encoded with `codec`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the pack cannot be written.
    pub async fn add_manifest_with_codec(
        &mut self,
        codec: Codec,
        key: &Key,
        manifest: &Manifest,
    ) -> Result<(), Error> {
        let plain = manifest.encode();

        self.put_with_codec(PackKind::Manifest, key, Layout::Chunked, &plain, codec)
            .await
    }

    /// Gives the packs their indexes, which is what makes them a store's.
    ///
    /// The object pack is published before the manifest pack: a manifest names chunks, and a manifest
    /// a reader can find before the chunks it names is a content the store claims and cannot put back
    /// together, while chunks with no manifest are objects nothing refers to, which a store may hold
    /// as readily as any other object.
    ///
    /// What is answered is how many entries were written.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if a pack or its index cannot be written.
    pub async fn publish(mut self) -> Result<usize, Error> {
        let written = self.entries;

        for kind in PackKind::ALL {
            let slot = match kind {
                PackKind::Object => self.objects.take(),
                PackKind::Manifest => self.manifests.take(),
                PackKind::TreeIndex => self.trees.take(),
            };
            let Some(packing) = slot else {
                continue;
            };

            // A pack nothing was written into is not a pack: its file was claimed by beginning one,
            // and what is left of it is the garbage a write cut short leaves rather than an entry a
            // reader could reach.
            if packing.directory.is_empty() {
                self.store
                    .drop_entry(&self.store.pack_path(packing.index))
                    .await?;

                continue;
            }

            self.store.finish_pack(packing).await?;
        }

        Ok(written)
    }

    /// Writes one entry, framed as its kind says, into the pack of that kind.
    async fn put(
        &mut self,
        kind: PackKind,
        key: &Key,
        layout: Layout,
        plain: &[u8],
    ) -> Result<(), Error> {
        self.put_with_codec(kind, key, layout, plain, self.codec)
            .await
    }

    /// Writes one entry framed with `codec` rather than the batch's own.
    async fn put_with_codec(
        &mut self,
        kind: PackKind,
        key: &Key,
        layout: Layout,
        plain: &[u8],
        codec: Codec,
    ) -> Result<(), Error> {
        if !self.written.insert((kind, *key)) {
            return Ok(());
        }

        let frame = Frame {
            version: FRAME_VERSION,
            codec,
            layout,
            plain_len: plain.len() as u64,
        };
        let header = frame.encode();
        let payload = codec.encode(plain)?;
        let len = u64::try_from(header.len().saturating_add(payload.len())).unwrap_or(u64::MAX);

        // A pack is closed once the next entry would take it over the size the store allows. An
        // entry larger than that is a pack of its own, since a limit cannot be met by an entry that
        // is over it, the same rule `pack_ranges` keeps.
        let reached = self.slot(kind).is_some_and(|packing| {
            !packing.directory.is_empty() && packing.held().saturating_add(len) > self.max
        });
        if reached {
            let Some(packing) = self.take_slot(kind) else {
                return Err(Error::Malformed);
            };
            self.store.finish_pack(packing).await?;
        }

        let packing = self.open(kind).await?;

        // What is staged is handed over before it takes on more, so a stage is one write of about
        // one stage rather than a write per entry.
        if !packing.staging.is_empty()
            && packing
                .staging
                .len()
                .saturating_add(header.len())
                .saturating_add(payload.len())
                > STAGING_BYTES
        {
            packing.flush_staged().await?;
        }

        let offset = packing.held();
        packing.staging.extend_from_slice(&header);
        packing.staging.extend_from_slice(&payload);
        packing.directory.push(PackEntry::new(*key, offset, len));

        self.entries = self.entries.saturating_add(1);

        Ok(())
    }

    /// The pack of `kind` being written, begun if there is none yet.
    async fn open(&mut self, kind: PackKind) -> Result<&mut Packing, Error> {
        if self.slot(kind).is_none() {
            let packing = self.store.begin_pack(kind).await?;
            *self.slot_mut(kind) = Some(packing);
        }

        // UNWRAP: the pack was just begun when there was none, so there is one to write into, a
        // caller only reaches here having inserted above or found one already there.
        self.slot_mut(kind).as_mut().ok_or(Error::Malformed)
    }

    /// The pack of `kind` being written, if one is.
    const fn slot(&self, kind: PackKind) -> Option<&Packing> {
        match kind {
            PackKind::Object => self.objects.as_ref(),
            PackKind::Manifest => self.manifests.as_ref(),
            PackKind::TreeIndex => self.trees.as_ref(),
        }
    }

    /// The pack of `kind`, for beginning one in its place.
    const fn slot_mut(&mut self, kind: PackKind) -> &mut Option<Packing> {
        match kind {
            PackKind::Object => &mut self.objects,
            PackKind::Manifest => &mut self.manifests,
            PackKind::TreeIndex => &mut self.trees,
        }
    }

    /// Takes the pack of `kind` out, so that it can be finished.
    const fn take_slot(&mut self, kind: PackKind) -> Option<Packing> {
        self.slot_mut(kind).take()
    }
}

/// One entry to be written into a pack: which kind it is, its key, how long it is, and where its bytes
/// are read from.
type Planned = (PackKind, Key, u64, Source);

/// What a collecting run would take away, worked out before anything is asked of the caller.
///
/// The plan is read-only work: it enumerates the store, asks each entry whether one of the keys the
/// caller handed in names it, and holds what is left over. Making one changes nothing, so a run can
/// show what a collecting would do and ask before it does it, which is what a taking-away that
/// cannot be undone owes the caller.
#[derive(Clone, Default)]
pub struct CollectPlan {
    /// The entries the plan takes away, in kind then key order: which kind, which key, how long the
    /// entry is, and where its bytes sit.
    removed: Vec<Planned>,
    /// How many entries the plan keeps although no key the caller handed in names them, because
    /// they were written recently enough to sit inside the grace.
    kept_by_grace: usize,
}

impl CollectPlan {
    /// How many entries the plan takes away.
    #[must_use]
    pub const fn removed(&self) -> usize {
        self.removed.len()
    }

    /// How many bytes the entries the plan takes away occupy, frames included.
    #[must_use]
    pub fn removed_len(&self) -> u64 {
        self.removed
            .iter()
            .fold(0_u64, |all, (_, _, len, _)| all.saturating_add(*len))
    }

    /// How many entries the plan keeps on the grace alone.
    ///
    /// These are entries no key the caller handed in names, but which were written recently enough
    /// that taking them could take a write that is still on its way: they are kept, and the next
    /// collecting run decides them on the references it sees.
    #[must_use]
    pub const fn kept_by_grace(&self) -> usize {
        self.kept_by_grace
    }

    /// The kind and key of every entry the plan takes away, so the collecting that carries this
    /// plan out knows what to leave out of the packs it writes.
    fn dead(&self) -> BTreeSet<(PackKind, Key)> {
        self.removed
            .iter()
            .map(|(kind, key, _, _)| (*kind, *key))
            .collect()
    }
}

/// What a collecting run took away, and whether it changed anything.
#[derive(Clone, Copy, Default)]
pub struct CollectReport {
    /// How many entries were taken away, as the collecting found them: an entry already gone
    /// between the plan and the collecting is not counted, there is nothing left of it.
    removed: usize,
    /// How many bytes the entries taken away occupy, frames included.
    removed_len: u64,
    /// How many entries were kept on the grace alone, as the plan counted them.
    kept_by_grace: usize,
    /// Whether the store was changed: packs written, old ones dropped, entries taken away.
    changed: bool,
}

impl CollectReport {
    /// How many entries were taken away.
    #[must_use]
    pub const fn removed(&self) -> usize {
        self.removed
    }

    /// How many bytes the entries taken away occupy, frames included.
    #[must_use]
    pub const fn removed_len(&self) -> u64 {
        self.removed_len
    }

    /// How many entries were kept on the grace alone.
    #[must_use]
    pub const fn kept_by_grace(&self) -> usize {
        self.kept_by_grace
    }

    /// Whether anything changed: a collecting that took nothing away and found the store already
    /// laid out as its kept entries would be laid out changed nothing.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.changed
    }
}

/// Where an entry being written into a pack is read from.
///
/// A plan holds one entry to a source and is copied by whoever keeps it, so the enum is cloned
/// cheaply rather than borrowed through the plan.
#[derive(Clone)]
enum Source {
    /// The loose entry file it sits in.
    Loose(PathBuf),
    /// Inside the pack of a number, at an offset and of a length.
    Packed {
        /// The number of the pack the entry sits in.
        index: u64,
        /// How many bytes into that pack the entry starts.
        offset: u64,
        /// How many bytes of that pack the entry takes up.
        len: u64,
    },
}

/// A pack being written: what it holds, the file, and how big it is.
struct Packing {
    /// Which kind of entry the pack holds.
    kind: PackKind,
    /// The number claimed for this pack.
    index: u64,
    /// The pack file, open for writing.
    file: tokio::fs::File,
    /// What the pack holds so far, in key order.
    directory: PackIndex,
    /// How many bytes of the pack have been written to the file.
    size: u64,
    /// Entries accepted but not yet written to the file, in the order they were taken on.
    ///
    /// A pack of small entries is written a few megabytes at a time rather than an entry at a time:
    /// every write to a file is a hand-over to a thread that can block, and a store taking a
    /// thousand chunks of a few kilobytes would otherwise pay one per chunk for a file that is
    /// written once.
    staging: Vec<u8>,
}

impl Packing {
    /// How many bytes of the pack are spoken for, whether or not they have reached the file.
    fn held(&self) -> u64 {
        self.size
            .saturating_add(u64::try_from(self.staging.len()).unwrap_or(u64::MAX))
    }

    /// Writes what is staged to the file, so that it is the pack's rather than this being built.
    async fn flush_staged(&mut self) -> Result<(), Error> {
        use tokio::io::AsyncWriteExt as _;

        if self.staging.is_empty() {
            return Ok(());
        }

        self.file.write_all(&self.staging).await?;
        self.size = self
            .size
            .saturating_add(u64::try_from(self.staging.len()).unwrap_or(u64::MAX));
        self.staging.clear();

        Ok(())
    }
}

/// How many bytes of a pack are staged in memory before they are written.
///
/// It bounds what one pack being written holds beyond the entries themselves, and it is large enough
/// that a content of small entries is a handful of writes rather than one per entry.
const STAGING_BYTES: usize = 1 << 20;

/// Where the entries of one kind begin and end.
///
/// A pack holds one kind, see [`write_packs`](RorolalaStorage::write_packs), so what is written as
/// one kind's packs is one run of `entries`. This is those runs, which `entries` being in kind then key
/// order is what makes them.
fn kind_runs(entries: &[Planned]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;

    for at in 1..entries.len() {
        if entries[at].0 != entries[start].0 {
            runs.push(start..at);
            start = at;
        }
    }

    if start < entries.len() {
        runs.push(start..entries.len());
    }

    runs
}

/// Where the packs of `entries` begin and end, one pack each.
///
/// The entries are taken in the order they are given, which is key order, and a pack is closed once
/// the next entry would take it over `max`. An entry larger than `max` is a pack of its own, since a
/// limit cannot be met by a single entry that is over it.
fn pack_ranges(entries: &[Planned], max: u64) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut size = 0_u64;

    for (at, (_, _, len, _)) in entries.iter().enumerate() {
        if at > start && size.saturating_add(*len) > max {
            ranges.push(start..at);
            start = at;
            size = 0;
        }

        size = size.saturating_add(*len);
    }

    if start < entries.len() {
        ranges.push(start..entries.len());
    }

    ranges
}

/// The groups of keys `entries` are written into, one group per pack.
///
/// This is the shape `write_packs` gives, worked out without reading a byte: it is what tells a store
/// already laid out that way from one that is not.
fn planned_groups(entries: &[Planned], max: u64) -> Vec<Vec<Key>> {
    let mut groups = Vec::new();

    for run in kind_runs(entries) {
        let part = &entries[run];

        for range in pack_ranges(part, max) {
            groups.push(part[range].iter().map(|(_, key, _, _)| *key).collect());
        }
    }

    groups
}

/// What this process keeps for one store root, shared by every store of it.
#[derive(Default)]
pub(super) struct RootState {
    /// The lock the packs' mutations are held under, see `root_state`.
    pub(super) packing: AsyncMutex<()>,
    /// The pack indexes that have been read, by kind and pack number.
    pub(super) indices: StdMutex<HashMap<(PackKind, u64), KeptIndex>>,
    /// The packs of each kind as they were last listed, and the directory that said so.
    pub(super) packs: StdMutex<HashMap<PackKind, KeptPacks>>,
}

/// The packs of one kind as they were last listed, and what the directory looked like then.
///
/// A lookup walks every pack of its kind, so a store whose entries are packed pays for the list of
/// them on every read: listing a directory is a walk, and it was being walked once per entry read.
/// The list is kept with the directory's stamp, in the same way a pack's index is kept with the
/// file's, a pack begins by creating its file and ends by renaming its index into this directory, so
/// a directory that has not changed names the packs it named before.
pub(super) struct KeptPacks {
    /// The directory's length and modification time, which is how a changed one is told.
    stamp: Stamp,
    /// The pack numbers, lowest first, shared so that handing it out copies a pointer.
    indices: Arc<Vec<u64>>,
}

/// A pack index that has been read, and what its file looked like when it was.
pub(super) struct KeptIndex {
    /// The file's length and modification time, which is how a changed one is told.
    stamp: Stamp,
    /// The index itself, shared so that handing it out copies a pointer rather than the list.
    index: Arc<PackIndex>,
}

/// What says one version of a file from another without reading it.
///
/// It is a length and a modification time rather than either alone: rewrites of an index in this store
/// always shorten it, so a length that is the same is a file that did not change, and the time agrees
/// with that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    /// When the file was last written, where the filesystem tells it.
    modified: Option<SystemTime>,
    /// How long the file is.
    len: u64,
}

/// Drops what was read of the pack of `kind` and `index`, since there is no pack there to have read.
///
/// What was read is dropped whenever the index is gone, so that a pack number later given to another
/// pack is not answered with what the last one held. A number is given out as one past the highest
/// there is, so emptying a pack frees its number for the next packing, and an index read as a stale
/// one would name entries at offsets that no longer mean them.
fn forget_pack_index(state: &RootState, kind: PackKind, index: u64) {
    state
        .indices
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&(kind, index));
}

/// The state this process keeps for each store root, by the root it is for.
///
/// It is by root rather than by store because a store is handed out freely, `at`, `create` and `locate`
/// each make a new one for one directory, and two of them still describe one set of packs, and so have
/// to share one lock and one view of what has been read.
///
/// An entry is kept for the life of the process once it is handed out, so the map grows with the number
/// of distinct stores this process has changed, not with the number of changes. That is a handful of
/// workspaces and vaults for a daemon, which is why nothing drops them: state that could be dropped
/// under a running operation is worse than state that stays.
fn root_states() -> &'static StdMutex<HashMap<PathBuf, Arc<RootState>>> {
    /// Every root this process has kept state for.
    static STATES: OnceLock<StdMutex<HashMap<PathBuf, Arc<RootState>>>> = OnceLock::new();

    STATES.get_or_init(|| StdMutex::new(HashMap::new()))
}
