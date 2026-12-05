//! What the last analysis found, kept so the next one can skip what has not changed.
//!
//! A reading of a tree costs what reading its files costs, so what was read is written down: each
//! file's stamp, its digest, and, for a text file the Layout names, the spans its content was cut
//! into, which is what a move is recognised by when the file that moved is no longer there to be
//! read. The stamp is the time the file changed, its length, and, where the platform tells them, the
//! time its metadata changed and the identity the filesystem gives it. A file whose stamp is what it
//! was, and that is older than the cache itself, is not read again; its digest is the one already
//! written down.
//!
//! Two digests are kept, not one. The first is what the file holds now, which is what tells a move
//! from a loss and a gain; the second is what it held when the Layout was last known to agree with
//! it, which is what tells a change from a file that is simply as it was. They are the same until
//! the file changes, and the pair is what lets a reading be told what changed without forgetting it
//!, a file that changed and was never written down again would be a change reported once.
//!
//! What is written down is a cache: a file that does not read, or that was written by another
//! build, is nothing rather than a failure, since the next reading makes it again.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rorolala_layout::LayoutPath;

use crate::error::TreeDiffError;
use crate::stamp::{Identity, Stamp, Time};

/// The magic every cache starts with.
const MAGIC: &[u8; 4] = b"RLTA";

/// The version of the cache format this build writes.
const VERSION: u8 = 3;

/// What one file looked like when it was last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What the file looked like when it was read.
    stamp: Stamp,
    /// The digest of its content.
    digest: [u8; 32],
    /// The digest it held when the Layout was last known to agree with it, or nothing when the two
    /// are known to disagree, a move whose file was edited as well, which the reading found and
    /// nothing has recorded yet.
    agree: Option<[u8; 32]>,
    /// The spans its content was cut into, when it read as text.
    spans: Option<Vec<(u32, u32)>>,
}

impl Entry {
    /// What a file looked like: when it changed, how long it is, its digest, and its spans.
    ///
    /// A file just read is one the Layout agrees with until something says otherwise: what the
    /// reading found is what is there, and nothing has yet been recorded that says the two differ.
    /// The stamp carries no change time and no identity, which is what a test or a caller naming a
    /// file by its time and length alone has.
    #[must_use]
    pub const fn new(
        seconds: u64,
        nanos: u32,
        size: u64,
        digest: [u8; 32],
        spans: Option<Vec<(u32, u32)>>,
    ) -> Self {
        Self::from_stamp(Stamp::new(Time::new(seconds, nanos), size), digest, spans)
    }

    /// What a file read at `stamp` looked like, with its digest and spans.
    #[must_use]
    pub const fn from_stamp(
        stamp: Stamp,
        digest: [u8; 32],
        spans: Option<Vec<(u32, u32)>>,
    ) -> Self {
        Self {
            stamp,
            digest,
            agree: Some(digest),
            spans,
        }
    }

    /// The digest of the file's content.
    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// The digest the Layout was last known to agree with, or nothing when it is known to differ.
    #[must_use]
    pub const fn agreed(&self) -> Option<[u8; 32]> {
        self.agree
    }

    /// How long the file is.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.stamp.size
    }

    /// The spans the file's content was cut into, when it read as text.
    #[must_use]
    pub fn spans(&self) -> Option<&[(u32, u32)]> {
        self.spans.as_deref()
    }

    /// Whether `stamp` describes the file this entry was made from.
    #[must_use]
    pub fn same_stamp(&self, stamp: &Stamp) -> bool {
        self.stamp == *stamp
    }

    /// The same file, with the spans its content was cut into forgotten.
    ///
    /// The digest is what a file is, and the spans are only how a move of it may be guessed when
    /// two files are not the same bytes. Forgetting them leaves a record that still says what the
    /// file was, and no longer says what it resembled, which is how a pairing the reader has
    /// decided against is taken back without losing what the path is remembered by.
    #[must_use]
    pub const fn without_spans(&self) -> Self {
        Self {
            stamp: self.stamp,
            digest: self.digest,
            agree: self.agree,
            spans: None,
        }
    }

    /// The same file, with the Layout known not to agree with what it holds.
    ///
    /// It is what a move that was edited as well leaves behind: the Layout still names the version
    /// the file held before it moved, so the two disagree until the change is recorded.
    #[must_use]
    pub fn disagreed(&self) -> Self {
        Self {
            stamp: self.stamp,
            digest: self.digest,
            agree: None,
            spans: self.spans.clone(),
        }
    }

    /// The same file, with the digest the Layout is to be held to agree with.
    #[must_use]
    pub fn with_agreed(self, agree: Option<[u8; 32]>) -> Self {
        Self { agree, ..self }
    }
}

