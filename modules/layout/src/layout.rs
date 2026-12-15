//! The layout: which path names which `Uuid`, and what is kept for each.
//!
//! A layout is the one thing about a version control that is *not* immutable: everything else is
//! content-addressed and never changes, while a layout says what the work is made of right now.
//! So it is kept differently from everything else, as a log of changes appended to, replayed into
//! memory, and answered from there.
//!
//! # How it is kept
//!
//! Changes are spread over a fixed number of **shards**, and the shard a change belongs to is
//! decided by the `Uuid` it names. Everything about one `Uuid`, the path it is at and what it
//! holds, is in that one shard, which is what lets a shard be written down on its own. Each shard
//! is a log a change is appended to with a single write and then flushed, so a change is on disk by
//! the time the call returns, and two writers, in one process or in several, appending at once
//! cannot tear each other's record. Nothing is locked across a write, and no writer waits for
//! another except one appending to the same shard.
//!
//! Each shard also has a **snapshot**: everything it holds, written down whole, so the log that led
//! to it can be dropped. [`Layout::compact`] reads what a shard's log still holds into the snapshot
//! and empties the log, one shard at a time, a shard being compacted is the only one not being
//! written, so a compaction never stops the others. Emptying a log leaves no reader safe to read on
//! from where it had got to, so a compaction **ages** the log: a reader holding an offset into the
//! age before it starts again from the beginning.
//!
//! Reads are answered from memory. Opening the layout reads the snapshot of every shard that has
//! one and replays its log into memory, and [`Layout::refresh`] replays whatever has been appended
//! since, so a reader that wants what another process has just written calls it, and a reader that
//! does not pays nothing. A shard with nothing written down yet is opened only when it gets
//! something to write or to read, so opening a layout pays for the shards it holds rather than for
//! all sixteen.
//!
//! A log that has grown past what replaying it costs is folded into its snapshot on its own: the
//! first write a [`Layout`] makes checks the sizes of its logs and snapshots and compacts when the
//! logs have outgrown them. Opening and reading never compact, so a reader that only reads leaves
//! the files as they are, and a layout being read beside writers is rewritten only by a write.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use uuid::Uuid;

use crate::data::MutableData;
use crate::error::LayoutError;
use crate::log::ShardLog;
use crate::path::LayoutPath;
use crate::record::Record;
use crate::slot::Slot;

/// How many shards a layout's changes are spread over.
///
/// It is fixed, since it decides which file a change is written to; a shard per `Uuid` group keeps
/// two writers apart unless they are changing the same group.
const SHARD_COUNT: usize = 16;

/// What a shard's log and snapshot are named.
const LOG_PREFIX: &str = "log-";
const LOG_SUFFIX: &str = ".wal";
const SNAPSHOT_PREFIX: &str = "snap-";
const SNAPSHOT_SUFFIX: &str = ".bin";

/// The smallest log, in bytes, that is compacted for its own sake.
///
/// A compaction writes every shard's snapshot down and raises the age beside each log, so what it
/// costs is a flush per shard rather than a flush per change. Reading a log costs far less than
/// writing a snapshot, so a layout whose history is short is left alone: below this a log is many
/// thousands of changes, and replaying them is cheaper than folding them, and a layout that small
/// is one whose open is a few milliseconds either way.
const COMPACT_AT: u64 = 1024 * 1024;

/// How many times its own snapshots a log may hold before it is compacted.
///
/// What an open replays is the log, and what it reads whole is the snapshots, so the two are the
/// same kind of cost once the log is longer: a log shorter than the snapshots beside it adds less to
/// an open than the snapshots do, and one that is longer is most of it. A log no longer than them is
/// where the fold is worth its flush: at twenty thousand entries a snapshot is about a mebibyte, so
/// the log is folded back to that every eighteen thousand changes or so, a compaction of under a
/// tenth of a second, spread over changes that each cost microseconds.
const LOG_PER_SNAPSHOT: u64 = 1;

/// A layout, kept in a directory and answered from memory.
pub struct Layout {
    /// The directory the layout is kept in.
    dir: PathBuf,

    /// A shard per group of `Uuid`s: its log, its snapshot in memory, and the `Uuid`s it holds.
    shards: Vec<RwLock<Shard>>,

    /// Which path names which `Uuid`, kept in step with the shards.
    index: RwLock<Index>,

    /// Whether the first write has already checked whether the logs need compacting.
    ///
    /// Only the first write a layout handle makes checks: a run that writes many changes pays for
    /// one look at the directory rather than one per change, and the next command opens the layout
    /// again and checks again. Reads never check.
    post_write_checked: AtomicBool,
}

/// One shard: the log of its changes, and everything about the `Uuid`s in it.
struct Shard {
    /// The log this shard's changes are appended to, once the shard has something written down or
    /// is written to; `None` while a shard with no snapshot and no log is only a place a change
    /// could go.
    log: Option<ShardLog>,

    /// What each `Uuid` in this shard is: its path and what it holds.
    slots: HashMap<Uuid, Slot>,
}

/// Which path names which `Uuid`, and the same backwards.
///
/// It is derived from the shards and kept in step with them rather than stored on its own: a `Uuid`
/// is at one path, and a path names one `Uuid`.
#[derive(Default)]
struct Index {
    /// The `Uuid` each path names.
    id_of: HashMap<LayoutPath, Uuid>,
    /// The path each `Uuid` is at.
    path_of: HashMap<Uuid, LayoutPath>,
}

/// What a layout holds that is half-made: entries no path names, and paths that name none.
///
/// Both are legitimate between the two changes a create is, so neither is an error. They are worth
/// seeing, though, because one that never resolves is a create that did not finish.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Orphans {
    /// Entries (`Uuid`s) no path names.
    pub without_path: Vec<Uuid>,
    /// Paths whose `Uuid` holds nothing.
    pub without_entry: Vec<LayoutPath>,
}

/// How much disk a layout's two kinds of file take.
///
/// The logs are what an open replays and the snapshots are what it reads whole, so this is the pair
/// a caller weighs when deciding whether a compaction is worth its write: a log far longer than the
/// snapshot it would be folded into is time paid on every open, while a log shorter than it is not.
/// It is read from the directory as it stands, so two processes writing at once make it a moment's
/// answer rather than a fact.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LayoutSizes {
    /// How many bytes the shards' logs hold between them.
    pub logs: u64,
    /// How many bytes the shards' snapshots hold between them.
    pub snapshots: u64,
}

