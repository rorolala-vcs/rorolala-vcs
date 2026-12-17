//! The `rola fs-ops` namespace: moving, copying and removing paths, and nothing besides.
//!
//! These are the file operations the Desktop program hands its work to. What a drag, a paste or a
//! removal *means* is decided there, whether a name already taken is replaced, skipped or renamed,
//! and whether a transfer moves or copies, and what is left is the act itself, which is all this is.
//! It is therefore deliberately thin, and deliberately a namespace rather than one command with
//! switches: a path is moved, copied or removed, each by its own word, so that adding a fourth
//! operation is adding a word rather than reshaping this one.
//!
//! **Nothing is asked and nothing is confirmed.** A caller that wants to ask asks first and calls this
//! with the answer; this does what it is told, which is what makes it usable from a program rather
//! than only from a terminal. There are no `-r` and no `-f` either: whether a path is a directory is
//! read from the path itself, and nothing is ever coerced.
//!
//! **Ownership is not read here.** Who holds an entry upstream is the Vault's, and none of these
//! operations touches it: a path moved, copied or removed in the tree leaves the Vault's Layout naming
//! what it named, until the change is recorded and sent up. Gating an operation on it would stop the
//! work exactly where the work is, a drag that refuses because somebody else holds the file, while
//! changing nothing the refusal was meant to protect. The Layout the Workspace works in is kept in step,
//! because that is this side's own record of the tree; the upstream view is not.
//!
//! Reaching `fs-ops` with none of those words is a question about the namespace rather than about one
//! of its commands, so it is answered with what the namespace holds, see [`handle_fs_ops`], and the
//! same words answer `rola fs-ops -h`.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use librorolala::layout::{Layout, LayoutPath};
use librorolala::tree::consts::DATA;
use librorolala::workspace::{Workspace, locate_workspace};
use librorolala::write::WriteError;
use librorolala::write::entry::{self, Places, Position, Records};
use mingling::{
    Grouped,
    macros::{arg, buffer, chain, dispatcher, help, metadata, r_eprintln, r_println, renderer},
    metadata::Description,
    picker::{PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rorolala_utils_location::normalize;
use rust_i18n::t;
use uuid::Uuid;

use crate::Next;
use crate::exit_codes::{EC_ERR_FS_OPS_ARGUMENT, EC_ERR_FS_OPS_FAILED, EC_HELP};
use crate::failure::failure;

pub mod cp;
pub mod git_rola;
pub mod mv;
pub mod rm;

dispatcher!("fs-ops", EntryFsOps);

/// Take a Workspace's `.rola` data with the operation, which destroys the Workspace it belongs to.
pub const ARG_ALLOW_DESTROY_WORKSPACE: PickerArg<'static, Flag> =
    arg![allow_destroy_workspace: Flag];

/// Keep the `Uuid` of what is copied rather than giving the copy one of its own.
pub const ARG_KEEP_UUID: PickerArg<'static, Flag> = arg![keep_uuid: Flag];

#[help(buffer)]
pub fn help_fs_ops(_: EntryFsOps, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("fs_ops.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryFsOps)]
pub fn desc_fs_ops() -> Description {
    t!("fs_ops.cmd_fs_ops_description").to_string().into()
}

/// Names what `fs-ops` holds.
///
/// A command the namespace has is matched before this is reached, so what arrives here is a run that
/// named none of them, or one it does not have. Either is a question about the namespace rather than
/// about a command of it, and both are answered the way [`help_fs_ops`] answers.
#[chain]
pub fn handle_fs_ops(_: EntryFsOps) -> Next {
    ResultFsOpsHelp.into()
}

/// Result: what `fs-ops` holds was named.
#[derive(Grouped)]
pub struct ResultFsOpsHelp;

#[renderer(buffer)]
pub fn render_result_fs_ops_help(_: ResultFsOpsHelp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("fs_ops.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

/// Result: a path was moved, copied or removed.
#[derive(Grouped)]
pub struct ResultFsOps {
    /// The word the operation was reached by, said as it was typed rather than translated: it is the
    /// program's word, like the command names themselves.
    verb: &'static str,
    /// What the operation was done to.
    from: String,
    /// Where it was put, for the two words that put something somewhere.
    to: Option<String>,
}

#[renderer(buffer)]
pub fn render_result_fs_ops(result: ResultFsOps) {
    let said = if let Some(to) = result.to {
        t!(
            "fs_ops.result_two",
            verb = result.verb,
            from = result.from,
            to = to
        )
    } else {
        t!("fs_ops.result_one", verb = result.verb, from = result.from)
    };

    r_println!("{}", said.trim());
}

/// Error: an operation was named without the paths it works on.
#[derive(Grouped)]
pub struct ErrorFsOpsArguments {
    /// The word that was reached without its paths.
    verb: &'static str,
    /// Whether that word puts something somewhere, and so needs a second path.
    needs_to: bool,
}

impl Failure for ErrorFsOpsArguments {
    fn name(&self) -> &'static str {
        "error_fs_ops_argument"
    }

    fn reason(&self) -> String {
        // Said with the word's own usage in it, since which paths are wanted is not the same for every word:
        // a removal takes one and a transfer takes two, and a reader told the wrong one would type it.
        let said = if self.needs_to {
            t!("fs_ops.err_argument_two", verb = self.verb)
        } else {
            t!("fs_ops.err_argument_one", verb = self.verb)
        };

        said.trim().to_string()
    }
}

failure!(ErrorFsOpsArguments);

#[renderer(buffer)]
pub fn render_error_fs_ops_arguments(error: ErrorFsOpsArguments, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("fs_ops.err_argument_help").trim()));
    ec.exit_code = EC_ERR_FS_OPS_ARGUMENT;
}

/// Error: the filesystem refused the operation.
#[derive(Grouped)]
pub struct ErrorFsOpsFailed {
    /// The word that failed.
    verb: &'static str,
    /// What the filesystem said, which is the whole of what is known about why.
    cause: String,
}

impl Failure for ErrorFsOpsFailed {
    fn name(&self) -> &'static str {
        "error_fs_ops_failed"
    }

    fn reason(&self) -> String {
        t!("fs_ops.err_failed", verb = self.verb, reason = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorFsOpsFailed);

/// The failure of reading or writing a git-rola project's record, said as a failed operation.
///
/// The path is kept beside the words because the words are the reader's language and the file is
/// the one thing the reader has to look at.
pub fn failed_record(verb: &'static str, failed: &git_rola::Failed) -> Next {
    ErrorFsOpsFailed {
        verb,
        cause: format!("{}: {}", failed.path.display(), failed.said),
    }
    .into()
}

#[renderer(buffer)]
pub fn render_error_fs_ops_failed(error: ErrorFsOpsFailed, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("fs_ops.err_failed_help").trim()));
    ec.exit_code = EC_ERR_FS_OPS_FAILED;
}

/// The path an operation lands on, read from the destination the caller gave.
///
/// A destination naming a directory is the directory the source is put into, under the name it
/// already has, which is how `mv` and `cp` are read elsewhere and what the Desktop settles before it
/// calls. Any other destination is the path the source is to have, so one that is not there yet, or
/// that names a file, is taken as it stands.
///
/// A source with no name of its own, the filesystem root above all, has nothing to be put under, so
/// the destination is taken as it stands and the filesystem refuses the operation.
pub fn destination(from: &Path, to: &Path) -> PathBuf {
    if !to.is_dir() {
        return to.to_path_buf();
    }

    from.file_name()
        .map_or_else(|| to.to_path_buf(), |name| to.join(name))
}

/// The way a move or copy is refused for putting a path onto itself, when it is.
///
/// A destination that is the source changes nothing. One inside a source directory is read while it
/// is written, since the copy a rename falls back to walks the source and would take in the
/// destination it is making, so the run ends on a stack overflow rather than an answer. Both are
/// read from the whole paths, and `starts_with` compares whole components, so a sibling whose name
/// begins with the source's is not taken for one under it.
pub fn against_itself(from: &Path, to: &Path) -> Option<FsOpsBlock> {
    if from == to {
        return Some(FsOpsBlock::Same);
    }

    (from.is_dir() && to.starts_with(from)).then_some(FsOpsBlock::Inside)
}

/// Puts a path at another, `to` being the path it is to have.
///
/// What a directory destination means is [`destination`]'s to say, and it is read before this is
/// called. A rename the filesystem refuses (across two devices, most often) is still a move to a
/// reader, so it is done the long way instead: copied, and then removed. Nothing is asked and
/// nothing is confirmed: a name already taken at the destination is what the destination being there
/// means, and whether it should have been replaced was settled before this was called.
///
/// A Workspace's `.rola` data is left where it is unless `destroy_workspace` says to take it. A
/// rename takes the whole directory with it, so a source holding one is moved the long way: copied
/// without the data and then removed without it, which leaves the data at the path it had.
///
/// # Errors
///
/// The error the filesystem gave, when the path could not be read, copied, written or removed.
pub fn move_to(from: &Path, to: &Path, destroy_workspace: bool) -> io::Result<()> {
    if !destroy_workspace && (inside_workspace_data(from) || inside_workspace_data(to)) {
        return Ok(());
    }

    if (destroy_workspace || !contains_workspace_data(from)) && std::fs::rename(from, to).is_ok() {
        return Ok(());
    }

    copy_to(from, to, destroy_workspace)?;
    remove_at(from, destroy_workspace)
}

/// Copies a path to another, `to` being the path the copy is to have, a directory and everything
/// under it included.
///
/// A Workspace's `.rola` data is left out unless `destroy_workspace` says to take it, and a source
/// or destination inside one is left alone entirely.
///
/// # Errors
///
/// The error the filesystem gave, when the path could not be read, or a directory under it could not
/// be made or a file under it could not be written.
pub fn copy_to(from: &Path, to: &Path, destroy_workspace: bool) -> io::Result<()> {
    if !destroy_workspace && (inside_workspace_data(from) || inside_workspace_data(to)) {
        return Ok(());
    }

    if std::fs::metadata(from)?.is_dir() {
        copy_tree(from, to, destroy_workspace)
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Removes a path, a directory and everything under it included.
///
/// The kind of the path is read from the link itself rather than from what it points at, so that a
/// symbolic link is unlinked and not followed: removing a link is removing the link, and walking
/// through it would remove whatever it names.
///
/// A Workspace's `.rola` data is left where it is unless `destroy_workspace` says to take it, and a
/// path inside one is left alone entirely. A directory left holding only data stays, since removing
/// it would leave the data with no directory to be in.
///
/// # Errors
///
/// The error the filesystem gave, when the path could not be read or removed.
pub fn remove_at(path: &Path, destroy_workspace: bool) -> io::Result<()> {
    if !destroy_workspace && inside_workspace_data(path) {
        return Ok(());
    }

    if std::fs::symlink_metadata(path)?.is_dir() {
        remove_tree(path, destroy_workspace).map(|_| ())
    } else {
        std::fs::remove_file(path)
    }
}

/// Copies a directory and everything under it, leaving each Workspace's `.rola` data behind.
fn copy_tree(from: &Path, to: &Path, destroy_workspace: bool) -> io::Result<()> {
    std::fs::create_dir_all(to)?;

    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;

        if !destroy_workspace && kind.is_dir() && is_workspace_data_name(&entry.file_name()) {
            continue;
        }

        let under = to.join(entry.file_name());

        if kind.is_dir() {
            copy_tree(&entry.path(), &under, destroy_workspace)?;
        } else {
            std::fs::copy(entry.path(), under)?;
        }
    }

    Ok(())
}

/// Removes a directory and everything under it, leaving each Workspace's `.rola` data behind, and
/// answers whether anything was left.
fn remove_tree(path: &Path, destroy_workspace: bool) -> io::Result<bool> {
    let mut left = false;

    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;

        if !destroy_workspace && kind.is_dir() && is_workspace_data_name(&entry.file_name()) {
            left = true;
            continue;
        }

        if kind.is_dir() {
            left |= remove_tree(&entry.path(), destroy_workspace)?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }

    if left {
        return Ok(true);
    }

    std::fs::remove_dir(path)?;
    Ok(false)
}

/// Whether `name` is the name of a Workspace's data directory.
fn is_workspace_data_name(name: &OsStr) -> bool {
    name == OsStr::new(DATA)
}

/// Whether `path` is a Workspace's data directory of its own.
fn is_workspace_data(path: &Path) -> bool {
    path.file_name().is_some_and(is_workspace_data_name)
        && std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir())
}

/// Whether `path` is a Workspace's data directory or sits inside one.
fn inside_workspace_data(path: &Path) -> bool {
    path.ancestors().any(is_workspace_data)
}

/// Whether the directory at `path` holds a Workspace's data directory anywhere under it.
///
/// A directory that cannot be read answers yes: a move that cannot tell is made the long way, where
/// the reading fails and says why, rather than renamed with data it was to leave behind.
fn contains_workspace_data(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_dir() {
        return false;
    }

    let Ok(entries) = std::fs::read_dir(path) else {
        return true;
    };

    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }

        if is_workspace_data_name(&entry.file_name()) || contains_workspace_data(&entry.path()) {
            return true;
        }
    }

    false
}