/// What the last analysis of one Layout found, by the path each file was at.
#[derive(Debug, Default, Clone)]
pub struct Cache {
    /// What each file looked like, in path order.
    entries: BTreeMap<LayoutPath, Entry>,
    /// When the cache file this was read from was written, where the filesystem tells it.
    ///
    /// It is not encoded: the file's own mtime is the answer, and it is what tells a file stamped in
    /// the same tick as the cache from one that is older than it.
    written: Option<Time>,
}

impl Cache {
    /// An empty cache.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// What the file at `path` looked like, if it was read last time.
    #[must_use]
    pub fn get(&self, path: &LayoutPath) -> Option<&Entry> {
        self.entries.get(path)
    }

    /// Says what the file at `path` looks like now.
    pub fn insert(&mut self, path: LayoutPath, entry: Entry) {
        self.entries.insert(path, entry);
    }

    /// Takes the reading of `path` out, answering what was there.
    pub fn remove(&mut self, path: &LayoutPath) -> Option<Entry> {
        self.entries.remove(path)
    }

    /// The cache kept at `path`, or an empty one when there is none that reads.
    #[must_use]
    pub fn read(path: &Path) -> Self {
        let written = fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .map(Time::of);

        fs::read(path)
            .ok()
            .and_then(|bytes| Self::decode(&bytes))
            .map_or_else(
                || Self {
                    entries: BTreeMap::new(),
                    written,
                },
                |mut cache| {
                    cache.written = written;
                    cache
                },
            )
    }

    /// Whether `other` holds the same entries as this, whatever file each was read from.
    #[must_use]
    pub fn same_entries(&self, other: &Self) -> bool {
        self.entries == other.entries
    }

    /// Whether the entry at `path` describes a file stamped `stamp`.
    ///
    /// It is reusable only when the file is older than the cache file itself: a file whose stamp is
    /// not older could have changed in the same tick the cache was written, and a cache that cannot
    /// name the file's write time has no way to tell, so it reads the file again.
    #[must_use]
    pub fn reusable(&self, path: &LayoutPath, stamp: &Stamp) -> bool {
        let Some(written) = self.written else {
            return false;
        };

        self.entries
            .get(path)
            .is_some_and(|entry| entry.same_stamp(stamp) && stamp.modified() < written)
    }

    /// Writes the cache to `path`, making the directory it sits in.
    ///
    /// The file is written beside itself and moved over the one that is there, rather than written over it:
    /// one work is read by several readers at once, the desktop reads it from the Overview and from every
    /// listing of it, and a write that truncated the file first would let a reader take the moment before
    /// its bytes for a cache written by another build. Such a reading starts from no agreements at all and
    /// writes down the tree as it stands as what the Layout agrees with, which loses every change the
    /// reading was about to report: what those agreements are read back from is this file, so a reader must
    /// see the cache that was here or the one this call writes, and never a file that is part of each.
    ///
    /// # Errors
    ///
    /// Returns [`TreeDiffError::Io`] if the directory cannot be made, the file cannot be written, or what
    /// was written cannot be moved into place.
    pub fn write(&self, path: &Path) -> Result<(), TreeDiffError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let staged = staging(path);

        if let Err(error) = fs::write(&staged, self.encode()) {
            let _ = fs::remove_file(&staged);

            return Err(error.into());
        }

        // A move rather than a write over the file that is there: a reader opens either the old file or
        // this one, both of them whole. The one that is there is replaced rather than left beside it, which
        // a platform does while a reader holds it open because a read shares its deletion.
        if let Err(error) = fs::rename(&staged, path) {
            let _ = fs::remove_file(&staged);

            return Err(error.into());
        }