impl Layout {
    /// Opens the layout kept in `dir`, making the directory and its model version if they are not
    /// there.
    ///
    /// Every shard that has a snapshot or a non-empty log is read and replayed into memory, so what
    /// is answered afterwards is the layout as the two describe it at the moment it was opened. A
    /// shard with nothing written down is left empty, and its log is made when it is first written
    /// to, so opening a layout does not create sixteen empty logs.
    ///
    /// `open` makes what it does not find, so a reader may not ask it about a copy it did not make:
    /// see [`Layout::open_existing`].
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::Io`] if a file could not be made or read, and [`LayoutError::Malformed`]
    /// if one holds bytes this build cannot read.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, LayoutError> {
        Self::open_in(dir.as_ref(), true)
    }

    /// Opens the layout kept in `dir`, which has to be there already.
    ///
    /// It is the open a *reader* makes of a layout it did not create, the read-only copy a fetch
    /// leaves, say, and it makes nothing: a directory with none of the layout's own files in it is
    /// [`LayoutError::Io`] with [`std::io::ErrorKind::NotFound`], not a layout holding nothing. That
    /// distinction is the whole of it: an open that made the sixteen logs would let an empty
    /// directory pass for a fetched copy, and a reading command would answer "the layout holds
    /// nothing" where the truth is "nothing was fetched".
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::Io`] if a file is not there or could not be read, and
    /// [`LayoutError::Malformed`] if one holds bytes this build cannot read.
    pub fn open_existing(dir: impl AsRef<Path>) -> Result<Self, LayoutError> {
        Self::open_in(dir.as_ref(), false)
    }

    /// Opens the layout kept in `dir`, making what is missing only where `create` says it may.
    ///
    /// A shard is read as one whole, its snapshot and the log after it under one lock, because
    /// the two are written by a compaction in the order that makes them a pair only together: a
    /// snapshot written down whole and the log emptied after it. Read apart, an open that fell
    /// between the two would answer a layout missing every change the compaction had just folded
    /// into the snapshot it did not see. A shard with neither a snapshot nor a non-empty log has
    /// nothing to read under that lock, so no handle is opened for it until a write or a refresh
    /// finds something there.
    ///
    /// # Errors
    ///
    /// Returns what [`Layout::open`] does: the files are made here when `create` is true, and asked
    /// for when it is not.
    fn open_in(dir: &Path, create: bool) -> Result<Self, LayoutError> {
        let dir = dir.to_path_buf();

        if create {
            std::fs::create_dir_all(&dir)?;
        }

        // What the Layout is written in is stated before anything is replayed: records this build
        // would misread are refused here, while the directory is still untouched.
        crate::version::check(&dir, create)?;

        let mut any_layout_file = false;
        let mut shards = Vec::with_capacity(SHARD_COUNT);
        for shard in 0..SHARD_COUNT {
            let (snapshot_there, log_length) = shard_files(&dir, shard)?;
            any_layout_file |= snapshot_there || log_length.is_some();

            // A shard with nothing written down has no snapshot to decode and no log to replay, and
            // holding no handle for it is what keeps an open from paying for fifteen empty shards.
            if !snapshot_there && log_length.is_none_or(|length| length == 0) {
                shards.push(RwLock::new(Shard {
                    log: None,
                    slots: HashMap::new(),
                }));
                continue;
            }

            let mut log = if create {
                ShardLog::open(&log_path(&dir, shard))?
            } else {
                ShardLog::open_existing(&log_path(&dir, shard))?
            };

            let (snapshot, appended) = log.read_whole(&snapshot_path(&dir, shard))?;
            let mut slots = if snapshot.is_empty() {
                HashMap::new()
            } else {
                crate::snapshot::decode(&snapshot)?
            };
            let read = replay(&appended, &mut slots, &mut Vec::new())?;
            log.advance(read as u64);

            shards.push(RwLock::new(Shard {
                log: Some(log),
                slots,
            }));
        }

        // An open that found none of the Layout's own files in the directory is the "nothing was
        // fetched" refusal a reader of a copy relies on. The model version is a Layout file too: a
        // layout that was made and nothing written to holds it and no log, and it is a Layout.
        if !create
            && !any_layout_file
            && !dir.join(crate::version::MODEL_VERSION_FILE).try_exists()?
        {
            return Err(LayoutError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no Layout files in `{}`", dir.display()),
            )));
        }

        let index = derived_index(&shards);

        Ok(Self {
            dir,
            shards,
            index: RwLock::new(index),
            post_write_checked: AtomicBool::new(false),
        })
    }

    /// Every file a layout keeps, written down whole, as a copy of it is kept.
    ///
    /// What a shard is written down as is its memory rather than its own two files: a snapshot and a
    /// log on disk are a change or more apart whenever another process is writing or compacting, and
    /// what a copy of a layout is for is one whole of it rather than the halves of two. Each shard is
    /// therefore written as a snapshot holding all of it, with an empty log after it, which is a
    /// layout a reader opens without replaying anything.
    ///
    /// What is written is a function of what the layout holds and nothing else, a shard's entries in
    /// `Uuid` order, so one unchanged layout is the same bytes every time it is written. That is
    /// what lets a copy's own bytes say whether it is up to date with the layout it was taken from.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::Malformed`] if what a shard holds cannot be written down.
    pub fn as_files(&self) -> Result<Vec<(String, Vec<u8>)>, LayoutError> {
        let mut files = Vec::with_capacity(SHARD_COUNT * 2);

        for (shard, shard_lock) in self.shards.iter().enumerate() {
            // The shard is held only while it is written down: what comes after is a list being built,
            // and a lock held over it is a writer kept waiting for nothing.
            let encoded = {
                let slots = lock_read(shard_lock);

                crate::snapshot::encode(&slots.slots)
            };

            files.push((snapshot_name(shard), encoded));
            files.push((log_name(shard), Vec::new()));
        }

        // A copy of a Layout is a Layout, so it states the version it is written in beside the files
        // that hold it, and a copy written by a newer build is refused where it is opened.
        files.push((
            crate::version::MODEL_VERSION_FILE.to_owned(),
            crate::version::text().into_bytes(),
        ));
        files.sort();

        Ok(files)
    }

    /// The directory the layout is kept in.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How many bytes the shards' logs and snapshots hold between them.
    ///
    /// It is one `metadata` per file rather than a read of them, so what it costs is a directory's
    /// worth of lookups and not a layout's worth of bytes, which is what makes it cheap enough to
    /// ask before every change an action makes. A file that is not there counts as no bytes, since
    /// a compaction may be part of the way through emptying a log when this is asked.
    #[must_use]
    pub fn sizes(&self) -> LayoutSizes {
        let mut sizes = LayoutSizes::default();

        for shard in 0..SHARD_COUNT {
            let log = log_path(&self.dir, shard);
            let snapshot = snapshot_path(&self.dir, shard);

            sizes.logs += size_of(&log);
            sizes.snapshots += size_of(&snapshot);
        }

        sizes
    }

    /// Reads and applies every change appended since the last read.
    ///
    /// It is what makes a reader see what another writer has just written, and what opening does to
    /// read the logs back. A shard that was empty when this layout opened is opened here when it
    /// now has a snapshot or a non-empty log, so a writer that created a shard after this reader
    /// opened the layout is still seen. A record that is not all there, a write a crash cut short,
    /// stops the read where it began rather than failing, so what was written whole is what is
    /// applied.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::Io`] if a log could not be read, and [`LayoutError::Malformed`] if a
    /// whole record on disk is not one this build wrote.
    pub fn refresh(&self) -> Result<(), LayoutError> {
        for (shard, shard_lock) in self.shards.iter().enumerate() {
            let (restored, records) = {
                let mut held = lock_write(shard_lock);

                let (bytes, snapshot) = if let Some(mut log) = held.log.take() {
                    let polled = log.poll()?;
                    held.log = Some(log);

                    (polled, None)
                } else {
                    let (snapshot_there, log_length) = shard_files(&self.dir, shard)?;
                    if !snapshot_there && log_length.is_none_or(|length| length == 0) {
                        // Nothing has been written down for this shard yet, so it stays empty and
                        // unopened until something is.
                        continue;
                    }

                    // This shard was empty when the layout opened, so its log is opened here and
                    // its snapshot, if another run has compacted one, is read with the log after it
                    // under the same lock.
                    let mut log = ShardLog::open_existing(&log_path(&self.dir, shard))?;
                    let (snapshot, appended) = log.read_whole(&snapshot_path(&self.dir, shard))?;
                    held.log = Some(log);

                    (appended, Some(snapshot))
                };

                let opened_lazily = snapshot.is_some();
                if let Some(snapshot) = snapshot
                    && !snapshot.is_empty()
                {
                    held.slots = crate::snapshot::decode(&snapshot)?;
                }

                // A shard opened lazily had no memory before this read, so what its snapshot and
                // log describe is put into the index from the slots as they stand rather than from
                // records this handle never saw written. Records of a shard already open are
                // applied to the index as before.
                let mut records = Vec::new();
                let read = if opened_lazily {
                    replay(&bytes, &mut held.slots, &mut Vec::new())?
                } else {
                    replay(&bytes, &mut held.slots, &mut records)?
                };
                if let Some(log) = held.log.as_mut() {
                    log.advance(read as u64);
                }

                let restored = opened_lazily.then(|| {
                    held.slots
                        .iter()
                        .filter_map(|(id, slot)| slot.path.clone().map(|path| (path, *id)))
                        .collect::<Vec<_>>()
                });

                drop(held);
                (restored, records)
            };

            let mut index = lock_write(&self.index);
            if let Some(bindings) = restored {
                for (path, id) in bindings {
                    index.bind(path, id);
                }
            } else {
                for record in &records {
                    apply_index(&mut index, record)?;
                }
            }
            drop(index);
        }

        Ok(())
    }

    /// Writes every shard down whole and empties its log.
    ///
    /// One shard is compacted at a time, each under its own lock, so a writer changing one shard is
    /// never held up by another shard being compacted. What a shard is compacted from is its own
    /// snapshot and log, so nothing another shard does reaches it. A shard whose log holds no bytes
    /// is passed over: it has nothing to fold into a snapshot, and what it costs to say so is a
    /// flush of a snapshot that would be what is already there.
    ///
    /// A shard's log is locked exclusively for the whole of its compaction, reading what it still
    /// holds, writing the snapshot down, raising the age and emptying it. Appending locks the log
    /// too, so a writer in this process or another is held up only while the shard it is writing to
    /// is being compacted, never globally; and because what is still in the log is folded into the
    /// snapshot before the log is emptied, a writer's change is never one the compaction did not see.
    ///
    /// What another writer has appended since this handle last read is read in first, which also
    /// opens any shard this handle left unopened when it was empty. A compaction therefore folds
    /// every change that was already written down when it ran, not only the shards this handle
    /// happened to have open.
    ///
    /// # Errors
    ///
    /// Returns why a snapshot could not be written or a log could not be emptied.
    pub fn compact(&self) -> Result<(), LayoutError> {
        self.refresh()?;

        for (shard, shard_lock) in self.shards.iter().enumerate() {
            let mut held = lock_write(shard_lock);

            let mut done = Vec::new();
            {
                let Shard { log, slots } = &mut *held;
                let Some(log) = log.as_mut() else {
                    // The refresh above left this shard empty: it has no snapshot and no log to
                    // fold, and opening a handle for it would only say so.
                    continue;
                };
                log.compact(|remaining| {
                    replay(remaining, slots, &mut done)?;
                    crate::snapshot::write(&snapshot_path(&self.dir, shard), slots)
                })?;
            }

            drop(held);
            let mut index = lock_write(&self.index);
            for record in &done {
                apply_index(&mut index, record)?;
            }
        }

        Ok(())
    }

    /// Compacts the layout when its logs have grown past what replaying them costs.
    ///
    /// A log is compacted when the logs together hold more than 1 MiB and more than the snapshots
    /// beside them: what an open replays is the log, and what it reads whole is the snapshots, so
    /// folding a short log costs more than the replay it saves. The check is what a write makes
    /// once, on its first successful write through this layout handle, and what a caller that
    /// opens a layout it is about to change asks before it does. Reading never checks.
    ///
    /// A failure is left to the next attempt rather than reported: the change that led here is
    /// already written, and a compaction is maintenance the caller did not ask for. What a failed
    /// compaction costs is an open that replays what it could not fold.
    pub fn compact_if_stale(&self) {
        let sizes = self.sizes();
        let stale = sizes.logs > COMPACT_AT.max(sizes.snapshots.saturating_mul(LOG_PER_SNAPSHOT));

        if stale {
            // The layout is held for the whole of this by every shard's own lock, so a concurrent
            // action waiting on a shard waits for that shard's compaction and not for all sixteen
            // of them.
            let _ = self.compact();
        }
    }

    /// Binds `path` to `id`.
    ///
    /// A `Uuid` is at one path, so binding it somewhere else moves it rather than duplicating it:
    /// the path it was at stops naming it.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::AlreadyExists`] if `path` already names a `Uuid`, and whatever
    /// reading or writing the change fails with.
    pub fn create_path(&self, path: &LayoutPath, id: Uuid) -> Result<(), LayoutError> {
        self.refresh()?;
        if lock_read(&self.index).id_of.contains_key(path) {
            return Err(LayoutError::AlreadyExists);
        }

        self.change(&Record::CreatePath {
            id,
            path: path.as_str().to_owned(),
        })
    }

    /// Stops `path` naming whatever it names.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `path` names nothing, and whatever reading or writing
    /// the change fails with.
    pub fn remove_path(&self, path: &LayoutPath) -> Result<(), LayoutError> {
        self.refresh()?;
        let id = lock_read(&self.index)
            .id_of
            .get(path)
            .copied()
            .ok_or(LayoutError::NotFound)?;

        self.change(&Record::RemovePath {
            id,
            path: path.as_str().to_owned(),
        })
    }

    /// Moves the `Uuid` at `from` to `to`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `from` names nothing, [`LayoutError::AlreadyExists`] if
    /// `to` already names a `Uuid`, and whatever reading or writing the change fails with.
    pub fn move_path(&self, from: &LayoutPath, to: &LayoutPath) -> Result<(), LayoutError> {
        self.refresh()?;
        let id = {
            let index = lock_read(&self.index);
            let id = index
                .id_of
                .get(from)
                .copied()
                .ok_or(LayoutError::NotFound)?;
            if index.id_of.contains_key(to) {
                return Err(LayoutError::AlreadyExists);
            }
            drop(index);
            id
        };

        self.change(&Record::MovePath {
            id,
            from: from.as_str().to_owned(),
            to: to.as_str().to_owned(),
        })
    }

    /// Creates the entry `id` with `data`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::AlreadyExists`] if `id` already holds something, and whatever reading
    /// or writing the change fails with.
    pub fn create_entry(&self, id: Uuid, data: MutableData) -> Result<(), LayoutError> {
        self.refresh()?;
        if self.held_data(id).is_some() {
            return Err(LayoutError::AlreadyExists);
        }

        self.change(&Record::CreateEntry { id, data })
    }

    /// Changes the entry `id` to hold `data`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `id` holds nothing, and whatever reading or writing the
    /// change fails with.
    pub fn update_entry(&self, id: Uuid, data: MutableData) -> Result<(), LayoutError> {
        self.refresh()?;
        if self.held_data(id).is_none() {
            return Err(LayoutError::NotFound);
        }

        self.change(&Record::UpdateEntry { id, data })
    }

    /// Drops the entry `id`, and the path that named it.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `id` holds nothing, and whatever reading or writing the
    /// change fails with.
    pub fn remove_entry(&self, id: Uuid) -> Result<(), LayoutError> {
        self.refresh()?;
        if self.held_data(id).is_none() {
            return Err(LayoutError::NotFound);
        }

        self.change(&Record::RemoveEntry { id })
    }

    /// Empties the layout: every entry is dropped, and every path stops naming anything.
    ///
    /// It is what leaving a layout with nothing in it means, a place that is still there to be
    /// worked in rather than one that is gone. What it costs is a change per entry, since a log of
    /// changes takes something back one change at a time.
    ///
    /// # Errors
    ///
    /// Returns whatever reading or writing a change fails with.
    pub fn clear(&self) -> Result<(), LayoutError> {
        for (id, _) in self.entries() {
            self.remove_entry(id)?;
        }

        // A path that named no entry is not taken by dropping entries, nothing named it, so it
        // is cleared on its own, leaving nothing at all pointing at a place.
        for (path, _) in self.paths() {
            self.remove_path(&path)?;
        }

        Ok(())
    }

    /// Groups changes to this layout, so that many are written as few.
    ///
    /// A change on its own reads what others have written and flushes a write to the shard it
    /// names, and a run that records many files pays that for each of them. A batch reads what
    /// others wrote once and flushes one write per shard its changes fall in, and checks each
    /// change against the layout and against the changes made in the same batch before it, so
    /// the failures are the ones the single-change calls give, and a create is one record rather
    /// than two.
    ///
    /// Nothing is written until [`Batch::commit`], and the batch is not a transaction: what each
    /// shard is written is written whole and flushed there, so a batch that fails partway leaves
    /// the shards it already wrote in place.
    #[must_use]
    pub fn batch(&self) -> Batch<'_> {
        Batch {
            layout: self,
            records: Vec::new(),
            data: HashMap::new(),
            index: derived_index(&self.shards),
        }
    }

    /// The `Uuid` `path` names, if it names one.
    #[must_use]
    pub fn id_of(&self, path: &LayoutPath) -> Option<Uuid> {
        lock_read(&self.index).id_of.get(path).copied()
    }

    /// The path `id` is at, if it is at one.
    #[must_use]
    pub fn path_of(&self, id: Uuid) -> Option<LayoutPath> {
        lock_read(&self.index).path_of.get(&id).cloned()
    }

    /// What `id` holds, if it holds anything.
    #[must_use]
    pub fn entry(&self, id: Uuid) -> Option<MutableData> {
        self.held_data(id)
    }

    /// What the `Uuid` `path` names holds, if `path` names one that holds anything.
    #[must_use]
    pub fn data_of(&self, path: &LayoutPath) -> Option<MutableData> {
        self.entry(self.id_of(path)?)
    }

    /// Every path, with the `Uuid` it names, in no particular order.
    #[must_use]
    pub fn paths(&self) -> Vec<(LayoutPath, Uuid)> {
        let mut all = Vec::new();
        for shard in &self.shards {
            for (id, slot) in &lock_read(shard).slots {
                if let Some(path) = &slot.path {
                    all.push((path.clone(), *id));
                }
            }
        }

        all
    }

    /// Every entry, with what it holds, in no particular order.
    #[must_use]
    pub fn entries(&self) -> Vec<(Uuid, MutableData)> {
        let mut all = Vec::new();
        self.for_each_entry(|id, data| all.push((id, data.clone())));

        all
    }

    /// Calls `visit` for every entry with what it holds, one shard at a time, without copying it.
    ///
    /// It is what a caller that reads every entry to build something of its own wants: a listing
    /// that has no use for a copy of what each entry holds, or a check that only needs the `Uuid`s.
    /// Each shard is held only while its own entries are visited, so one shard's lock is not kept
    /// across another shard's read.
    pub fn for_each_entry(&self, mut visit: impl FnMut(Uuid, &MutableData)) {
        for shard in &self.shards {
            for (id, slot) in &lock_read(shard).slots {
                if let Some(data) = &slot.data {
                    visit(*id, data);
                }
            }
        }
    }

    /// Calls `visit` for every entry with the path it is at and what it holds, one shard at a time.
    ///
    /// The path is read from the same slot as the data, rather than looked up again by `Uuid`, so
    /// a caller building a listing pays one shard lock per shard rather than one index lock per
    /// entry. An entry at no path is visited with `None`.
    pub fn entries_with_paths(
        &self,
        mut visit: impl FnMut(Uuid, &MutableData, Option<&LayoutPath>),
    ) {
        for shard in &self.shards {
            for (id, slot) in &lock_read(shard).slots {
                if let Some(data) = &slot.data {
                    visit(*id, data, slot.path.as_ref());
                }
            }
        }
    }

    /// What is half-made: entries no path names, and paths that name no entry.
    #[must_use]
    pub fn orphans(&self) -> Orphans {
        let mut without_path = Vec::new();
        let mut without_entry = Vec::new();
        for shard in &self.shards {
            for (id, slot) in &lock_read(shard).slots {
                match (&slot.path, &slot.data) {
                    (None, Some(_)) => without_path.push(*id),
                    (Some(path), None) => without_entry.push(path.clone()),
                    _ => {}
                }
            }
        }

        Orphans {
            without_path,
            without_entry,
        }
    }

    /// What `id` holds, read from the shard it belongs to.
    fn held_data(&self, id: Uuid) -> Option<MutableData> {
        lock_read(&self.shards[shard_of(id)])
            .slots
            .get(&id)
            .and_then(|slot| slot.data.clone())
    }

    /// Appends `record` to the log of the shard its `Uuid` belongs to, and applies it.
    ///
    /// The append is what makes the change durable; applying it is what makes it visible here. A
    /// change another process appended is not this call's to apply, [`refresh`](Self::refresh) is.
    fn change(&self, record: &Record) -> Result<(), LayoutError> {
        self.append_to_shard(shard_of(record.id()), &record.encode())?;
        self.apply(record)?;
        self.after_write();

        Ok(())
    }

    /// Appends `bytes` to `shard`'s log, opening that log first when the shard was empty at open.
    ///
    /// A shard with nothing written down holds no log handle until its first write, which is what
    /// keeps opening a layout from making sixteen logs; the write is where the handle and the file
    /// come into being.
    fn append_to_shard(&self, shard: usize, bytes: &[u8]) -> Result<(), LayoutError> {
        let mut held = lock_write(&self.shards[shard]);
        if held.log.is_none() {
            held.log = Some(ShardLog::open(&log_path(&self.dir, shard))?);
        }
        // UNWRAP: the log above was just opened when it was not there.
        held.log
            .as_mut()
            .expect("the shard's log is open")
            .append(bytes)?;
        drop(held);

        Ok(())
    }

    /// Checks the logs once, on the first successful write this handle makes.
    ///
    /// The check is one-shot so a run that records many changes pays for one look at the directory
    /// rather than one per change; the next command opens the layout again and checks again. It is
    /// only a write path: opening and reading never compact, so a reader leaves the files as it
    /// found them.
    fn after_write(&self) {
        if self.post_write_checked.swap(true, Ordering::AcqRel) {
            return;
        }

        self.compact_if_stale();
    }

    /// Makes `record` true in memory.
    ///
    /// Every kind of change is idempotent, so a record read back a second time, which happens when
    /// a change this process wrote is met again on the next [`refresh`](Self::refresh), does
    /// nothing the second time.
    fn apply(&self, record: &Record) -> Result<(), LayoutError> {
        {
            let mut held = lock_write(&self.shards[shard_of(record.id())]);
            apply_slot(&mut held.slots, record)?;
        }

        let mut index = lock_write(&self.index);
        apply_index(&mut index, record)?;

        Ok(())
    }
}

