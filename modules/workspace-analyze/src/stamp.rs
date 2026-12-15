//! What a file looked like when it was read, as the cache remembers it.
//!
//! A stamp is the cheap answer to whether a file is still the one a cache describes: its
//! modification time, its length, and, where the platform tells them, the time the file's metadata
//! changed and the identity the filesystem gives it. A file whose stamp is unchanged is not read
//! again, and one whose identity or change time moved is read even when its modification time and
//! length did not.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// A moment a stamp records, as whole seconds since the epoch and the part of a second after them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time {
    /// Whole seconds since the epoch.
    pub(crate) seconds: u64,
    /// The part of a second after them.
    pub(crate) nanos: u32,
}

impl Time {
    /// The moment at `seconds` and `nanos`.
    #[must_use]
    pub const fn new(seconds: u64, nanos: u32) -> Self {
        Self { seconds, nanos }
    }

    /// The moment `time` names.
    #[must_use]
    pub fn of(time: SystemTime) -> Self {
        time.duration_since(UNIX_EPOCH).map_or_else(
            |_| Self::default(),
            |since| Self::new(since.as_secs(), since.subsec_nanos()),
        )
    }

    /// Whole seconds since the epoch.
    #[must_use]
    pub const fn seconds(&self) -> u64 {
        self.seconds
    }

    /// The part of a second after the whole seconds.
    #[must_use]
    pub const fn nanos(&self) -> u32 {
        self.nanos
    }
}

/// The file a stamp describes, as the filesystem names it.
///
/// On Unix it is the device and inode. On Windows it is the volume serial number and the file
/// index. A platform that names no file this way has none, and the stamp falls back to its times
/// and its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// The first half of the name: the device on Unix, the volume on Windows.
    pub(crate) first: u64,
    /// The second half of the name: the inode on Unix, the file index on Windows.
    pub(crate) second: u64,
}

impl Identity {
    /// The identity made of `first` and `second`.
    #[must_use]
    pub const fn new(first: u64, second: u64) -> Self {
        Self { first, second }
    }

    /// The first half of the name.
    #[must_use]
    pub const fn first(&self) -> u64 {
        self.first
    }

    /// The second half of the name.
    #[must_use]
    pub const fn second(&self) -> u64 {
        self.second
    }
}

/// What says a file is the one a cache describes without reading its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// When the file's content last changed.
    pub(crate) modified: Time,
    /// How long the file is.
    pub(crate) size: u64,
    /// When the file's metadata last changed, where the platform tells it.
    pub(crate) change: Option<Time>,
    /// The name the filesystem gives the file, where the platform tells it.
    pub(crate) identity: Option<Identity>,
}

impl Stamp {
    /// The stamp of a file changed at `modified` and this long.
    #[must_use]
    pub const fn new(modified: Time, size: u64) -> Self {
        Self {
            modified,
            size,
            change: None,
            identity: None,
        }
    }

    /// What `meta` says about the file at `disk`.
    #[must_use]
    pub fn of(disk: &Path, meta: &fs::Metadata) -> Self {
        let (change, identity) = details(disk, meta);

        Self {
            modified: meta.modified().map_or_else(|_| Time::default(), Time::of),
            size: meta.len(),
            change,
            identity,
        }
    }

    /// When the file's content last changed.
    #[must_use]
    pub const fn modified(&self) -> Time {
        self.modified
    }

    /// How long the file is.
    #[must_use]
    pub const fn size(&self) -> u64 {
        self.size
    }

    /// When the file's metadata last changed, where the platform tells it.
    #[must_use]
    pub const fn change(&self) -> Option<Time> {
        self.change
    }

    /// The name the filesystem gives the file, where the platform tells it.
    #[must_use]
    pub const fn identity(&self) -> Option<Identity> {
        self.identity
    }
}

/// The change time and identity `meta` holds, where this platform exposes them.
#[cfg(unix)]
fn details(_disk: &Path, meta: &fs::Metadata) -> (Option<Time>, Option<Identity>) {
    use std::os::unix::fs::MetadataExt as _;

    let change = Time::new(
        u64::try_from(meta.ctime()).unwrap_or_default(),
        u32::try_from(meta.ctime_nsec()).unwrap_or_default(),
    );

    (Some(change), Some(Identity::new(meta.dev(), meta.ino())))
}

