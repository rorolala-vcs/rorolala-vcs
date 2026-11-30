//! The `rola skills` namespace: the skills this build carries, installed into and removed from the
//! user's own skill directory.
//!
//! A skill is a directory an AI agent reads to learn how to work in this project's files. Agents
//! read user-level skills from `~/.agents/skills`, one directory each, so the skills this program
//! ships are embedded in it at build time by `build.rs` and written out on request, rather than
//! looked for beside the program: a binary installed on its own carries nothing beside it.
//!
//! Installing replaces a skill directory whole, so a file an older version wrote and this one does
//! not is not left behind. Uninstalling removes only the directories this build ships, and leaves
//! every other skill under the user's directory alone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mingling::{
    Grouped,
    macros::{buffer, r_eprintln, renderer},
    res::ResExitCode,
};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::err_line;
use rorolala_utils_location::user_skills_dir;
use rust_i18n::t;

use crate::exit_codes::{EC_ERR_SKILLS_FAILED, EC_ERR_SKILLS_NO_DIR};
use crate::failure::failure;

mod embedded;

pub mod cmd_skills;
pub mod cmd_skills_install;
pub mod cmd_skills_uninstall;

/// One skill that was written, as the command reports it.
pub struct SkillInstall {
    /// The skill's directory name.
    pub name: String,
    /// The directory the skill was written into.
    pub path: PathBuf,
    /// How many files the skill is made of.
    pub files: usize,
}

/// One skill that was asked for, as the command reports it.
pub struct SkillUninstall {
    /// The skill's directory name.
    pub name: String,
    /// The directory the skill was looked for in.
    pub path: PathBuf,
    /// Whether the directory was there and was removed.
    pub removed: bool,
}

/// Writes every skill this build carries under `root`, replacing a directory that is already there.
///
/// The directory of a skill is removed first rather than written over, so a file an older version
/// left and this one does not carry is gone with it.
///
/// # Errors
///
/// Returns [`ErrorSkillsFailed`] when a directory or a file cannot be written.
pub fn install_into(root: &Path) -> Result<Vec<SkillInstall>, ErrorSkillsFailed> {
    let mut installed = Vec::new();

    for skill in embedded::SKILLS {
        let directory = root.join(skill.name);
        remove_if_present(&directory)?;
        create_dir_all(&directory)?;

        for file in skill.files {
            let path = directory.join(file.path);
            if let Some(parent) = path.parent() {
                create_dir_all(parent)?;
            }

            fs::write(&path, file.contents)
                .map_err(|error| ErrorSkillsFailed::at(&path, &error))?;
        }

        installed.push(SkillInstall {
            name: skill.name.to_owned(),
            path: directory,
            files: skill.files.len(),
        });
    }

    Ok(installed)
}

/// Removes every skill this build carries from under `root`.
///
/// A skill that is not there is reported rather than treated as a failure, so a run that uninstalls
/// twice is not an error.
///
/// # Errors
///
/// Returns [`ErrorSkillsFailed`] when a directory cannot be removed.
pub fn uninstall_from(root: &Path) -> Result<Vec<SkillUninstall>, ErrorSkillsFailed> {
    let mut uninstalled = Vec::new();

    for skill in embedded::SKILLS {
        let path = root.join(skill.name);
        let removed = remove_if_present(&path)?;

        uninstalled.push(SkillUninstall {
            name: skill.name.to_owned(),
            path,
            removed,
        });
    }

    Ok(uninstalled)
}

/// Removes `path` whether it is a directory or a file, answering whether it was there.
fn remove_if_present(path: &Path) -> Result<bool, ErrorSkillsFailed> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            let outcome = if metadata.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };

            outcome.map_err(|error| ErrorSkillsFailed::at(path, &error))?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(ErrorSkillsFailed::at(path, &error)),
    }
}

/// Creates `path` and every directory above it.
fn create_dir_all(path: &Path) -> Result<(), ErrorSkillsFailed> {
    fs::create_dir_all(path).map_err(|error| ErrorSkillsFailed::at(path, &error))
}

