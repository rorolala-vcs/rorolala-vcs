//! The `rola fs-ops cp` command: put a copy of a path at another.

// What a copy is about, the two paths, the Workspace each sits in, the entries it forks, the places
// it writes into a tree's staging area, and the tree ids it rewrites, is read in one place, so the
// order the filesystem and the records are kept in step reads off the handler rather than being
// assembled from helpers. The handler is long because it is that order.
#![allow(clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use librorolala::layout::{EntryKind, Layout, LayoutPath, MutableData};
use librorolala::tree as rola_tree;
use librorolala::write::entry::{self, Located, Places, Position, Records};
use librorolala::write::{FileStates, Journal, LayoutSnapshot, StagingSnapshot};
use mingling::{
    Grouped, Routable, ShellContext, Suggest,
    consts::UNMATCHED,
    macros::{buffer, chain, command, completion, help, metadata, r_eprintln, routeify, suggest},
    metadata::Description,
    picker::{EntryPicker, value::Flag},
    res::ResExitCode,
};
use rorolala_utils_cli_theme::trd;
use rorolala_utils_location::Locate as _;
use rorolala_utils_location::normalize;
use rust_i18n::t;
use uuid::Uuid;

use crate::Next;
use crate::cmd_fs_ops::{
    self, ARG_ALLOW_DESTROY_WORKSPACE, ARG_KEEP_UUID, ErrorFsOpsArguments, ErrorFsOpsBlocked,
    ErrorFsOpsFailed, ErrorFsOpsKeepUuid, FsOpsBlock, ResultFsOps,
};
use crate::complete::{strip_written, typing_flag};
use crate::exit_codes::EC_HELP;
use crate::path_arg::{ARG_PATH, raw_path};

#[help(buffer)]
pub fn help_fs_ops_cp(_: EntryFsOpsCp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("fs_ops.cp_help"), "rola fs-ops")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryFsOpsCp)]
pub fn desc_fs_ops_cp() -> Description {
    t!("fs_ops.cp_description").to_string().into()
}

/// Completes what `rola fs-ops cp` can be given next.
///
/// Both words name where something sits, so the filesystem answers them; there are no flags to
/// offer.
#[completion(EntryFsOpsCp)]
pub fn complete_fs_ops_cp(ctx: ShellContext) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_ALLOW_DESTROY_WORKSPACE: t!("fs_ops.complete.allow_destroy_workspace"),
                ARG_KEEP_UUID: t!("fs_ops.complete.keep_uuid"),
            },
        );
    }

    Suggest::file_comp()
}

/// Copies `FROM` to `TO`, `FROM` being left where it is.
///
/// A `TO` that names a directory is the directory the copy is put into, under the name the source
/// already has, so `cp a.psd ok` leaves it at `ok/a.psd`. Any other `TO` is the path the copy is to
/// have, and what a name already taken there means was settled before this is called. Either path
/// may name a file or a directory, and copying a directory copies everything under it, content and
/// structure, which is all that is claimed: permissions, ownership and times are the destination's
/// own, as the system gives them for anything newly written.
///
/// A copy inside one Workspace keeps that Workspace's Layout in step: an entry the copy takes in is
/// forked at the destination path with a new `Uuid` and the source's own version, so the copy shares
/// the version and the history and is a separate entry. A copied tree's `.rola-tree/id` is written
/// with the fork's `Uuid`, or with a fresh one when the tree is marked but the Layout does not name
/// it. A copy between two paths of the Layout replaces the entry the destination path names. A copy in a
/// git-rola project, or one that leaves the Workspace, changes no Layout, and the filesystem alone
/// is then what the operation is.
///
/// # Errors
///
/// Renders [`ErrorFsOpsArguments`] when both paths were not named, [`ErrorFsOpsBlocked`] when the
/// destination is the source or lies inside it, and [`ErrorFsOpsFailed`] when the filesystem, a
/// copied tree's id or the Layout refused the work. A Workspace's `.rola` data is left out unless
/// `--allow-destroy-workspace` says to take it.
#[command(node = "fs-ops.cp")]
pub fn fs_ops_cp(args: EntryFsOpsCp) -> Next {
    let picked = args
        .pick_or_route(ARG_PATH, || {
            ErrorFsOpsArguments {
                verb: "cp",
                needs_to: true,
            }
            .to_chain()
        })
        .pick_or_route(ARG_PATH, || {
            ErrorFsOpsArguments {
                verb: "cp",
                needs_to: true,
            }
            .to_chain()
        })
        .pick(ARG_ALLOW_DESTROY_WORKSPACE)
        .pick(ARG_KEEP_UUID)
        .pick(&UNMATCHED)
        .to_result();
    let (from, to, allow_destroy_workspace, keep_uuid, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "fs-ops cp") {
        return next;
    }

    StateFsOpsCp {
        from: raw_path(from),
        to: raw_path(to),
        allow_destroy_workspace: matches!(allow_destroy_workspace, Flag::Active),
        keep_uuid: matches!(keep_uuid, Flag::Active),
    }
    .into()
}