/// The Layout a run in a Workspace works in, when it is in one.
///
/// It is the Workspace's own Layout and never a Vault's: a filesystem operation is about the tree, so a
/// run on a Vault, or one whose paths are in no Workspace, has nothing here to keep in step and is
/// left to the filesystem alone.
pub fn working(held: &Workspace) -> Option<Layout> {
    held.layout_if_there().ok().flatten()
}

/// The Workspace `disk` sits in, when it sits in one.
///
/// It is looked for from the path itself and never from where the run was made: a filesystem operation
/// names the paths it works on, and those are what say which tree, if any, it is about. A run made
/// outside every Workspace, or inside another one, still keeps in step the tree its paths are in.
pub fn workspace_of(cwd: &Path, disk: &Path) -> Option<Workspace> {
    locate_workspace(&normalize(&resolve(cwd, disk)))
}

/// The path a move or copy involving a tree would overwrite, when the destination is already taken.
///
/// A place of a tree is taken when the tree's staged structure holds anything there, and any
/// destination is taken when a file, directory or link already sits on disk. A destination path of
/// the Layout whose entry is already named is taken too, so a place of a tree cannot overwrite it.
/// A copy between two paths of the Layout keeps its own replacement rule and answers nothing here.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] when the tree's staged structure cannot be read.
pub fn taken(
    records: &Records,
    places: &Places,
    disk: &Path,
) -> Result<Option<String>, WriteError> {
    if let Position::Entry { tree, path } = &places.to {
        if entry::place_free(&records.scope(), tree, path)?.is_none() {
            return Ok(Some(places.to_path.as_str().to_owned()));
        }
    } else {
        let from_tree = matches!(
            places.from.as_ref().map(|located| &located.position),
            Some(Position::Entry { .. })
        );
        if !from_tree {
            return Ok(None);
        }
        if records.layout().id_of(&places.to_path).is_some() {
            return Ok(Some(places.to_path.as_str().to_owned()));
        }
    }

    if std::fs::symlink_metadata(disk).is_ok() {
        return Ok(Some(places.to_path.as_str().to_owned()));
    }

    Ok(None)
}