/// The change time and identity of the file at `disk`, read through Win32.
///
/// `std` exposes neither the change time nor the file identity, so the file is opened and the two
/// are read from its handle. The handle asks for attributes alone rather than data access: a stamp
/// probe needs no content, and a read access is what a scanner or another handle's sharing mode
/// can refuse or slow down. A file that cannot be opened keeps the times and length alone, which is
/// what a metadata read that raced with a removal looks like.
#[cfg(windows)]
fn details(disk: &Path, _meta: &fs::Metadata) -> (Option<Time>, Option<Identity>) {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx,
    };

    let Ok(file) = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(disk)
    else {
        return (None, None);
    };
    let handle = file.as_raw_handle();

    // SAFETY: the structure is plain integers and FILETIME values, for which all-zero is valid.
    let mut basic: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: `handle` is the live handle of `file`, and `basic` is owned here and passed with its
    // exact size. The call only writes into `basic`.
    let change = if unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileBasicInfo,
            std::ptr::from_mut(&mut basic).cast(),
            u32::try_from(std::mem::size_of::<FILE_BASIC_INFO>()).unwrap_or(u32::MAX),
        )
    } != 0
    {
        Some(filetime(basic.ChangeTime))
    } else {
        None
    };

    // SAFETY: the structure is plain integers and FILETIME values, for which all-zero is valid.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `handle` is the live handle of `file`, and `info` is owned here. The call only writes
    // into `info`.
    let identity = if unsafe { GetFileInformationByHandle(handle, &raw mut info) } != 0 {
        Some(Identity::new(
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ))
    } else {
        None
    };

    (change, identity)
}

/// The moment a Windows file time names.
#[cfg(windows)]
fn filetime(ticks: i64) -> Time {
    /// The seconds between 1601-01-01 and 1970-01-01.
    const EPOCH_SECONDS: i64 = 11_644_473_600;
    /// How many 100-nanosecond ticks one second holds.
    const TICKS_PER_SECOND: i64 = 10_000_000;

    let seconds = ticks.div_euclid(TICKS_PER_SECOND) - EPOCH_SECONDS;
    let nanos = ticks.rem_euclid(TICKS_PER_SECOND) * 100;

    if seconds < 0 {
        Time::default()
    } else {
        Time::new(
            u64::try_from(seconds).unwrap_or_default(),
            u32::try_from(nanos).unwrap_or_default(),
        )
    }
}

/// The change time and identity `meta` holds, where this platform exposes them.
#[cfg(not(any(unix, windows)))]
const fn details(_disk: &Path, _meta: &fs::Metadata) -> (Option<Time>, Option<Identity>) {
    (None, None)
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{Stamp, Time};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-workspace-analyze-stamp-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    #[test]
    fn the_stamp_keeps_the_metadata_fields_the_metadata_only_handle_reads() {
        let dir = scratch("fields");
        let disk = dir.join("file.txt");
        fs::write(&disk, b"hello").unwrap();

        let meta = fs::metadata(&disk).unwrap();
        let stamp = Stamp::of(&disk, &meta);

        assert_eq!(stamp.size(), 5);
        assert_eq!(stamp.modified(), Time::of(meta.modified().unwrap()));
        assert!(
            stamp.change().is_some(),
            "a metadata-only handle still reports the change time"
        );
        assert!(
            stamp.identity().is_some(),
            "a metadata-only handle still reports the file identity"
        );
        assert_eq!(
            stamp,
            Stamp::of(&disk, &meta),
            "two probes of the same file agree on every field"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_different_file_has_a_different_identity() {
        let dir = scratch("identity");
        let one = dir.join("one.txt");
        let two = dir.join("two.txt");
        fs::write(&one, b"one").unwrap();
        fs::write(&two, b"two").unwrap();

        let first = Stamp::of(&one, &fs::metadata(&one).unwrap());
        let second = Stamp::of(&two, &fs::metadata(&two).unwrap());

        assert_ne!(first.identity(), second.identity());

        let _ = fs::remove_dir_all(&dir);
    }
}