        Ok(())
    }

    /// The cache as the bytes it is written down as.
    fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        put_u64(
            &mut body,
            u64::try_from(self.entries.len()).unwrap_or(u64::MAX),
        );

        for (path, entry) in &self.entries {
            let mut flags = u8::from(entry.spans.is_some());
            if entry.agree.is_some() {
                flags |= 2;
            }
            if entry.stamp.change.is_some() {
                flags |= 4;
            }
            if entry.stamp.identity.is_some() {
                flags |= 8;
            }

            body.push(flags);
            put_str(&mut body, path.as_str());
            put_u64(&mut body, entry.stamp.modified.seconds);
            put_u32(&mut body, entry.stamp.modified.nanos);
            put_u64(&mut body, entry.stamp.size);
            body.extend_from_slice(&entry.digest);

            if let Some(agree) = &entry.agree {
                body.extend_from_slice(agree);
            }

            if let Some(change) = entry.stamp.change {
                put_u64(&mut body, change.seconds);
                put_u32(&mut body, change.nanos);
            }

            if let Some(identity) = entry.stamp.identity {
                put_u64(&mut body, identity.first);
                put_u64(&mut body, identity.second);
            }

            if let Some(spans) = &entry.spans {
                put_u64(&mut body, u64::try_from(spans.len()).unwrap_or(u64::MAX));
                for (hash, count) in spans {
                    put_u32(&mut body, *hash);
                    put_u32(&mut body, *count);
                }
            }
        }

        let mut bytes = Vec::with_capacity(MAGIC.len() + 1 + 4 + body.len());
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.extend_from_slice(&crc32(&body).to_be_bytes());
        bytes.extend_from_slice(&body);

        bytes
    }

    /// The cache `bytes` holds, or nothing when they are not one this build wrote.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let body = bytes.strip_prefix(MAGIC.as_slice())?;
        let (&version, body) = body.split_first()?;
        if version != VERSION {
            return None;
        }

        let (checksum, body) = take_u32(body)?;
        if crc32(body) != checksum {
            return None;
        }

        let (count, mut rest) = take_u64(body)?;
        let count = usize::try_from(count).ok()?;

        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let (&flags, after) = rest.split_first()?;
            rest = after;

            let (text, after) = take_str(rest)?;
            rest = after;
            let path = LayoutPath::new(text).ok()?;

            let (seconds, after) = take_u64(rest)?;
            let (nanos, after) = take_u32(after)?;
            let (size, after) = take_u64(after)?;
            let (digest, after) = after.split_at_checked(32)?;
            let digest: [u8; 32] = digest.try_into().ok()?;
            rest = after;

            let agree = if flags & 2 != 0 {
                let (agree, after) = rest.split_at_checked(32)?;
                rest = after;
                Some(<[u8; 32]>::try_from(agree).ok()?)
            } else {
                None
            };

            let change = if flags & 4 != 0 {
                let (seconds, after) = take_u64(rest)?;
                let (nanos, after) = take_u32(after)?;
                rest = after;

                Some(Time::new(seconds, nanos))
            } else {
                None
            };

            let identity = if flags & 8 != 0 {
                let (first, after) = take_u64(rest)?;
                let (second, after) = take_u64(after)?;
                rest = after;

                Some(Identity::new(first, second))
            } else {
                None
            };

            let spans = if flags & 1 != 0 {
                let (held, after) = take_u64(rest)?;
                let held = usize::try_from(held).ok()?;
                rest = after;

                let mut spans = Vec::with_capacity(held.min(rest.len() / 8));
                for _ in 0..held {
                    let (hash, after) = take_u32(rest)?;
                    let (count, after) = take_u32(after)?;
                    spans.push((hash, count));
                    rest = after;
                }
                Some(spans)
            } else {
                None
            };

            entries.insert(
                path,
                Entry {
                    stamp: Stamp {
                        modified: Time::new(seconds, nanos),
                        size,
                        change,
                        identity,
                    },
                    digest,
                    agree,
                    spans,
                },
            );
        }

        rest.is_empty().then_some(Self {
            entries,
            written: None,
        })
    }
}