/// The Layout paths `disk` is or holds, in the Layout's own order.
///
/// `disk` is read where the run was made, the way `rola track` reads a name; what a Layout names is
/// relative to the Workspace root, so one becomes the other here. Nothing is named for a path outside
/// the root, no Layout names it, and a directory names every path under it, itself included, the
/// Workspace root naming the whole of the work.
pub fn touched(layout: &Layout, root: &Path, cwd: &Path, disk: &Path) -> Vec<LayoutPath> {
    let root = normalize(root);
    let absolute = normalize(&resolve(cwd, disk));

    let Ok(relative) = absolute.strip_prefix(&root) else {
        return Vec::new();
    };

    if absolute.is_dir() {
        let prefix = prefix(relative);

        return layout
            .paths()
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| under(&prefix, path))
            .collect();
    }

    LayoutPath::from_relative(relative)
        .ok()
        .into_iter()
        .collect()
}

/// Where `disk` sits in the Layout, or nothing when it sits outside the Workspace.
pub fn inside(root: &Path, cwd: &Path, disk: &Path) -> Option<String> {
    let root = normalize(root);
    let absolute = normalize(&resolve(cwd, disk));

    absolute.strip_prefix(&root).ok().map(prefix)
}

/// What a filesystem operation keeps in step: the records of the one Workspace both paths are in, and
/// where those paths sit in them.
///
/// A move or a copy is about the Layout's entries, and about the places a tree's staging area holds.
/// Which of the two it is read from the paths, and a run whose paths are in no Workspace, or in two,
/// has neither: the filesystem alone is then what the operation is.
pub struct Read {
    /// The Workspace's records, when it works in a Layout.
    pub records: Option<Records>,
    /// Where the two paths sit, when both are in that Workspace.
    pub places: Option<Places>,
}