/// The state of copying one path to another.
#[derive(Grouped)]
pub struct StateFsOpsCp {
    /// What is being copied.
    from: PathBuf,
    /// Where the copy is being put.
    to: PathBuf,
    /// Whether a Workspace's `.rola` data may be taken with the copy.
    allow_destroy_workspace: bool,
    /// Whether the copy keeps the `Uuid` of what it copies.
    keep_uuid: bool,
}

#[chain(routeify)]
pub fn handle_fs_ops_cp(state: StateFsOpsCp) -> Next {
    // Taken apart rather than borrowed from, so that the state is consumed rather than only read.
    let StateFsOpsCp {
        from,
        to,
        allow_destroy_workspace,
        keep_uuid,
    } = state;

    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            return ErrorFsOpsFailed {
                verb: "cp",
                cause: error.to_string(),
            }
            .into();
        }
    };

    // The paths as the caller gave them, before a destination that names a directory is read as the
    // place the source is put into. Settling it here is what keeps the filesystem from answering: a
    // copy refuses a directory with a word about permissions.
    let from = whole(&cwd, &from);
    let asked = whole(&cwd, &to);
    let to = cmd_fs_ops::destination(&from, &asked);

    // A copy that writes into what it is reading, or onto the file it reads, would take the source
    // apart while copying it. The Desktop refuses it before calling, and the command does too.
    if let Some(kind) = cmd_fs_ops::against_itself(&from, &to) {
        return ErrorFsOpsBlocked {
            path: to.display().to_string(),
            kind,
        }
        .into();
    }

    // The Workspace each path sits in, looked for from the paths themselves and never from where the
    // run was made. Only one Workspace changes here: a copy that crosses Workspaces, or enters or
    // leaves one, is the filesystem's alone. A git-rola project keeps its record in `rola.toml` and
    // `rola.lock`, which a copy does not change, so a source inside one never forks a Layout.
    let source = cmd_fs_ops::workspace_of(&cwd, &from);
    let target = cmd_fs_ops::workspace_of(&cwd, &to);
    let same = source
        .as_ref()
        .zip(target.as_ref())
        .is_some_and(|(source, target)| source.get_root() == target.get_root());

    // What the copy keeps in step, and whether a tree holds one end of it.
    let read = cmd_fs_ops::read(source.clone().filter(|_| same), &from, &to, "cp")?;
    let records = read.records.as_ref();
    let places = read.places.as_ref();
    let tree_copy = read.involves_tree();

    // `--keep-uuid` is about a place of a tree, which is what has a `Uuid` to keep that a copy would
    // otherwise fork. Two paths of the Layout are a copy of one entry into another, which a kept id
    // would leave as the same entry twice.
    if keep_uuid && !tree_copy {
        return ErrorFsOpsKeepUuid.into();
    }

    // A copy that lands inside a tree pinning another tree is that pinned version's work; writing
    // it needs a version of the pinned tree, which this operation does not make. Refuse it before
    // the copy is written, so no file or record is left half made.
    if let Some(places) = places
        && let Some(path) = cmd_fs_ops::nested_target(places)
    {
        return ErrorFsOpsFailed {
            verb: "cp",
            cause: format!(
                "{path}: the position is held inside a tree this run does not make a version of"
            ),
        }
        .into();
    }

    // A destination already holding a file or an entry is refused well before the disk changes, so
    // neither the work nor the staged record of a tree is overwritten.
    if let (Some(records), Some(places)) = (records, places)
        && tree_copy
    {
        match cmd_fs_ops::taken(records, places, &to) {
            Ok(Some(path)) => {
                return ErrorFsOpsBlocked {
                    path,
                    kind: FsOpsBlock::Taken,
                }
                .into();
            }
            Ok(None) => {}
            Err(error) => {
                return ErrorFsOpsFailed {
                    verb: "cp",
                    cause: error.to_string(),
                }
                .into();
            }
        }
    }

    let plan = if same && !tree_copy && cmd_fs_ops::git_rola::project_of(&from).is_none() {
        records.and_then(|records| plan_cp(records, &cwd, &from, &to))
    } else {
        None
    };

    // What the copy is what `rola undo` reverses. The Layout is read before the forks are written down,
    // and the files before the copy writes them: a file the copy lands on may hold content a version
    // does not, and only reading it here can say what it was.
    let mut journal = source
        .as_ref()
        .filter(|_| same)
        .map(|held| Journal::open(held, "fs-ops cp"));
    let trees_before = records
        .filter(|_| journal.is_some())
        .map(|records| StagingSnapshot::capture(records.root(), records.layout()));
    let before = plan.as_ref().map(|plan| LayoutSnapshot::of(plan.layout));
    let files = plan.as_ref().map_or_else(
        || same.then(|| FileStates::read(&to)),
        |plan| Some(FileStates::of(plan.destinations())),
    );

    // The filesystem first, since that is what was asked for, and the Layout follows it. A Layout
    // that could not be written leaves the two disagreeing, which is what `rola align` settles
    // rather than something this run can put back.
    if let Err(error) = cmd_fs_ops::copy_to(&from, &to, allow_destroy_workspace) {
        return ErrorFsOpsFailed {
            verb: "cp",
            cause: error.to_string(),
        }
        .into();
    }

    // Every marked tree in the copy is given an id of its own before the Layout is written, so the
    // Layout never names a tree whose mark still carries the original's id. The fork's id is used
    // where the Layout names the tree; a marked tree the Layout does not name gets a fresh one,
    // when its mark already carries an id to replace.
    let forks = plan.as_ref().map_or_default(CpPlan::fork_trees);
    let root = plan.as_ref().map(|plan| plan.root.as_path());

    // A copy that lands as a place of a tree is content of that tree rather than a tree of its own,
    // so it keeps no mark: what it carried is taken off below, and the marks under the content are
    // other trees of the work, which are left as they are.
    if !tree_copy && let Err(error) = rekey_trees(root, &to, &forks) {
        return ErrorFsOpsFailed {
            verb: "cp",
            cause: error.to_string(),
        }
        .into();
    }

    if let (Some(records), Some(places)) = (records, places)
        && tree_copy
        && let Err(next) = write_place(records, places, keep_uuid, &to)
    {
        return next;
    }

    if let Some(plan) = plan.as_ref()
        && let Err(next) = record(plan)
    {
        return next;
    }

    if let Some(journal) = journal.as_mut() {
        if let Some(files) = &files {
            files.record(journal);
        }

        if let (Some(before), Some(plan)) = (before.as_ref(), plan.as_ref()) {
            before.record(&LayoutSnapshot::of(plan.layout), journal);
        }

        if let (Some(before), Some(records)) = (trees_before.as_ref(), records) {
            before.record_changes(records.root(), records.layout(), journal);
        }
    }

    if let Some(journal) = journal
        && let Err(error) = journal.finish()
    {
        return ErrorFsOpsFailed {
            verb: "cp",
            cause: error.to_string(),
        }
        .into();
    }

    ResultFsOps {
        verb: "cp",
        from: from.display().to_string(),
        to: Some(to.display().to_string()),
    }
    .into()
}