/// A group of changes to a [`Layout`], written together by [`Batch::commit`].
///
/// Each change is checked as it is made, against the layout and against the changes already in the
/// batch, so what it refuses is what the single-change calls on [`Layout`] refuse. What the batch
/// keeps for that is what it has changed (the entries it has set, and the bindings it has made)
/// on top of what the layout holds.
pub struct Batch<'a> {
    /// The layout being changed.
    layout: &'a Layout,

    /// The changes made so far, in the order they were made.
    records: Vec<Record>,

    /// What each `Uuid` the batch has touched holds, as the batch leaves it. A `Uuid` not here holds
    /// what the layout holds; one mapped to nothing is one the batch has removed, which is not the
    /// same as one the layout never had.
    data: HashMap<Uuid, Option<MutableData>>,

    /// Which path names which `Uuid` as the batch leaves it.
    index: Index,
}

impl Batch<'_> {
    /// Creates `id` with `data` at `path`, as one change.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::AlreadyExists`] if `id` holds something or `path` already names a
    /// `Uuid`, as the layout stands and as the batch has left it.
    pub fn create_file(
        &mut self,
        id: Uuid,
        data: MutableData,
        path: &LayoutPath,
    ) -> Result<(), LayoutError> {
        if self.holds(id) || self.names(path) {
            return Err(LayoutError::AlreadyExists);
        }

        self.push(Record::Create {
            id,
            path: path.as_str().to_owned(),
            data,
        })
    }

    /// Creates the entry `id` with `data`, with no path to name it yet.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::AlreadyExists`] if `id` already holds something.
    pub fn create_entry(&mut self, id: Uuid, data: MutableData) -> Result<(), LayoutError> {
        if self.holds(id) {
            return Err(LayoutError::AlreadyExists);
        }

        self.push(Record::CreateEntry { id, data })
    }

    /// Binds `path` to `id`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::AlreadyExists`] if `path` already names a `Uuid`.
    pub fn create_path(&mut self, path: &LayoutPath, id: Uuid) -> Result<(), LayoutError> {
        if self.names(path) {
            return Err(LayoutError::AlreadyExists);
        }

        self.push(Record::CreatePath {
            id,
            path: path.as_str().to_owned(),
        })
    }

    /// Changes the entry `id` to hold `data`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `id` holds nothing.
    pub fn update_entry(&mut self, id: Uuid, data: MutableData) -> Result<(), LayoutError> {
        if !self.holds(id) {
            return Err(LayoutError::NotFound);
        }

        self.push(Record::UpdateEntry { id, data })
    }

    /// Removes `id`, and the path that names it.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `id` holds nothing as the batch leaves it, which
    /// includes one the batch has already removed.
    pub fn remove_entry(&mut self, id: Uuid) -> Result<(), LayoutError> {
        if !self.holds(id) {
            return Err(LayoutError::NotFound);
        }

        self.push(Record::RemoveEntry { id })
    }

    /// Removes the path, leaving the entry, in this batch.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `path` names nothing.
    pub fn remove_path(&mut self, path: &LayoutPath) -> Result<(), LayoutError> {
        let Some(id) = self.index.id_of.get(path).copied() else {
            return Err(LayoutError::NotFound);
        };

        self.push(Record::RemovePath {
            id,
            path: path.as_str().to_owned(),
        })
    }

    /// Moves the `Uuid` at `from` to `to`.
    ///
    /// # Errors
    ///
    /// Returns [`LayoutError::NotFound`] if `from` names nothing, and
    /// [`LayoutError::AlreadyExists`] if `to` already names a `Uuid`.
    pub fn move_path(&mut self, from: &LayoutPath, to: &LayoutPath) -> Result<(), LayoutError> {
        let Some(id) = self.index.id_of.get(from).copied() else {
            return Err(LayoutError::NotFound);
        };
        if self.names(to) {
            return Err(LayoutError::AlreadyExists);
        }

        self.push(Record::MovePath {
            id,
            from: from.as_str().to_owned(),
            to: to.as_str().to_owned(),
        })
    }

    /// What `id` holds as the batch leaves it: what the batch has set, or what the layout holds.
    #[must_use]
    pub fn entry(&self, id: Uuid) -> Option<MutableData> {
        self.data
            .get(&id)
            .map_or_else(|| self.layout.entry(id), Clone::clone)
    }

    /// Whether `id` holds data as the batch leaves it.
    fn holds(&self, id: Uuid) -> bool {
        self.data
            .get(&id)
            .map_or_else(|| self.layout.entry(id).is_some(), Option::is_some)
    }

    /// Whether `path` names a `Uuid` as the batch leaves it.
    #[must_use]
    pub fn names(&self, path: &LayoutPath) -> bool {
        self.index.id_of.contains_key(path)
    }

    /// The `Uuid` `path` names as the batch leaves it, if it names one.
    #[must_use]
    pub fn id_of(&self, path: &LayoutPath) -> Option<Uuid> {
        self.index.id_of.get(path).copied()
    }

    /// Adds `record` to the batch, and makes it true of what the checks read.
    fn push(&mut self, record: Record) -> Result<(), LayoutError> {
        update_data(&mut self.data, &record);
        apply_index(&mut self.index, &record)?;
        self.records.push(record);

        Ok(())
    }

    /// Writes every change down: one read of what others wrote, one flushed write per shard.
    ///
    /// The first successful commit of a layout handle checks whether the logs have grown past what
    /// replaying them costs and compacts them, as the first single change does.
    ///
    /// # Errors
    ///
    /// Returns whatever reading what others wrote, or writing a shard, fails with.
    pub fn commit(self) -> Result<(), LayoutError> {
        if self.records.is_empty() {
            return Ok(());
        }

        let layout = self.layout;
        layout.refresh()?;

        let mut by_shard: Vec<Vec<Record>> = (0..SHARD_COUNT).map(|_| Vec::new()).collect();
        for record in self.records {
            by_shard[shard_of(record.id())].push(record);
        }

        for (shard, records) in by_shard.into_iter().enumerate() {
            if records.is_empty() {
                continue;
            }

            // The records fall in one shard, so they are written by one append, one write and one
            // flush, rather than one each.
            let mut bytes = Vec::new();
            for record in &records {
                bytes.extend_from_slice(&record.encode());
            }
            layout.append_to_shard(shard, &bytes)?;

            for record in &records {
                layout.apply(record)?;
            }
        }

        layout.after_write();

        Ok(())
    }
}