impl Read {
    /// Whether a tree holds either end, which is what makes the operation the tree's to record.
    #[must_use]
    pub fn involves_tree(&self) -> bool {
        self.places.as_ref().is_some_and(Places::involves_tree)
    }
}

/// Reads the records and the two positions of an operation naming `verb`.
///
/// # Errors
///
/// Returns the failure to report when the Workspace's records or the source cannot be read, said as
/// the operation the caller named.
pub fn read(
    held: Option<Workspace>,
    from: &Path,
    to: &Path,
    verb: &'static str,
) -> Result<Read, Next> {
    let failed = |error: WriteError| -> Next {
        ErrorFsOpsFailed {
            verb,
            cause: error.to_string(),
        }
        .into()
    };

    let Some(held) = held else {
        return Ok(Read {
            records: None,
            places: None,
        });
    };
    let Some(records) = Records::open(held).map_err(failed)? else {
        return Ok(Read {
            records: None,
            places: None,
        });
    };
    let places = entry::places(&records, from, to).map_err(failed)?;

    Ok(Read {
        records: Some(records),
        places,
    })
}

/// The nested position the source or destination names, when one stands inside a pinned tree.
///
/// A position inside a tree that pins another tree is a place of that pinned version. These
/// operations do not make a version of it, so a move refuses either end and a copy refuses a
/// destination there before any work moves; the position stays where it was and the records too.
#[must_use]
pub fn nested_position(places: &Places) -> Option<String> {
    let source = places
        .from
        .as_ref()
        .and_then(|located| match &located.position {
            entry::Position::Entry { path, .. } if path.contains('/') => Some(path.clone()),
            _ => None,
        });
    let target = match &places.to {
        entry::Position::Entry { path, .. } if path.contains('/') => Some(path.clone()),
        _ => None,
    };

    source.or(target)
}