/// What the copy is about in the Layout being worked in.
struct CpPlan<'a> {
    /// The root of the Workspace the Layout belongs to.
    root: PathBuf,
    /// The Layout being worked in.
    layout: &'a Layout,
    /// The entries the copy makes, one for each tracked entry it takes in.
    forks: Vec<Fork>,
    /// The entries the copy lands on, which no longer describe what those paths hold.
    dropped: BTreeSet<Uuid>,
}

impl CpPlan<'_> {
    /// The tree forks by the path they land on, so a copied mark can be written with its own id.
    fn fork_trees(&self) -> BTreeMap<String, Uuid> {
        self.forks
            .iter()
            .filter(|fork| fork.data.kind() == EntryKind::Tree)
            .map(|fork| (fork.dest.as_str().to_owned(), fork.id))
            .collect()
    }

    /// The files the copy writes or replaces, so what they held can be read before and after.
    fn destinations(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self
            .forks
            .iter()
            .map(|fork| self.root.join(fork.dest.as_str()))
            .collect();

        for (path, id) in self.layout.paths() {
            if self.dropped.contains(&id) {
                paths.push(self.root.join(path.as_str()));
            }
        }

        paths
    }
}

/// One entry the copy makes: the entry it comes from, the path it lands on, and its new id.
struct Fork {
    /// The path the Layout names the source by.
    source: LayoutPath,
    /// The path the copy lands on in the Layout.
    dest: LayoutPath,
    /// The id the copy is given.
    id: Uuid,
    /// What the source entry holds, kept as it is so the two share the version.
    data: MutableData,
}

