//! Where user-level agent skills are installed.
//!
//! An agent reads skills from `.agents/skills` under the user's home directory, one directory per
//! skill. It is not a place this project owns, so it does not follow the data home a run may move:
//! the skills are for every agent the user has, and a run that keeps its own files elsewhere still
//! installs them where the agents look.

use std::path::{Path, PathBuf};

/// The directory, under the user's home, that agents read skills from.
const AGENTS_DIR: &str = ".agents";

/// The directory, under [`AGENTS_DIR`], holding one directory per skill.
const SKILLS_DIR: &str = "skills";

/// The directory user-level agent skills are installed under.
///
/// `None` is a machine that names no home directory, and a run that has nowhere to install into.
#[must_use]
pub fn user_skills_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| user_skills_dir_in(&home))
}

/// The skill directory under `home`.
///
/// Split from [`user_skills_dir`] so a caller that already knows the home directory composes the
/// same path without reading the environment again.
#[must_use]
pub fn user_skills_dir_in(home: &Path) -> PathBuf {
    home.join(AGENTS_DIR).join(SKILLS_DIR)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::user_skills_dir_in;

    #[test]
    fn the_directory_is_the_home_with_the_two_names_under_it() {
        assert_eq!(
            user_skills_dir_in(Path::new("/home/someone")),
            Path::new("/home/someone/.agents/skills")
        );
    }
}