/// The nested position the destination names, when one stands inside a pinned tree.
#[must_use]
pub fn nested_target(places: &Places) -> Option<String> {
    match &places.to {
        entry::Position::Entry { path, .. } if path.contains('/') => Some(path.clone()),
        _ => None,
    }
}
/// The `Uuid` each of `paths` names, for the paths that name one.
pub fn named(layout: &Layout, paths: &[LayoutPath]) -> Vec<(LayoutPath, Uuid)> {
    paths
        .iter()
        .filter_map(|path| layout.id_of(path).map(|id| (path.clone(), id)))
        .collect()
}

/// The path `moving` has after a move from `from` to `to`, both as Layout paths.
///
/// A move of a directory moves everything under it the same way: what sits below the source keeps its
/// place below the destination.
pub fn moved(from: &str, to: &str, moving: &LayoutPath) -> LayoutPath {
    let rest = moving
        .as_str()
        .strip_prefix(from)
        .map_or("", |rest| rest.trim_start_matches('/'));

    let text = if rest.is_empty() {
        to.to_owned()
    } else if to.is_empty() {
        rest.to_owned()
    } else {
        format!("{to}/{rest}")
    };

    // Joining two names a `LayoutPath` already accepted makes one it accepts, so the fallback is a
    // name that could not be read rather than a refusal the caller would have to carry.
    LayoutPath::new(&text).unwrap_or_else(|_| moving.clone())
}