/// A path beside `path` to write and then move onto it, under a name no other write uses.
///
/// It is in the directory the cache is in rather than a temporary directory of its own, so that the move
/// that publishes it is the file system's own and not a copy across devices. The name says which run wrote
/// it, so two runs writing one cache at once never write the same staging file; what a run that stopped
/// between writing and moving leaves behind is that file, which nothing reads as a cache.
fn staging(path: &Path) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("entries");
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or_default(|since| since.as_nanos());

    path.with_file_name(format!(
        ".{name}.{}-{}-{nanos}.tmp",
        process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes a number, big-endian.
fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// Writes a number, big-endian.
fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// Writes a string: how long it is, then its UTF-8 bytes.
fn put_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    put_u32(out, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(bytes);
}

/// Reads a number, big-endian.
fn take_u32(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let (head, rest) = bytes.split_at_checked(4)?;

    Some((u32::from_be_bytes(head.try_into().ok()?), rest))
}

/// Reads a number, big-endian.
fn take_u64(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (head, rest) = bytes.split_at_checked(8)?;

    Some((u64::from_be_bytes(head.try_into().ok()?), rest))
}

/// Reads what [`put_str`] wrote.
fn take_str(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let (length, rest) = take_u32(bytes)?;
    let (text, rest) = rest.split_at_checked(usize::try_from(length).ok()?)?;

    Some((std::str::from_utf8(text).ok()?, rest))
}

/// The CRC-32 (IEEE) of `bytes`, which tells a cache written whole from one cut short.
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
    use rorolala_layout::LayoutPath;

    use super::{Cache, Entry};
    use crate::stamp::{Stamp, Time};

    /// A path, from text a test can read.
    fn path(text: &str) -> LayoutPath {
        LayoutPath::new(text).unwrap()
    }

    /// A directory of its own, emptied first so a rerun starts clean, and the cache file under it.
    fn scratch(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-cache-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        (dir.clone(), dir.join("entries"))
    }

    /// A reader that has a cache open is not shown a file that is being written under it.
    ///
    /// The cache is shared: the desktop reads one work from the Overview and from every listing of it at
    /// once, each reading on a thread of its own. A write that truncated the file first would let a reader
    /// take the moment before the new bytes for a cache written by another build, which reads as nothing,
    /// and the reading that took it for nothing writes the tree as it stands as what the Layout agrees
    /// with. Every change it had to report is lost with that agreement, so what a reader already has open
    /// has to be the file it opened, whole, whatever is written under it.
    #[test]
    fn a_cache_a_reader_already_has_is_not_changed_under_it() {
        use std::io::Read as _;

        let (dir, file) = scratch("open-reader");

        let mut first = Cache::empty();
        first.insert(path("kept.txt"), Entry::new(1, 2, 3, [7; 32], None));
        first.write(&file).unwrap();

        let mut open = std::fs::File::open(&file).unwrap();

        let mut second = Cache::empty();
        second.insert(path("other.txt"), Entry::new(4, 5, 6, [8; 32], None));
        second.write(&file).unwrap();

        let mut bytes = Vec::new();
        open.read_to_end(&mut bytes).unwrap();

        let read = Cache::decode(&bytes).expect("the cache a reader had open was emptied under it");

        assert_eq!(read.get(&path("kept.txt")), first.get(&path("kept.txt")));

        // What the path names is the cache written after it, whole.
        assert_eq!(
            Cache::read(&file).get(&path("other.txt")),
            second.get(&path("other.txt"))
        );

        // Nothing is left beside the cache: a staging file is never one a reader finds.
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name != "entries")
            .collect();

        assert!(left.is_empty(), "a staging file was left behind: {left:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cache_comes_back_as_it_went_in() {
        let mut cache = Cache::empty();
        cache.insert(
            path("a/b.txt"),
            Entry::new(1, 2, 3, [7; 32], Some(vec![(9, 4), (11, 5)])),
        );
        cache.insert(path("c.bin"), Entry::new(4, 5, 6, [8; 32], None));
        // A file the Layout is known to disagree with keeps that through a round trip too.
        cache.insert(
            path("d.txt"),
            Entry::new(7, 8, 9, [9; 32], None).disagreed(),
        );

        let read = Cache::decode(&cache.encode()).unwrap();

        assert_eq!(read.get(&path("a/b.txt")), cache.get(&path("a/b.txt")));
        assert_eq!(read.get(&path("c.bin")), cache.get(&path("c.bin")));
        assert_eq!(read.get(&path("d.txt")), cache.get(&path("d.txt")));
    }

    #[test]
    fn what_does_not_read_as_a_cache_is_nothing_rather_than_a_failure() {
        let mut cache = Cache::empty();
        cache.insert(path("a.txt"), Entry::new(1, 2, 3, [7; 32], None));
        let bytes = cache.encode();

        assert!(Cache::decode(b"not a cache").is_none());

        let mut broken = bytes.clone();
        let last = broken.len() - 1;
        broken[last] ^= 0xff;
        assert!(Cache::decode(&broken).is_none());

        let mut extra = bytes;
        extra.push(0);
        assert!(Cache::decode(&extra).is_none());
    }

    #[test]
    fn an_older_file_reuses_its_digest() {
        let mut cache = Cache::empty();
        let path = path("old.txt");
        let stamp = Stamp::new(Time::new(10, 0), 3);
        cache.insert(path.clone(), Entry::from_stamp(stamp, [7; 32], None));
        cache.written = Some(Time::new(11, 0));

        assert!(cache.reusable(&path, &stamp));
        assert!(!cache.reusable(&path, &Stamp::new(Time::new(11, 0), 3)));
        assert!(!cache.reusable(&path, &Stamp::new(Time::new(12, 0), 3)));

        cache.written = None;
        assert!(!cache.reusable(&path, &stamp));
    }

    #[test]
    fn an_unchanged_cache_compares_equal() {
        let entry_path = path("a.txt");
        let entry = Entry::new(1, 2, 3, [7; 32], None);
        let mut one = Cache::empty();
        one.insert(entry_path.clone(), entry.clone());
        one.written = Some(Time::new(1, 0));

        let mut other = Cache::empty();
        other.insert(entry_path, entry);
        other.written = Some(Time::new(2, 0));

        assert!(one.same_entries(&other));

        other.insert(path("b.txt"), Entry::new(4, 5, 6, [8; 32], None));
        assert!(!one.same_entries(&other));
    }
}