/// Makes what the batch has set true of `data`, which is what a change to an entry does.
fn update_data(data: &mut HashMap<Uuid, Option<MutableData>>, record: &Record) {
    match record {
        Record::CreateEntry { id, data: held }
        | Record::UpdateEntry { id, data: held }
        | Record::Create { id, data: held, .. } => {
            data.insert(*id, Some(held.clone()));
        }
        Record::RemoveEntry { id } => {
            data.insert(*id, None);
        }
        Record::CreatePath { .. } | Record::RemovePath { .. } | Record::MovePath { .. } => {}
    }
}

/// Applies every record `bytes` holds from its front, up to one that is not all there.
///
/// Stops where a record that is not whole begins rather than failing, since that is what a write a
/// crash cut short leaves, and returns how many bytes it read so the caller can count them consumed.
fn replay(
    bytes: &[u8],
    slots: &mut HashMap<Uuid, Slot>,
    done: &mut Vec<Record>,
) -> Result<usize, LayoutError> {
    let mut at = 0_usize;
    while at < bytes.len() {
        match Record::decode(&bytes[at..])? {
            Some((record, used)) => {
                apply_slot(slots, &record)?;
                done.push(record);
                at += used;
            }
            None => break,
        }
    }

    Ok(at)
}

/// Makes the slot part of `record` true.
fn apply_slot(slots: &mut HashMap<Uuid, Slot>, record: &Record) -> Result<(), LayoutError> {
    match record {
        Record::CreatePath { id, path } => {
            slots.entry(*id).or_default().path = Some(LayoutPath::from_stored(path)?);
        }
        Record::RemovePath { id, .. } => {
            if let Some(slot) = slots.get_mut(id) {
                slot.path = None;
                if slot.is_empty() {
                    slots.remove(id);
                }
            }
        }
        Record::MovePath { id, to, .. } => {
            slots.entry(*id).or_default().path = Some(LayoutPath::from_stored(to)?);
        }
        Record::CreateEntry { id, data } | Record::UpdateEntry { id, data } => {
            slots.entry(*id).or_default().data = Some(data.clone());
        }
        Record::Create { id, path, data } => {
            let slot = slots.entry(*id).or_default();
            slot.path = Some(LayoutPath::from_stored(path)?);
            slot.data = Some(data.clone());
        }
        Record::RemoveEntry { id } => {
            slots.remove(id);
        }
    }

    Ok(())
}