/// The path `given` names, made absolute against the directory the run was made in.
fn resolve(cwd: &Path, given: &Path) -> PathBuf {
    if given.is_absolute() {
        given.to_path_buf()
    } else {
        cwd.join(given)
    }
}

/// The prefix the paths under `relative` share, or `""` for the Workspace root itself.
fn prefix(relative: &Path) -> String {
    LayoutPath::from_relative(relative)
        .map_or_else(|_| String::new(), |path| path.as_str().to_owned())
}

/// Whether `path` is `prefix`'s path or under it, with `""` naming the whole tree.
fn under(prefix: &str, path: &LayoutPath) -> bool {
    if prefix.is_empty() {
        return true;
    }

    path.as_str() == prefix
        || path
            .as_str()
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Error: a filesystem operation was stopped by what the Layout names.
#[derive(Grouped)]
pub struct ErrorFsOpsBlocked {
    /// The path the operation was about.
    path: String,
    /// Why it was stopped.
    kind: FsOpsBlock,
}

/// The ways the Layout stops a filesystem operation.
pub enum FsOpsBlock {
    /// The destination already names something in this Layout.
    Named,
    /// A variant file would be moved to where no record can say it lies.
    Variant,
    /// A git-rola project already names the destination in its toml or its lock.
    Project,
    /// The destination is outside the git-rola project the source is in.
    Outside,
    /// The destination is the source itself.
    Same,
    /// The destination lies inside the source.
    Inside,
    /// The destination would stop being a tree over work its staging area still holds.
    Staged,
    /// The source holds entries, which a move into a tree does not record yet.
    Holds,
    /// A copy would keep a `Uuid` this Layout already names.
    Uuid,
    /// The destination already holds a file or an entry, which a move or copy does not replace.
    Taken,
}

impl Failure for ErrorFsOpsBlocked {
    fn name(&self) -> &'static str {
        "error_fs_ops_blocked"
    }

    fn reason(&self) -> String {
        let said = match &self.kind {
            FsOpsBlock::Named => t!("fs_ops.err_blocked_named", path = self.path),
            FsOpsBlock::Variant => t!("fs_ops.err_blocked_variant", path = self.path),
            FsOpsBlock::Project => t!("fs_ops.err_blocked_project", path = self.path),
            FsOpsBlock::Outside => t!("fs_ops.err_blocked_outside", path = self.path),
            FsOpsBlock::Same => t!("fs_ops.err_blocked_same", path = self.path),
            FsOpsBlock::Inside => t!("fs_ops.err_blocked_inside", path = self.path),
            FsOpsBlock::Staged => t!("fs_ops.err_blocked_staged", path = self.path),
            FsOpsBlock::Holds => t!("fs_ops.err_blocked_holds", path = self.path),
            FsOpsBlock::Uuid => t!("fs_ops.err_blocked_uuid", path = self.path),
            FsOpsBlock::Taken => t!("fs_ops.err_blocked_taken", path = self.path),
        };

        said.trim().to_string()
    }
}

failure!(ErrorFsOpsBlocked);

/// Error: `--keep-uuid` was given where no tree holds either path.
///
/// A copy forks what it copies, and the fork is a `Uuid` of its own. Keeping the source's is about a
/// place of a tree, which is what a copy can otherwise only duplicate, so a copy between two paths of
/// the Layout has nothing to keep.
#[derive(Grouped)]
pub struct ErrorFsOpsKeepUuid;

impl Failure for ErrorFsOpsKeepUuid {
    fn name(&self) -> &'static str {
        "error_fs_ops_keep_uuid"
    }

    fn reason(&self) -> String {
        t!("fs_ops.err_keep_uuid_outside").trim().to_string()
    }
}

failure!(ErrorFsOpsKeepUuid);

#[renderer(buffer)]
pub fn render_error_fs_ops_keep_uuid(error: ErrorFsOpsKeepUuid, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("fs_ops.err_keep_uuid_help").trim()));
    ec.exit_code = EC_ERR_FS_OPS_ARGUMENT;
}

