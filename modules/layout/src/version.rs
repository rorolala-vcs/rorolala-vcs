//! The model version a Layout is written in.
//!
//! A Layout is a directory of shard logs and snapshots, and the shape of both is what a build has
//! to know before it can read a single record. The number is kept in a file of its own inside the
//! directory rather than in every record, so a Layout states it once, a reader meets it before it
//! replays anything, and a copy of a Layout carries the number with the rest of its files.
//!
//! Only newer versions are refused: a Layout written by an older build is one this build still
//! reads, and a version above this build's is one whose records may mean something this build would
//! silently misread.

use std::io;
use std::path::Path;

use crate::LayoutError;

/// The model version this build writes and reads.
pub const LAYOUT_MODEL_VERSION: u16 = 1;

/// The first model version there was.
///
/// A Layout without the file was written before there was a number to write, and it was written in
/// this.
pub const FIRST_LAYOUT_MODEL_VERSION: u16 = 1;

/// The file a Layout states its model version in, inside the Layout's own directory.
///
/// A Layout this build writes holds it even when nothing has been written to any shard, which is
/// what lets a reader tell a directory holding a Layout from one holding none without opening it.
pub const MODEL_VERSION_FILE: &str = "model-version";

/// What a Layout this build writes states.
pub(crate) fn text() -> String {
    format!("{LAYOUT_MODEL_VERSION}\n")
}

/// The model version the Layout kept in `dir` states.
///
/// It reads the marker alone, so a Layout this build would refuse is still answered for: what a
/// caller asks here is which version is there, not whether the Layout can be opened. A directory
/// with no marker was written before there was one, and it was written in
/// [`FIRST_LAYOUT_MODEL_VERSION`].
///
/// # Errors
///
/// Returns [`LayoutError::Malformed`] when the marker does not read as a number, and
/// [`LayoutError::Io`] when it is there and cannot be read.
pub fn stated_version(dir: &Path) -> Result<u16, LayoutError> {
    match std::fs::read_to_string(dir.join(MODEL_VERSION_FILE)) {
        Ok(text) => text
            .trim()
            .parse::<u16>()
            .map_err(|_| LayoutError::Malformed),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(FIRST_LAYOUT_MODEL_VERSION),
        Err(error) => Err(error.into()),
    }
}

/// Checks the model version of the Layout in `dir`, stating it when `create` says the Layout may be
/// made.
///
/// A Layout that is not there yet states the version this build writes; one that is there is read,
/// and a version above [`LAYOUT_MODEL_VERSION`] is refused rather than replayed.
///
/// # Errors
///
/// Returns [`LayoutError::VersionTooNew`] when the Layout states a higher version,
/// [`LayoutError::Malformed`] when the file does not read as a number, and [`LayoutError::Io`] when
/// it cannot be read or made.
pub(crate) fn check(dir: &Path, create: bool) -> Result<(), LayoutError> {
    let found = stated_version(dir)?;

    if found > LAYOUT_MODEL_VERSION {
        return Err(LayoutError::VersionTooNew {
            found,
            max: LAYOUT_MODEL_VERSION,
        });
    }

    if create && !dir.join(MODEL_VERSION_FILE).exists() {
        state(dir)?;
    }

    Ok(())
}

/// States the version this build writes, in a file a reader never sees half of.
///
/// Two runs may open a Layout that is not there yet at the same time, and a Layout is opened by
/// readers while writers work in it, so the marker is written beside its name and moved onto it:
/// a reader sees either no marker or the whole of one, never a name holding the first half of a
/// number. The name carries the process, so two writers do not share one temporary file.
fn state(dir: &Path) -> Result<(), LayoutError> {
    let path = dir.join(MODEL_VERSION_FILE);
    let temporary =
        path.with_file_name(format!(".{MODEL_VERSION_FILE}.{}.tmp", std::process::id()));

    let written =
        std::fs::write(&temporary, text()).and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(error.into());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::LayoutError;

    use super::{
        FIRST_LAYOUT_MODEL_VERSION, LAYOUT_MODEL_VERSION, MODEL_VERSION_FILE, check,
        stated_version, text,
    };

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-layout-version-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    #[test]
    fn a_layout_that_is_made_states_the_version_this_build_writes() {
        let dir = scratch("made");

        assert!(check(&dir, true).is_ok());
        assert_eq!(
            fs::read_to_string(dir.join(MODEL_VERSION_FILE)).unwrap(),
            text()
        );
        assert!(check(&dir, true).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_layout_without_a_version_is_the_first_one_and_is_not_given_one_by_a_reader() {
        let dir = scratch("reader");

        assert!(check(&dir, false).is_ok());
        assert!(!dir.join(MODEL_VERSION_FILE).exists());
        assert_eq!(FIRST_LAYOUT_MODEL_VERSION, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_layout_written_by_a_newer_build_is_refused_and_left_as_it_is() {
        let dir = scratch("too-new");
        let found = LAYOUT_MODEL_VERSION + 1;
        fs::write(dir.join(MODEL_VERSION_FILE), format!("{found}\n")).unwrap();

        let error = check(&dir, true).unwrap_err();

        assert!(matches!(
            error,
            LayoutError::VersionTooNew { found: stated, max }
                if stated == found && max == LAYOUT_MODEL_VERSION
        ));
        assert_eq!(
            fs::read_to_string(dir.join(MODEL_VERSION_FILE)).unwrap(),
            format!("{found}\n")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_a_reader_cannot_open_is_still_stated() {
        let dir = scratch("stated");
        let found = LAYOUT_MODEL_VERSION + 3;
        fs::write(dir.join(MODEL_VERSION_FILE), format!("{found}\n")).unwrap();

        assert_eq!(stated_version(&dir).unwrap(), found);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_that_does_not_read_as_a_number_is_malformed() {
        let dir = scratch("malformed");
        fs::write(dir.join(MODEL_VERSION_FILE), "the second one").unwrap();

        assert!(matches!(check(&dir, false), Err(LayoutError::Malformed)));

        let _ = fs::remove_dir_all(&dir);
    }
}