/// Makes the index part of `record` true.
fn apply_index(index: &mut Index, record: &Record) -> Result<(), LayoutError> {
    match record {
        Record::CreatePath { id, path } | Record::Create { id, path, .. } => {
            index.bind(LayoutPath::from_stored(path)?, *id);
        }
        Record::RemovePath { id, path } => index.unbind(&LayoutPath::from_stored(path)?, *id),
        Record::MovePath { id, from, to } => {
            index.rename(
                *id,
                &LayoutPath::from_stored(from)?,
                &LayoutPath::from_stored(to)?,
            );
        }
        Record::RemoveEntry { id } => index.forget(*id),
        Record::CreateEntry { .. } | Record::UpdateEntry { .. } => {}
    }

    Ok(())
}

/// The index the shards already describe, built by reading them.
fn derived_index(shards: &[RwLock<Shard>]) -> Index {
    let mut index = Index::default();
    for shard in shards {
        for (id, slot) in &lock_read(shard).slots {
            if let Some(path) = &slot.path {
                index.bind(path.clone(), *id);
            }
        }
    }

    index
}

impl Index {
    /// Makes `path` name `id`, and `id` be at `path`.
    fn bind(&mut self, path: LayoutPath, id: Uuid) {
        if let Some(previous) = self.path_of.insert(id, path.clone())
            && previous != path
        {
            self.id_of.remove(&previous);
        }
        self.id_of.insert(path, id);
    }

    /// Makes `path` stop naming `id`, when it is `id` it names.
    fn unbind(&mut self, path: &LayoutPath, id: Uuid) {
        self.id_of.remove(path);
        if self.path_of.get(&id) == Some(path) {
            self.path_of.remove(&id);
        }
    }

    /// Makes `id` be at `to` rather than at `from`.
    fn rename(&mut self, id: Uuid, from: &LayoutPath, to: &LayoutPath) {
        self.id_of.remove(from);
        if let Some(previous) = self.path_of.insert(id, to.clone())
            && previous != *to
        {
            self.id_of.remove(&previous);
        }
        self.id_of.insert(to.clone(), id);
    }

    /// Makes `id` be at no path.
    fn forget(&mut self, id: Uuid) {
        if let Some(path) = self.path_of.remove(&id) {
            self.id_of.remove(&path);
        }
    }
}

/// The shard a `Uuid`'s changes belong to.
fn shard_of(id: Uuid) -> usize {
    usize::from(id.as_bytes()[0]) % SHARD_COUNT
}

/// What a shard's snapshot is called.
fn snapshot_name(shard: usize) -> String {
    format!("{SNAPSHOT_PREFIX}{shard}{SNAPSHOT_SUFFIX}")
}

/// What a shard's log is called.
fn log_name(shard: usize) -> String {
    format!("{LOG_PREFIX}{shard}{LOG_SUFFIX}")
}

/// Where a shard's snapshot is kept.
fn snapshot_path(dir: &Path, shard: usize) -> PathBuf {
    dir.join(snapshot_name(shard))
}

/// Where a shard's log is kept.
fn log_path(dir: &Path, shard: usize) -> PathBuf {
    dir.join(log_name(shard))
}

