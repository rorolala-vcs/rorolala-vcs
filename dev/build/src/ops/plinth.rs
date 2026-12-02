//! `plinth`: the desktop framework the programs are built on, cloned at the commit a build pins.

use std::ffi::OsString;
use std::path::Path;

use mingling::{
    Grouped,
    macros::{chain, command, empty_result},
    res::ResExitCode,
};

use crate::fs;
use crate::paths::Workspace;
use crate::run_step;
use crate::toolchain::Tool;
use crate::{Error, Next};

/// Where the clone is kept, from the root of the tree.
pub const FOLDER: &str = "THIRD_PARTY/PlinthHost";

/// The commit the framework is held at.
///
/// The commit rather than the branch, because a branch is a moving answer and the programs and the
/// plugins are compiled against one contract: a build that took a different one every day would
/// move the surface under them every day. `Plinth.Contract` states the version that surface has,
/// and the host checks a plugin against it before the plugin loads.
pub const COMMIT: &str = "1cad31a2250b069680aa4eae69fc9e703b840ab3";

/// Where the framework comes from.
const URL: &str = "https://github.com/rorolala-vcs/plinth-host";

/// Fetches the desktop framework where the .NET projects read it.
///
/// A clone that already sits at [`COMMIT`] with nothing changed is left as it is, so a build that
/// has it says nothing and reaches the network for nothing. Anything else is put back: a missing
/// clone is made and pointed at [`URL`], a clone at another commit is fetched at this one, and
/// changes in one already at it are thrown away.
///
/// # Errors
///
/// Reports [`Error::Io`] when the clone cannot be made, and [`Error::Status`] when git could not
/// fetch, check out or restore it.
pub fn fetch_plinth(workspace: &Workspace) -> Result<(), Error> {
    let clone = workspace.root().join(FOLDER);

    if !clone.join(".git").is_dir() {
        println!("==> cloning {URL}");
        fs::remove(&clone)?;
        fs::create_directory(&clone)?;
        git(&clone, &["init", "-q"])?;
        git(&clone, &["remote", "add", "origin", URL])?;
    }

    if git_says(&clone, &["rev-parse", "HEAD"]).trim() != COMMIT {
        println!("==> checking out {COMMIT}");
        git(&clone, &["fetch", "-q", "--depth", "1", "origin", COMMIT])?;
        git(&clone, &["checkout", "-q", "--detach", COMMIT])?;
    }

    if !git_says(&clone, &["status", "--porcelain"])
        .trim()
        .is_empty()
    {
        println!("==> restoring {}", clone.display());
        git(&clone, &["checkout", "--force"])?;
        git(&clone, &["clean", "-xffd"])?;
    }

    Ok(())
}

/// Runs git in the clone, failing when it does.
fn git(repository: &Path, arguments: &[&str]) -> Result<(), Error> {
    Tool::git().run_in(repository, arguments)
}

/// Runs git in the clone and hands back what it said, saying nothing when it failed.
fn git_says(repository: &Path, arguments: &[&str]) -> String {
    let mut words = vec![OsString::from("-C"), repository.as_os_str().to_os_string()];
    words.extend(arguments.iter().map(OsString::from));

    Tool::git().capture(words).ok().filter(|output| output.status.success()).map_or_else(
        String::new,
        |output| String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// Fetches the desktop framework the programs are built on.
#[command(node = "plinth")]
pub fn plinth() -> StatePlinth {
    StatePlinth
}

/// The state the command starts in: the one clone is the whole of what it names.
#[derive(Grouped)]
pub struct StatePlinth;

/// Fetches the clone, where the .NET projects read it.
#[chain]
pub fn handle_plinth(_state: StatePlinth, ec: &mut ResExitCode) -> Next {
    run_step(ec, || fetch_plinth(&Workspace::discover()?));

    empty_result!()
}