/// What the copy is about in the Layout being worked in, when there is anything to keep in step.
///
/// Nothing is returned for a copy whose Layout names nothing it takes in and whose destination names
/// nothing it lands on: the filesystem alone is then what the operation is.
fn plan_cp<'a>(records: &'a Records, cwd: &Path, from: &Path, to: &Path) -> Option<CpPlan<'a>> {
    let layout = records.layout();
    let root = records.root();
    let source = cmd_fs_ops::inside(root, cwd, from)?;
    let target = cmd_fs_ops::inside(root, cwd, to)?;

    let named = cmd_fs_ops::named(layout, &cmd_fs_ops::touched(layout, root, cwd, from));

    let mut forks = Vec::new();
    for (path, id) in named {
        // A path that names no entry, an orphan, has nothing to fork; the copy is then plain.
        let Some(data) = layout.entry(id) else {
            continue;
        };

        let dest = cmd_fs_ops::moved(&source, &target, &path);
        forks.push(Fork {
            source: path,
            dest,
            id: Uuid::new_v4(),
            data,
        });
    }

    let fork_dests: BTreeSet<String> = forks
        .iter()
        .map(|fork| fork.dest.as_str().to_owned())
        .collect();

    let mut dropped = BTreeSet::new();
    for (path, old) in layout.paths() {
        if !cmd_fs_ops::under(&target, &path) {
            continue;
        }

        if fork_dests.contains(path.as_str()) {
            dropped.insert(old);

            continue;
        }

        // The copy writes over this destination path, so the entry there no longer describes what
        // it holds. A destination path the source does not write over is left as it is.
        let mirrored = cmd_fs_ops::moved(&target, &source, &path);

        if root.join(mirrored.to_path_buf()).exists() {
            dropped.insert(old);
        }
    }

    if forks.is_empty() && dropped.is_empty() {
        return None;
    }

    Some(CpPlan {
        root: root.to_path_buf(),
        layout,
        forks,
        dropped,
    })
}

/// Writes the forks down and remembers the edit state each file copy carries.
fn record(plan: &CpPlan<'_>) -> Result<(), Next> {
    let mut batch = plan.layout.batch();

    for id in &plan.dropped {
        if let Err(error) = batch.remove_entry(*id) {
            return Err(crate::layout::failed(&error));
        }
    }

    for fork in &plan.forks {
        if let Err(error) = batch.create_file(fork.id, fork.data.clone(), &fork.dest) {
            return Err(crate::layout::failed(&error));
        }
    }

    if let Err(error) = batch.commit() {
        return Err(crate::layout::failed(&error));
    }

    for fork in &plan.forks {
        if fork.data.kind() != EntryKind::File {
            continue;
        }

        if let Err(error) = librorolala::workspace_analyze::remember_copied(
            &plan.root,
            plan.layout,
            &fork.source,
            &fork.dest,
        ) {
            return Err(ErrorFsOpsFailed {
                verb: "cp",
                cause: error.to_string(),
            }
            .into());
        }
    }

    Ok(())
}

