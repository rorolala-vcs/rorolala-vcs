//! A file a command opens in an editor and removes when it is done with it.
//!
//! The sheet is scratch: a command writes it for the editor and reads it back, and nothing else
//! reads it. A sheet left behind looks like work waiting to be recorded, so it goes when the
//! command's use of it ends, whether the run succeeded, was refused, or was aborted.

use std::fs;
use std::path::{Path, PathBuf};

/// A scratch file that is removed when the guard goes.
pub struct Scratch {
    /// Where the file is.
    path: PathBuf,
}

impl Scratch {
    /// Takes `path` as scratch, to be removed when the guard goes.
    ///
    /// The file is not made here: the caller writes it, and a path the caller never wrote is one
    /// the removal finds absent and leaves absent.
    #[must_use]
    pub const fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Where the scratch file is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::Scratch;

    /// A path no other test of this program writes.
    fn a_path(suffix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rola-scratch-{}-{suffix}.md", std::process::id()))
    }

    #[test]
    fn the_file_goes_when_the_guard_does() {
        let path = a_path("written");
        fs::write(&path, "a message").expect("a scratch file");

        {
            let scratch = Scratch::new(path.clone());
            assert!(scratch.path().is_file());
        }

        assert!(!path.exists());
    }

    #[test]
    fn a_file_that_was_never_written_is_left_absent() {
        let path = a_path("unwritten");
        drop(Scratch::new(path.clone()));

        assert!(!path.exists());
    }
}