/// The user's own skill directory cannot be named, so there is nowhere to install into.
#[derive(Grouped)]
pub struct ErrorSkillsNoDir;

impl Failure for ErrorSkillsNoDir {
    fn name(&self) -> &'static str {
        "error_skills_no_dir"
    }

    fn reason(&self) -> String {
        t!("skills.err_no_dir").trim().to_string()
    }
}

failure!(ErrorSkillsNoDir);

#[renderer(buffer)]
pub fn render_error_skills_no_dir(error: ErrorSkillsNoDir, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    ec.exit_code = EC_ERR_SKILLS_NO_DIR;
}

/// A skill could not be written or removed.
#[derive(Debug, Grouped)]
pub struct ErrorSkillsFailed {
    /// What the file system said, and the path it said it about.
    cause: String,
}

impl ErrorSkillsFailed {
    /// The failure of an operation on `path`.
    fn at(path: &Path, error: &io::Error) -> Self {
        Self {
            cause: format!("{}: {error}", path.display()),
        }
    }
}

impl Failure for ErrorSkillsFailed {
    fn name(&self) -> &'static str {
        "error_skills_failed"
    }

    fn reason(&self) -> String {
        t!("skills.err_failed", reason = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorSkillsFailed);

#[renderer(buffer)]
pub fn render_error_skills_failed(error: ErrorSkillsFailed, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    ec.exit_code = EC_ERR_SKILLS_FAILED;
}

/// Where the skills are installed, as a command names it.
pub fn target() -> Option<PathBuf> {
    user_skills_dir()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{embedded, install_into, uninstall_from};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-rola-skills-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        // UNWRAP: the directory is a part of the temporary directory this test names, and a
        // failure to remove one from an earlier run does not make the new one unusable.
        let _ = fs::remove_dir_all(&dir);

        dir
    }

    #[test]
    fn installing_writes_every_file_a_skill_holds() {
        let root = scratch();

        // UNWRAP: the scratch root is writable, which is what the test is about.
        let installed = install_into(&root).unwrap();

        assert_eq!(installed.len(), embedded::SKILLS.len());

        for (record, skill) in installed.iter().zip(embedded::SKILLS) {
            assert_eq!(record.name, skill.name);

            for file in skill.files {
                // UNWRAP: the install above wrote this file.
                let written = fs::read(record.path.join(file.path)).unwrap();
                assert_eq!(written, file.contents);
            }
        }

        // UNWRAP: the scratch root was made by this test.
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn installing_again_drops_what_a_later_version_does_not_carry() {
        let root = scratch();

        // UNWRAP: the scratch root is writable, which is what the test is about.
        install_into(&root).unwrap();

        for skill in embedded::SKILLS {
            // UNWRAP: the install above made this directory.
            fs::write(root.join(skill.name).join("stale.txt"), b"stale").unwrap();
        }

        // UNWRAP: installing again is the second run the test is about.
        install_into(&root).unwrap();

        for skill in embedded::SKILLS {
            assert!(!root.join(skill.name).join("stale.txt").exists());
        }

        // UNWRAP: the scratch root was made by this test.
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn uninstalling_removes_what_was_installed_and_reports_what_was_not() {
        let root = scratch();

        // UNWRAP: the scratch root is writable, which is what the test is about.
        install_into(&root).unwrap();

        // UNWRAP: uninstalling is what the test is about.
        let removed = uninstall_from(&root).unwrap();
        assert!(removed.iter().all(|record| record.removed));

        for skill in embedded::SKILLS {
            assert!(!root.join(skill.name).exists());
        }

        // A second run finds nothing, which is a report rather than a failure.
        // UNWRAP: removing what is already gone is the second run the test is about.
        let again = uninstall_from(&root).unwrap();
        assert!(again.iter().all(|record| !record.removed));

        // UNWRAP: the scratch root was made by this test.
        fs::remove_dir_all(&root).unwrap();
    }
}