/// Whether the snapshot of `shard` is there and how many bytes its log holds, or `None` when the
/// log is not there.
///
/// This is what tells an empty shard from one with something to read: a shard with no snapshot and
/// no log bytes has nothing to decode or replay, so opening it costs no file handles.
fn shard_files(dir: &Path, shard: usize) -> io::Result<(bool, Option<u64>)> {
    let snapshot_there = snapshot_path(dir, shard).try_exists()?;
    let log_length = match std::fs::metadata(log_path(dir, shard)) {
        Ok(meta) => Some(meta.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };

    Ok((snapshot_there, log_length))
}

/// How many bytes the file at `path` holds, or none when it is not there.
fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

/// Takes a read lock, recovering from a holder that panicked.
fn lock_read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Takes a write lock, recovering from a holder that panicked.
fn lock_write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use uuid::Uuid;

    use super::{COMPACT_AT, Layout, SHARD_COUNT, log_path, shard_of};
    use crate::data::MutableData;
    use crate::error::LayoutError;
    use crate::path::LayoutPath;

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-layout-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// A path, from text a test can read.
    fn path(text: &str) -> LayoutPath {
        LayoutPath::new(text).unwrap()
    }

    /// Data an entry is made with.
    fn data(seed: u8) -> MutableData {
        MutableData::new(Some("alice".to_owned()), [seed; 32], "first".to_owned())
    }

    /// The seed a `Uuid` is written down with, so a test can say what an entry should hold.
    fn seed_of(id: Uuid) -> u8 {
        u8::try_from(id.as_u128() % 256).unwrap_or_default()
    }

    /// A layout whose log is past the compaction threshold, left uncompacted.
    ///
    /// The first write consumes the one-shot threshold check before the log has grown, so the
    /// large write after it is not checked and leaves a long log for a later open to meet.
    fn layout_with_long_log(dir: &Path) -> (Layout, Uuid) {
        let layout = Layout::open(dir).unwrap();
        let id = Uuid::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f11);
        let big = "x".repeat(usize::try_from(COMPACT_AT).unwrap_or_default() + 1);

        layout.create_entry(id, data(seed_of(id))).unwrap();
        layout
            .update_entry(id, MutableData::new(Some("alice".to_owned()), [1; 32], big))
            .unwrap();

        (layout, id)
    }

    #[test]
    fn a_path_and_an_entry_are_bound_and_read_back() {
        let layout = Layout::open(scratch("bind")).unwrap();
        let id = Uuid::from_u128(1);

        layout.create_entry(id, data(1)).unwrap();
        layout.create_path(&path("a/b.txt"), id).unwrap();

        assert_eq!(layout.id_of(&path("a/b.txt")), Some(id));
        assert_eq!(layout.path_of(id), Some(path("a/b.txt")));
        assert_eq!(layout.data_of(&path("a/b.txt")), Some(data(1)));
    }

    #[test]
    fn a_change_survives_being_read_back_by_another_open() {
        let dir = scratch("reopen");
        let id = Uuid::from_u128(2);

        {
            let layout = Layout::open(&dir).unwrap();
            layout.create_entry(id, data(2)).unwrap();
            layout.create_path(&path("a.txt"), id).unwrap();
            layout.move_path(&path("a.txt"), &path("b.txt")).unwrap();
        }

        let layout = Layout::open(&dir).unwrap();
        assert!(layout.id_of(&path("a.txt")).is_none());
        assert_eq!(layout.id_of(&path("b.txt")), Some(id));
        assert_eq!(layout.entry(id), Some(data(2)));
    }

    #[test]
    fn a_create_where_something_already_is_is_refused() {
        let layout = Layout::open(scratch("exists")).unwrap();
        let id = Uuid::from_u128(3);

        layout.create_path(&path("a.txt"), id).unwrap();
        assert!(matches!(
            layout.create_path(&path("a.txt"), Uuid::from_u128(4)),
            Err(LayoutError::AlreadyExists)
        ));

        // A `Uuid` is at one path, so binding it somewhere else moves it rather than duplicating.
        layout.create_path(&path("b.txt"), id).unwrap();
        assert!(layout.id_of(&path("a.txt")).is_none());
        assert_eq!(layout.id_of(&path("b.txt")), Some(id));
    }

    #[test]
    fn a_change_to_something_that_is_not_there_is_refused() {
        let layout = Layout::open(scratch("missing")).unwrap();

        assert!(matches!(
            layout.remove_path(&path("none.txt")),
            Err(LayoutError::NotFound)
        ));
        assert!(matches!(
            layout.move_path(&path("none.txt"), &path("other.txt")),
            Err(LayoutError::NotFound)
        ));
        assert!(matches!(
            layout.update_entry(Uuid::from_u128(9), data(9)),
            Err(LayoutError::NotFound)
        ));
        assert!(matches!(
            layout.remove_entry(Uuid::from_u128(9)),
            Err(LayoutError::NotFound)
        ));
    }

    #[test]
    fn an_empty_directory_is_not_a_layout_when_it_is_opened_for_reading() {
        let dir = scratch("empty");
        std::fs::create_dir_all(&dir).unwrap();

        // An open that made the logs would let this pass for a fetched copy, and a reading command would answer "the
        // layout holds nothing" where the truth is that nothing was fetched.
        let error = Layout::open_existing(&dir).err().unwrap();

        assert!(error.is_not_found(), "`{error}` is not `not found`");
    }

    #[test]
    fn opening_for_reading_makes_nothing() {
        let dir = scratch("not-made");

        let error = Layout::open_existing(&dir).err().unwrap();

        assert!(error.is_not_found(), "`{error}` is not `not found`");
        assert!(
            !dir.exists(),
            "the open made the directory it was asked to read"
        );
    }

    #[test]
    fn an_empty_layout_written_down_opens_for_reading_as_it_is() {
        let dir = scratch("empty-existing");
        {
            let layout = Layout::open(&dir).unwrap();
            // A layout with nothing written to it states its version and nothing else: the shard
            // logs are made by writes, not by the open that makes the layout.
            assert_eq!(layout.sizes().logs, 0);
            assert_eq!(layout.sizes().snapshots, 0);
        }

        let layout = Layout::open_existing(&dir).unwrap();

        assert_eq!(layout.entries(), Vec::new());
        assert_eq!(layout.paths(), Vec::new());
        assert!(
            (0..SHARD_COUNT).all(|shard| !log_path(&dir, shard).exists()),
            "reading an empty layout made a shard log"
        );
    }

    #[test]
    fn a_single_entry_layout_opens_for_reading_as_it_is() {
        let dir = scratch("read-only");
        let id = Uuid::from_u128(8);

        {
            let layout = Layout::open(&dir).unwrap();
            layout.create_entry(id, data(8)).unwrap();
            layout.create_path(&path("a.txt"), id).unwrap();
        }

        let layout = Layout::open_existing(&dir).unwrap();

        assert_eq!(layout.entries(), vec![(id, data(8))]);
        assert_eq!(layout.paths(), vec![(path("a.txt"), id)]);
        assert_eq!(layout.id_of(&path("a.txt")), Some(id));
        assert_eq!(layout.entry(id), Some(data(8)));
    }

    #[test]
    fn a_shard_left_unopened_is_written_when_it_is_first_changed() {
        let dir = scratch("lazy-write");
        let id = Uuid::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
        let shard = shard_of(id);

        let writer = Layout::open(&dir).unwrap();
        let reader = Layout::open_existing(&dir).unwrap();

        assert_eq!(writer.sizes().logs, 0);
        assert!(
            (0..SHARD_COUNT).all(|each| !log_path(&dir, each).exists()),
            "opening an empty layout made a shard log"
        );

        writer.create_entry(id, data(seed_of(id))).unwrap();
        writer.create_path(&path("lazy.txt"), id).unwrap();

        // Only the shard written to has a log; the other fifteen stay unopened and absent.
        let written: Vec<usize> = (0..SHARD_COUNT)
            .filter(|&each| log_path(&dir, each).exists())
            .collect();
        assert_eq!(
            written,
            vec![shard],
            "a write opened more than the shard it wrote to"
        );

        // The reader opened before the write meets it on refresh, which opens that shard on demand.
        assert!(
            reader.entry(id).is_none(),
            "a reader saw a write before refreshing"
        );
        reader.refresh().unwrap();
        assert_eq!(reader.entry(id), Some(data(seed_of(id))));
        assert_eq!(reader.path_of(id), Some(path("lazy.txt")));
        assert_eq!(reader.id_of(&path("lazy.txt")), Some(id));

        // And a fresh open sees the same, with no other shard having gained a log.
        let reopened = Layout::open_existing(&dir).unwrap();
        assert_eq!(reopened.entry(id), Some(data(seed_of(id))));
        assert_eq!(reopened.id_of(&path("lazy.txt")), Some(id));
        let still: Vec<usize> = (0..SHARD_COUNT)
            .filter(|&each| log_path(&dir, each).exists())
            .collect();
        assert_eq!(
            still,
            vec![shard],
            "reading the layout made another shard's log"
        );
    }

    #[test]
    fn a_reader_that_opened_an_empty_layout_sees_a_shard_compacted_by_another() {
        let dir = scratch("lazy-compacted");
        let id = Uuid::from_u128(0x1112_1314_1516_1718_191a_1b1c_1d1e_1f20);

        let reader = Layout::open(&dir).unwrap();
        let writer = Layout::open(&dir).unwrap();
        writer.create_entry(id, data(seed_of(id))).unwrap();
        writer.create_path(&path("compacted.txt"), id).unwrap();
        writer.compact().unwrap();

        assert_eq!(writer.sizes().logs, 0);
        assert!(writer.sizes().snapshots > 0, "the writer wrote no snapshot");

        // The shard the reader never opened now holds only a snapshot, so its memory and its index
        // both have to come from the snapshot rather than from records the reader saw written.
        reader.refresh().unwrap();
        assert_eq!(reader.entry(id), Some(data(seed_of(id))));
        assert_eq!(reader.id_of(&path("compacted.txt")), Some(id));
        assert_eq!(reader.path_of(id), Some(path("compacted.txt")));
    }

    #[test]
    fn a_compaction_reaches_shards_left_unopened_by_its_handle() {
        let dir = scratch("lazy-compact-open");
        let id = Uuid::from_u128(0x2122_2324_2526_2728_292a_2b2c_2d2e_2f30);

        // A compactor that opened the layout before anything was written has every shard empty.
        let compactor = Layout::open(&dir).unwrap();
        let writer = Layout::open(&dir).unwrap();
        writer.create_entry(id, data(seed_of(id))).unwrap();
        writer.create_path(&path("compactor.txt"), id).unwrap();

        // Compacting folds the shard the writer created even though this handle never opened it.
        compactor.compact().unwrap();

        assert_eq!(compactor.sizes().logs, 0);
        assert!(compactor.sizes().snapshots > 0, "no snapshot was written");
        assert_eq!(compactor.entry(id), Some(data(seed_of(id))));
        assert_eq!(compactor.id_of(&path("compactor.txt")), Some(id));
    }

    #[test]
    fn changing_an_entry_changes_what_is_held_for_it() {
        let layout = Layout::open(scratch("update")).unwrap();
        let id = Uuid::from_u128(5);

        layout.create_entry(id, data(5)).unwrap();
        layout.update_entry(id, data(6)).unwrap();

        assert_eq!(layout.entry(id), Some(data(6)));
    }

    #[test]
    fn removing_an_entry_takes_the_path_that_named_it_with_it() {
        let layout = Layout::open(scratch("remove")).unwrap();
        let id = Uuid::from_u128(7);

        layout.create_entry(id, data(7)).unwrap();
        layout.create_path(&path("a.txt"), id).unwrap();
        layout.remove_entry(id).unwrap();

        assert!(layout.entry(id).is_none());
        assert!(layout.id_of(&path("a.txt")).is_none());
    }

    #[test]
    fn a_half_made_create_is_reported_rather_than_refused() {
        let layout = Layout::open(scratch("orphans")).unwrap();
        let kept = Uuid::from_u128(11);
        let alone = Uuid::from_u128(12);

        layout.create_entry(kept, data(11)).unwrap();
        layout.create_path(&path("a.txt"), kept).unwrap();
        // An entry no path names, and a path naming no entry: both are between the two changes.
        layout.create_entry(alone, data(12)).unwrap();
        layout
            .create_path(&path("b.txt"), Uuid::from_u128(13))
            .unwrap();

        let orphans = layout.orphans();
        assert_eq!(orphans.without_path, vec![alone]);
        assert_eq!(orphans.without_entry, vec![path("b.txt")]);
    }

    #[test]
    fn a_compaction_while_writing_keeps_every_change() {
        use std::sync::Arc;
        use std::thread;

        let dir = scratch("concurrent");
        let layout = Arc::new(Layout::open(&dir).unwrap());
        let ids: Vec<Uuid> = (0..128).map(|n| Uuid::from_u128(n + 1000)).collect();

        // One thread keeps writing while another keeps compacting; what the writers say must all be
        // there at the end, whichever shard each change went to.
        let compacting = {
            let layout = Arc::clone(&layout);
            thread::spawn(move || {
                for _ in 0..8 {
                    layout.compact().unwrap();
                }
            })
        };

        let writing = {
            let layout = Arc::clone(&layout);
            let ids = ids.clone();
            thread::spawn(move || {
                for id in ids {
                    layout.create_entry(id, data(seed_of(id))).unwrap();
                    let path = path(&format!("file-{}", id.as_u128()));
                    layout.create_path(&path, id).unwrap();
                }
            })
        };

        writing.join().unwrap();
        compacting.join().unwrap();

        for id in &ids {
            assert_eq!(layout.entry(*id), Some(data(seed_of(*id))), "{id}");
        }

        // And it is all still there after a compaction and a fresh open.
        layout.compact().unwrap();
        let reopened = Layout::open(&dir).unwrap();
        for id in &ids {
            assert_eq!(reopened.entry(*id), Some(data(seed_of(*id))), "{id}");
        }
    }

    #[test]
    fn a_reader_caught_by_another_compaction_starts_again() {
        let dir = scratch("aged");

        // Two handles on one layout, as two processes have: one reads while the other writes and
        // compacts, so the place the reader had read up to is in a log the other one emptied.
        let reader = Layout::open(&dir).unwrap();
        let writer = Layout::open(&dir).unwrap();
        reader.refresh().unwrap();

        let made: Vec<Uuid> = (0..8_u128).map(|n| Uuid::from_u128(500 + n)).collect();
        for id in &made {
            writer.create_entry(*id, data(seed_of(*id))).unwrap();
            writer
                .create_path(&path(&format!("f-{}", id.as_u128())), *id)
                .unwrap();
        }
        reader.refresh().unwrap();
        for id in &made {
            assert_eq!(reader.entry(*id), Some(data(seed_of(*id))), "{id}");
        }

        // The other handle writes it all down and empties the log, so the place the reader had read
        // up to counts bytes of a log that is no longer there.
        writer.compact().unwrap();

        let later = Uuid::from_u128(900);
        writer.create_entry(later, data(seed_of(later))).unwrap();
        writer.create_path(&path("later"), later).unwrap();

        // What was written after the compaction is read, though the reader had read far past it,
        // and what it had read before is still held.
        reader.refresh().unwrap();
        assert_eq!(reader.entry(later), Some(data(seed_of(later))));
        for id in &made {
            assert_eq!(reader.entry(*id), Some(data(seed_of(*id))), "{id}");
        }
    }

    #[test]
    fn a_compacted_layout_reads_back_whole() {
        let dir = scratch("compact");
        let bound = Uuid::from_u128(21);
        let alone = Uuid::from_u128(22);

        {
            let layout = Layout::open(&dir).unwrap();
            layout.create_entry(bound, data(21)).unwrap();
            layout.create_path(&path("a.txt"), bound).unwrap();
            layout.create_entry(alone, data(22)).unwrap();
            layout.compact().unwrap();

            // What is written after the snapshot is still read back with it.
            layout.move_path(&path("a.txt"), &path("b.txt")).unwrap();
        }

        let layout = Layout::open(&dir).unwrap();
        assert!(layout.id_of(&path("a.txt")).is_none());
        assert_eq!(layout.id_of(&path("b.txt")), Some(bound));
        assert_eq!(layout.entry(bound), Some(data(21)));
        assert_eq!(layout.entry(alone), Some(data(22)));
        assert_eq!(layout.orphans().without_path, vec![alone]);
    }

    #[test]
    fn a_compaction_empties_the_logs_it_folded_and_leaves_the_empty_ones_alone() {
        let dir = scratch("sizes");
        let id = Uuid::from_u128(31);

        let layout = Layout::open(&dir).unwrap();
        layout.create_entry(id, data(31)).unwrap();

        // One shard was appended to, so one shard is what a compaction has to write down.
        let before = layout.sizes();
        assert!(before.logs > 0, "the change was written nowhere");

        layout.compact().unwrap();
        let after = layout.sizes();
        assert_eq!(after.logs, 0, "a log the compaction folded is still there");
        assert!(after.snapshots > 0, "nothing was written down");

        // A shard whose log is empty has nothing to fold, and asking again changes nothing.
        layout.compact().unwrap();
        assert_eq!(layout.sizes(), after);
    }

    #[test]
    fn the_first_write_past_the_log_threshold_compacts_the_layout() {
        let dir = scratch("first-write-compact");
        let id = Uuid::from_u128(60);
        let big = "x".repeat(usize::try_from(COMPACT_AT).unwrap_or_default() + 1);
        let layout = Layout::open(&dir).unwrap();

        layout
            .create_entry(id, MutableData::new(Some("alice".to_owned()), [9; 32], big))
            .unwrap();

        let after = layout.sizes();
        assert_eq!(
            after.logs, 0,
            "the first write past the threshold left its log unfolded"
        );
        assert!(after.snapshots > 0, "no snapshot was written");
        assert_eq!(layout.entry(id).map(|held| held.version()), Some([9; 32]));

        let reopened = Layout::open_existing(&dir).unwrap();
        assert_eq!(reopened.entry(id).map(|held| held.version()), Some([9; 32]));
    }

    #[test]
    fn the_first_batch_commit_past_the_log_threshold_compacts_the_layout() {
        let dir = scratch("first-commit-compact");
        let id = Uuid::from_u128(61);
        let big = "x".repeat(usize::try_from(COMPACT_AT).unwrap_or_default() + 1);
        let layout = Layout::open(&dir).unwrap();

        let mut batch = layout.batch();
        batch
            .create_entry(
                id,
                MutableData::new(Some("alice".to_owned()), [10; 32], big),
            )
            .unwrap();
        batch.commit().unwrap();

        let after = layout.sizes();
        assert_eq!(
            after.logs, 0,
            "the first commit past the threshold left its log unfolded"
        );
        assert!(after.snapshots > 0, "no snapshot was written");
        assert_eq!(layout.entry(id).map(|held| held.version()), Some([10; 32]));
    }

    #[test]
    fn a_layout_opened_with_a_long_log_compacts_on_its_first_write() {
        let dir = scratch("long-log-first-write");
        let (writer, id) = layout_with_long_log(&dir);
        let before = writer.sizes();
        assert!(
            before.logs > COMPACT_AT,
            "the log was not past the threshold"
        );
        assert_eq!(before.snapshots, 0, "the long log was compacted early");
        drop(writer);

        let layout = Layout::open(&dir).unwrap();
        assert_eq!(
            layout.sizes(),
            before,
            "opening the layout compacted its log"
        );

        layout.update_entry(id, data(seed_of(id))).unwrap();

        let after = layout.sizes();
        assert_eq!(after.logs, 0, "the first write left the long log unfolded");
        assert!(after.snapshots > 0, "the first write compacted nothing");
        assert_eq!(layout.entry(id), Some(data(seed_of(id))));

        let reopened = Layout::open_existing(&dir).unwrap();
        assert_eq!(reopened.entry(id), Some(data(seed_of(id))));
        assert_eq!(reopened.sizes().logs, 0);
    }

    #[test]
    fn a_read_only_open_of_a_long_log_does_not_compact_it() {
        let dir = scratch("long-log-read");
        let (writer, id) = layout_with_long_log(&dir);
        let before = writer.sizes();
        assert!(
            before.logs > COMPACT_AT,
            "the log was not past the threshold"
        );
        assert_eq!(before.snapshots, 0, "the long log was compacted early");
        drop(writer);

        let reader = Layout::open_existing(&dir).unwrap();
        assert_eq!(
            reader.sizes(),
            before,
            "opening for reading compacted the log"
        );
        assert_eq!(reader.entry(id).map(|held| held.version()), Some([1; 32]));
        assert_eq!(reader.entries().len(), 1);
        reader.refresh().unwrap();
        assert_eq!(reader.sizes(), before, "reading compacted the log");
    }

    #[test]
    fn only_the_first_write_of_a_layout_checks_the_threshold() {
        let dir = scratch("one-shot-check");
        let (layout, id) = layout_with_long_log(&dir);
        let sizes = layout.sizes();

        assert!(sizes.logs > COMPACT_AT, "the log is not past the threshold");
        assert_eq!(
            sizes.snapshots, 0,
            "a later write checked the threshold a second time"
        );
        assert_eq!(layout.entry(id).map(|held| held.version()), Some([1; 32]));
    }

    #[test]
    fn streaming_every_entry_matches_the_whole_listing_and_its_paths() {
        let layout = Layout::open(scratch("iterate")).unwrap();
        let placed = Uuid::from_u128(71);
        let unplaced = Uuid::from_u128(72);

        layout.create_entry(placed, data(71)).unwrap();
        layout.create_path(&path("a/b.txt"), placed).unwrap();
        layout.create_entry(unplaced, data(72)).unwrap();

        let mut listed = layout.entries();
        listed.sort_by_key(|(id, _)| *id);

        let mut streamed = Vec::new();
        layout.for_each_entry(|id, data| streamed.push((id, data.clone())));
        streamed.sort_by_key(|(id, _)| *id);
        assert_eq!(streamed, listed);

        let mut with_paths = Vec::new();
        layout.entries_with_paths(|id, data, path| {
            with_paths.push((id, data.clone(), path.cloned()));
        });
        with_paths.sort_by_key(|(id, _, _)| *id);

        let expected: Vec<(Uuid, MutableData, Option<LayoutPath>)> = listed
            .into_iter()
            .map(|(id, data)| (id, data, layout.path_of(id)))
            .collect();
        assert_eq!(with_paths, expected);
        assert_eq!(layout.path_of(unplaced), None);
    }

    #[test]
    fn a_layout_written_out_whole_is_the_same_layout_every_time() {
        let dir = scratch("as-files");
        let id = Uuid::from_u128(41);

        let layout = Layout::open(&dir).unwrap();
        layout.create_entry(id, data(41)).unwrap();
        layout.create_path(&path("a/b.txt"), id).unwrap();

        // What is written out is the layout as it stands, so every shard's snapshot holds its whole
        // content and the log after it is empty rather than part of a change.
        let files = layout.as_files().unwrap();
        assert!(
            files.iter().any(|(name, _)| name.starts_with("snap-")),
            "no snapshot was written out"
        );
        assert!(
            files
                .iter()
                .all(|(name, bytes)| !name.starts_with("log-") || bytes.is_empty()),
            "a log was written out with a change in it"
        );

        // Written out and opened again, it is the layout it was taken from.
        let copied = scratch("as-files-copy");
        std::fs::create_dir_all(&copied).unwrap();
        for (name, bytes) in &files {
            std::fs::write(copied.join(name), bytes).unwrap();
        }

        let reopened = Layout::open_existing(&copied).unwrap();
        assert_eq!(reopened.entry(id), Some(data(41)));
        assert_eq!(reopened.id_of(&path("a/b.txt")), Some(id));

        // The same layout says the same bytes next time, and a compaction is not a change to it:
        // what a copy is compared with the layout by is what the layout holds, not how it is kept.
        assert_eq!(layout.as_files().unwrap(), files);
        layout.compact().unwrap();
        assert_eq!(layout.as_files().unwrap(), files);
    }

    #[test]
    fn a_batch_removal_takes_the_path_that_named_it_with_it() {
        let layout = Layout::open(scratch("batch-remove")).unwrap();
        let id = Uuid::from_u128(51);
        layout.create_entry(id, data(51)).unwrap();
        layout.create_path(&path("a.txt"), id).unwrap();

        let mut batch = layout.batch();
        batch.remove_entry(id).unwrap();

        // The batch says what it has left, not what the layout still holds: the removal is not
        // written yet, and the layout behind it is unchanged.
        assert!(batch.entry(id).is_none());
        assert!(!batch.holds(id));
        assert!(batch.id_of(&path("a.txt")).is_none());
        assert_eq!(layout.entry(id), Some(data(51)));
    }

    #[test]
    fn a_batch_takes_a_path_from_the_entry_it_names_and_gives_it_to_another() {
        let layout = Layout::open(scratch("batch-swap")).unwrap();
        let old = Uuid::from_u128(52);
        let new = Uuid::from_u128(53);
        layout.create_entry(old, data(52)).unwrap();
        layout.create_path(&path("a.txt"), old).unwrap();

        let mut batch = layout.batch();
        batch.remove_entry(old).unwrap();
        batch.create_file(new, data(53), &path("a.txt")).unwrap();
        batch.commit().unwrap();

        assert_eq!(layout.id_of(&path("a.txt")), Some(new));
        assert!(layout.entry(old).is_none());
        assert_eq!(layout.data_of(&path("a.txt")), Some(data(53)));
    }

    #[test]
    fn a_batch_refuses_to_remove_what_it_has_already_removed() {
        let layout = Layout::open(scratch("batch-twice")).unwrap();
        let id = Uuid::from_u128(54);
        layout.create_entry(id, data(54)).unwrap();

        let mut batch = layout.batch();
        batch.remove_entry(id).unwrap();

        assert!(matches!(batch.remove_entry(id), Err(LayoutError::NotFound)));
    }

    #[test]
    fn a_batch_removal_survives_being_read_back_by_another_open() {
        let dir = scratch("batch-remove-reopen");
        let id = Uuid::from_u128(55);

        {
            let layout = Layout::open(&dir).unwrap();
            layout.create_entry(id, data(55)).unwrap();
            layout.create_path(&path("a.txt"), id).unwrap();

            let mut batch = layout.batch();
            batch.remove_entry(id).unwrap();
            batch.commit().unwrap();
        }

        let layout = Layout::open(&dir).unwrap();
        assert!(layout.entry(id).is_none());
        assert!(layout.id_of(&path("a.txt")).is_none());

        // And the path is free to name something else again.
        let other = Uuid::from_u128(56);
        layout.create_entry(other, data(56)).unwrap();
        layout.create_path(&path("a.txt"), other).unwrap();
        assert_eq!(layout.id_of(&path("a.txt")), Some(other));
    }
}