#[renderer(buffer)]
pub fn render_error_fs_ops_blocked(error: ErrorFsOpsBlocked, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));

    // The two refusals about a path against itself are the paths' alone, so the help that speaks of
    // the Layout would send the reader to the wrong place.
    let help = match &error.kind {
        FsOpsBlock::Same | FsOpsBlock::Inside => t!("fs_ops.err_blocked_self_help"),
        _ => t!("fs_ops.err_blocked_help"),
    };

    r_eprintln!("{}", help_line!(help.trim()));
    ec.exit_code = EC_ERR_FS_OPS_FAILED;
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use librorolala::layout::LayoutPath;

    use super::{
        FsOpsBlock, against_itself, copy_to, destination, move_to, moved, remove_at, under,
    };

    /// A directory of this test's own, emptied first, under the temporary directory.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rola-fs-ops-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");

        dir
    }

    /// A path a Layout would name.
    fn path(text: &str) -> LayoutPath {
        LayoutPath::new(text).expect("a path a Layout could name")
    }

    #[test]
    fn a_move_takes_everything_under_it_to_the_same_place() {
        assert_eq!(moved("d", "e", &path("d/x.txt")).as_str(), "e/x.txt");
        assert_eq!(moved("d", "e", &path("d")).as_str(), "e");
        assert_eq!(
            moved("d/sub", "e", &path("d/sub/y.txt")).as_str(),
            "e/y.txt"
        );
        assert_eq!(moved("d", "", &path("d/x.txt")).as_str(), "x.txt");
    }

    #[test]
    fn what_a_path_is_or_holds_is_named_by_the_prefix_it_shares() {
        assert!(under("", &path("a/b.txt")));
        assert!(under("d", &path("d")));
        assert!(under("d", &path("d/x.txt")));
        assert!(!under("d", &path("dx.txt")));
        assert!(!under("d", &path("e/x.txt")));
    }

    #[test]
    fn a_file_is_moved_under_its_new_name() {
        let dir = scratch("move");
        let from = dir.join("one.txt");
        let to = dir.join("two.txt");
        fs::write(&from, b"hello").expect("a file");

        move_to(&from, &to, false).expect("the move");

        assert!(!from.exists());
        assert_eq!(fs::read(&to).expect("the moved file"), b"hello");
    }

    #[test]
    fn a_directory_is_copied_with_everything_under_it() {
        let dir = scratch("copy");
        let from = dir.join("a");
        fs::create_dir_all(from.join("b")).expect("a tree");
        fs::write(from.join("b/c.txt"), b"deep").expect("a file");

        copy_to(&from, &dir.join("copy"), false).expect("the copy");

        assert_eq!(
            fs::read(dir.join("copy/b/c.txt")).expect("the copied file"),
            b"deep"
        );
        assert!(from.join("b/c.txt").exists(), "the original is left alone");
    }

    #[test]
    fn a_directory_is_removed_with_everything_under_it() {
        let dir = scratch("remove");
        fs::create_dir_all(dir.join("a/b")).expect("a tree");
        fs::write(dir.join("a/b/c.txt"), b"deep").expect("a file");

        remove_at(&dir.join("a"), false).expect("the removal");

        assert!(!dir.join("a").exists());
    }

    /// A Workspace's data directory is left out of a copy unless the run says to take it.
    #[test]
    fn a_workspace_data_directory_is_left_out_of_a_copy() {
        let dir = scratch("copy-data");
        let from = dir.join("a");
        fs::create_dir_all(from.join(".rola/storage")).expect("a data directory");
        fs::write(from.join(".rola/storage/data"), b"kept").expect("its content");
        fs::write(from.join("work.txt"), b"work").expect("work beside it");

        copy_to(&from, &dir.join("copy"), false).expect("the copy");
        assert!(dir.join("copy/work.txt").is_file());
        assert!(!dir.join("copy/.rola").exists());

        copy_to(&from, &dir.join("whole"), true).expect("the whole copy");
        assert_eq!(
            fs::read(dir.join("whole/.rola/storage/data")).expect("the data"),
            b"kept"
        );
    }

    /// A Workspace's data directory stays where it was when the rest of its tree moves away.
    #[test]
    fn a_workspace_data_directory_survives_a_move() {
        let dir = scratch("move-data");
        let from = dir.join("a");
        fs::create_dir_all(from.join(".rola")).expect("a data directory");
        fs::write(from.join(".rola/data"), b"kept").expect("its content");
        fs::write(from.join("work.txt"), b"work").expect("work beside it");

        move_to(&from, &dir.join("moved"), false).expect("the move");

        assert!(dir.join("moved/work.txt").is_file());
        assert!(!dir.join("moved/.rola").exists());
        assert_eq!(
            fs::read(from.join(".rola/data")).expect("the data"),
            b"kept"
        );
        assert!(!from.join("work.txt").exists());
    }

    /// A Workspace's data directory survives a removal, and only the run that allows it takes it.
    #[test]
    fn a_workspace_data_directory_survives_a_removal() {
        let dir = scratch("remove-data");
        let path = dir.join("a");
        fs::create_dir_all(path.join(".rola")).expect("a data directory");
        fs::write(path.join(".rola/data"), b"kept").expect("its content");
        fs::write(path.join("work.txt"), b"work").expect("work beside it");

        remove_at(&path, false).expect("the removal");
        assert!(path.join(".rola/data").is_file());
        assert!(!path.join("work.txt").exists());

        remove_at(&path.join(".rola"), false).expect("the ignored removal");
        assert!(path.join(".rola/data").is_file());

        remove_at(&path.join(".rola"), true).expect("the allowed removal");
        assert!(!path.join(".rola").exists());
    }

    /// A data directory named as the source is not a path a copy or move acts on.
    #[test]
    fn a_workspace_data_directory_is_ignored_as_a_source() {
        let dir = scratch("source-data");
        let data = dir.join(".rola");
        fs::create_dir_all(&data).expect("a data directory");
        fs::write(data.join("one"), b"one").expect("its content");

        copy_to(&data, &dir.join("copy"), false).expect("the copy");
        assert!(!dir.join("copy").exists());

        move_to(&data, &dir.join("moved"), false).expect("the move");
        assert!(data.join("one").is_file());
        assert!(!dir.join("moved").exists());
    }

    #[test]
    fn a_destination_that_names_a_directory_takes_the_source_under_its_own_name() {
        let dir = scratch("destination");
        let into = dir.join("into");
        fs::create_dir_all(&into).expect("a directory to put a path into");
        fs::create_dir_all(dir.join("a")).expect("a directory to put");
        let file = dir.join("one.txt");
        fs::write(&file, b"hello").expect("a file");

        assert_eq!(destination(&file, &into), into.join("one.txt"));
        assert_eq!(destination(&dir.join("a"), &into), into.join("a"));
        assert_eq!(
            destination(&file, &dir.join("two.txt")),
            dir.join("two.txt")
        );
        assert_eq!(
            destination(&file, &dir.join("nothing")),
            dir.join("nothing")
        );
    }

    #[test]
    fn a_path_is_refused_against_itself() {
        let dir = scratch("itself");
        fs::create_dir_all(dir.join("a/b")).expect("a tree");
        let file = dir.join("a/x.txt");
        fs::write(&file, b"x").expect("a file");

        assert!(matches!(
            against_itself(&dir.join("a"), &dir.join("a")),
            Some(FsOpsBlock::Same)
        ));
        assert!(matches!(
            against_itself(&file, &file),
            Some(FsOpsBlock::Same)
        ));
        assert!(matches!(
            against_itself(&dir.join("a"), &dir.join("a/b")),
            Some(FsOpsBlock::Inside)
        ));

        // A sibling whose name begins with the source's is not under it.
        assert!(against_itself(&dir.join("a"), &dir.join("ab")).is_none());
        assert!(against_itself(&file, &dir.join("a/y.txt")).is_none());
    }

    #[test]
    fn an_operation_on_a_path_that_is_not_there_says_so() {
        let dir = scratch("missing");

        assert!(move_to(&dir.join("nothing"), &dir.join("elsewhere"), false).is_err());
        assert!(copy_to(&dir.join("nothing"), &dir.join("elsewhere"), false).is_err());
        assert!(remove_at(&dir.join("nothing"), false).is_err());
    }
}