/// Writes the copy down where a tree holds one end of it.
///
/// A place of a tree is the tree's staging area, and a path of the Layout is the Layout's, so the copy
/// is written into whichever holds the destination. The `Uuid` is the source's when the run asked to
/// keep it and a fresh one otherwise, since a copy is another entry rather than the same one twice.
///
/// The mark follows the content: a copied tree that lands as a place of another tree stops being a
/// tree of its own, and a place that pinned a tree leaves a mark behind when it becomes a path of the
/// Layout.
fn write_place(records: &Records, places: &Places, keep_uuid: bool, to: &Path) -> Result<(), Next> {
    let scope = records.scope();

    // A path the records do not hold is not a place: a plain file inside a tree becomes one through
    // `tree add` or `track`, and this operation is the filesystem's alone.
    let Some(copied) = &places.from else {
        return Ok(());
    };

    let id = if keep_uuid { copied.id } else { Uuid::new_v4() };

    // A path of the Layout the copy lands on stops describing what it holds, since the copy wrote
    // over it. A kept `Uuid` the Layout already names is refused: a copy cannot leave the same entry
    // at two paths, which is what keeping an id the Layout holds would do.
    if let Position::Layout(path) = &places.to {
        if keep_uuid && records.layout().entry(id).is_some() {
            return Err(ErrorFsOpsBlocked {
                path: path.as_str().to_owned(),
                kind: FsOpsBlock::Uuid,
            }
            .into());
        }

        if let Some(dropped) = records.layout().id_of(path)
            && let Err(error) = records.layout().remove_entry(dropped)
        {
            return Err(crate::layout::failed(&error));
        }
    }

    if let Err(error) = entry::create(
        &scope,
        &Located {
            id,
            data: copied.data.clone(),
            position: places.to.clone(),
        },
    ) {
        return Err(ErrorFsOpsFailed {
            verb: "cp",
            cause: error.to_string(),
        }
        .into());
    }

    // A position pinning a tree is a directory of content either way; what says whether it is a tree
    // of its own is the mark it carries.
    let marked = if matches!(places.to, Position::Entry { .. }) {
        entry::unmark_tree(to)
    } else if copied.data.kind() == EntryKind::Tree {
        entry::mark_tree(&scope, to, id, &copied.data)
    } else {
        Ok(())
    };

    if let Err(error) = marked {
        return Err(ErrorFsOpsFailed {
            verb: "cp",
            cause: error.to_string(),
        }
        .into());
    }

    Ok(())
}

/// Gives every marked tree in the copy an id of its own.
///
/// A copy of a tree is another tree, so the copy's mark is written with the id the Layout will name
/// it by, or with a fresh id when the Layout does not name it. A mark that carries no id has nothing
/// to collide, so it is left without one. What is walked is the copy, never the source.
fn rekey_trees(
    root: Option<&Path>,
    copy: &Path,
    forks: &BTreeMap<String, Uuid>,
) -> std::io::Result<()> {
    if !copy.is_dir() {
        return Ok(());
    }

    rekey_at(root, copy, forks)
}

/// Gives the marked tree at `at` an id of its own, and every marked tree under it one too.
fn rekey_at(root: Option<&Path>, at: &Path, forks: &BTreeMap<String, Uuid>) -> std::io::Result<()> {
    let mark = at.join(rola_tree::consts::MARK);

    if mark.is_dir() {
        let named = root
            .and_then(|root| at.strip_prefix(root).ok())
            .map(cmd_fs_ops::prefix)
            .and_then(|path| forks.get(&path).copied());

        if let Some(id) = named {
            rola_tree::rekey(at, id).map_err(|error| std::io::Error::other(error.to_string()))?;
        } else if mark.join(rola_tree::consts::ENTRY_ID).exists() {
            rola_tree::rekey(at, Uuid::new_v4())
                .map_err(|error| std::io::Error::other(error.to_string()))?;
        }
    }

    for entry in std::fs::read_dir(at)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();

        if name.as_ref() == rola_tree::consts::MARK || name.as_ref() == rola_tree::consts::DATA {
            continue;
        }

        if entry.file_type()?.is_dir() {
            rekey_at(root, &entry.path(), forks)?;
        }
    }

    Ok(())
}

/// The whole of a path, so that a relative name is read where the run was made.
fn whole(cwd: &Path, path: &Path) -> PathBuf {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };

    normalize(&path)
}
