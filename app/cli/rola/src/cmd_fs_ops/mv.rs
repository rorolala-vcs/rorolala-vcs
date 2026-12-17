//! The `rola fs-ops mv` command: put a path at another.

// What a move is about, the two paths, the Workspace each sits in, the entries it renames, and the
// merge a variant file carries with it, is read in one place, so the order the two are kept in step
// reads off the handler rather than being assembled from helpers.
#![allow(clippy::too_many_lines)]

use std::path::{Path, PathBuf};

use librorolala::layout::{EntryKind, Layout, LayoutPath};
use librorolala::tree as rola_tree;
use librorolala::workspace::{Merging, Workspace};
use librorolala::write::entry::{self, Located, Places, Position, Records};
use librorolala::write::{Effect, Journal, LayoutSnapshot, StagingSnapshot};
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
    self, ARG_ALLOW_DESTROY_WORKSPACE, ErrorFsOpsArguments, ErrorFsOpsBlocked, ErrorFsOpsFailed,
    FsOpsBlock, ResultFsOps,
};
use crate::complete::{strip_written, typing_flag};
use crate::exit_codes::EC_HELP;
use crate::path_arg::{ARG_PATH, raw_path};

#[help(buffer)]
pub fn help_fs_ops_mv(_: EntryFsOpsMv, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("fs_ops.mv_help"), "rola fs-ops")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryFsOpsMv)]
pub fn desc_fs_ops_mv() -> Description {
    t!("fs_ops.mv_description").to_string().into()
}

/// Completes what `rola fs-ops mv` can be given next.
///
/// Both words name where something sits, so the filesystem answers them; there are no flags to
/// offer.
#[completion(EntryFsOpsMv)]
pub fn complete_fs_ops_mv(ctx: ShellContext) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_ALLOW_DESTROY_WORKSPACE: t!("fs_ops.complete.allow_destroy_workspace"),
            },
        );
    }

    Suggest::file_comp()
}

/// Puts `FROM` at `TO`.
///
/// A `TO` that names a directory is the directory the thing is put into, under the name it already
/// has, so `mv a.psd ok` leaves it at `ok/a.psd`. Any other `TO` is the path the thing is to have,
/// and what a name already taken there means was settled before this is called. Either path may
/// name a file or a directory, and moving a directory moves everything under it.
///
/// Who holds the entry upstream is not read: a move is about this tree, and the Vault's Layout goes on
/// naming what it named until the change is recorded and sent up.
///
/// # Errors
///
/// Renders [`ErrorFsOpsArguments`] when both paths were not named, [`ErrorFsOpsBlocked`] when the
/// destination is the source or lies inside it, when it already names something in the Layout being
/// worked in, or when a variant file would be moved to a place no merge can record, and
/// [`ErrorFsOpsFailed`] when the filesystem refused the move. A Workspace's `.rola` data stays where
/// it is unless `--allow-destroy-workspace` says to take it.
#[command(node = "fs-ops.mv")]
pub fn fs_ops_mv(args: EntryFsOpsMv) -> Next {
    let picked = args
        .pick_or_route(ARG_PATH, || {
            ErrorFsOpsArguments {
                verb: "mv",
                needs_to: true,
            }
            .to_chain()
        })
        .pick_or_route(ARG_PATH, || {
            ErrorFsOpsArguments {
                verb: "mv",
                needs_to: true,
            }
            .to_chain()
        })
        .pick(ARG_ALLOW_DESTROY_WORKSPACE)
        .pick(&UNMATCHED)
        .to_result();
    let (from, to, allow_destroy_workspace, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "fs-ops mv") {
        return next;
    }

    StateFsOpsMv {
        from: raw_path(from),
        to: raw_path(to),
        allow_destroy_workspace: matches!(allow_destroy_workspace, Flag::Active),
    }
    .into()
}

/// The state of moving one path to another.
#[derive(Grouped)]
pub struct StateFsOpsMv {
    /// What is being moved.
    from: PathBuf,
    /// Where it is being put.
    to: PathBuf,
    /// Whether a Workspace's `.rola` data may be taken with the move.
    allow_destroy_workspace: bool,
}

#[chain(routeify)]
pub fn handle_fs_ops_mv(state: StateFsOpsMv) -> Next {
    // Taken apart rather than borrowed from, so that the state is consumed rather than only read: what the
    // operation needs is the two paths, and keeping the whole of a state alive for them would be keeping
    // more than it is used.
    let StateFsOpsMv {
        from,
        to,
        allow_destroy_workspace,
    } = state;

    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            return ErrorFsOpsFailed {
                verb: "mv",
                cause: error.to_string(),
            }
            .into();
        }
    };

    // The paths as the caller gave them, before a destination that names a directory is read as the
    // place the source is put into. Settling it here is what keeps the filesystem from answering: a
    // rename, and the copy it falls back to, refuse a directory with a word about permissions.
    let from = whole(&cwd, &from);
    let asked = whole(&cwd, &to);
    let to = cmd_fs_ops::destination(&from, &asked);

    // A path put onto itself changes nothing, and one put into the directory it holds is read while
    // it is written: the copy a rename falls back to would follow it until the stack runs out.
    if let Some(kind) = cmd_fs_ops::against_itself(&from, &to) {
        return ErrorFsOpsBlocked {
            path: to.display().to_string(),
            kind,
        }
        .into();
    }

    // A git-rola project keeps its record in `rola.toml` and `rola.lock` rather than in a Workspace
    // Layout, so a move inside one changes those two files instead of the Layout below. The move is
    // still where an entry lies rather than what it holds, which is why the lock keeps its content
    // hash and kind. The plan is worked out before anything moves, so a record this build cannot
    // read is a refusal rather than a move half made.
    if let Some(root) = cmd_fs_ops::git_rola::project_of(&from) {
        if !to.starts_with(&root) {
            return ErrorFsOpsBlocked {
                path: to.display().to_string(),
                kind: FsOpsBlock::Outside,
            }
            .into();
        }

        let from_text = cmd_fs_ops::git_rola::relative(&root, &from);
        let to_text = cmd_fs_ops::git_rola::relative(&root, &to);

        match cmd_fs_ops::git_rola::taken(&root, &to_text) {
            Ok(true) => {
                return ErrorFsOpsBlocked {
                    path: to.display().to_string(),
                    kind: FsOpsBlock::Project,
                }
                .into();
            }
            Ok(false) => {}
            Err(failed) => return cmd_fs_ops::failed_record("mv", &failed),
        }

        let planned = match cmd_fs_ops::git_rola::plan(&root, &from_text, &to_text) {
            Ok(planned) => planned,
            Err(failed) => return cmd_fs_ops::failed_record("mv", &failed),
        };

        if let Err(error) = cmd_fs_ops::move_to(&from, &to, allow_destroy_workspace) {
            return ErrorFsOpsFailed {
                verb: "mv",
                cause: error.to_string(),
            }
            .into();
        }

        if let Err(failed) = cmd_fs_ops::git_rola::commit(planned) {
            return cmd_fs_ops::failed_record("mv", &failed);
        }

        return ResultFsOps {
            verb: "mv",
            from: from.display().to_string(),
            to: Some(to.display().to_string()),
        }
        .into();
    }

    // The Workspace each path sits in, looked for from the paths themselves and never from where the
    // run was made: a run made outside any Workspace still keeps the tree its paths are in step. What
    // the move changes is the source's Layout, and the two being the same Workspace is what says the
    // paths stay in it, so the entries are renamed rather than let go of.
    let source = cmd_fs_ops::workspace_of(&cwd, &from);
    let target = cmd_fs_ops::workspace_of(&cwd, &to);
    let same = source
        .as_ref()
        .zip(target.as_ref())
        .is_some_and(|(source, target)| source.get_root() == target.get_root());

    // A variant file is not a path the Layout names, so it is no part of the plan below. Moving one
    // keeps its merge: what is written down is the place it now lies at, relative to the file it is
    // for.
    let variant_place = match &source {
        Some(held) => match plan_variant_mv(held, &cwd, &from, &to, same) {
            Ok(place) => place,
            Err(next) => return next,
        },
        None => None,
    };

    // What the move keeps in step, and whether a tree holds one end of it.
    let read = cmd_fs_ops::read(source.clone().filter(|_| same), &from, &to, "mv")?;
    let records = read.records.as_ref();
    let places = read.places.as_ref();
    let tree_move = read.involves_tree();

    // A tree holds one end of the move, so the move is the tree's to record and the Layout has
    // nothing of its own to move. A directory that was a tree of its own stops being one when it
    // becomes a place of another, and a directory of entries has no place per file to write.
    // A place inside a tree that pins another tree is that pinned version's work; moving it needs
    // a version of the pinned tree, which this operation does not make. Refuse both ends before
    // anything on disk or in the records changes.
    if let (Some(_records), Some(places)) = (records, places)
        && let Some(path) = cmd_fs_ops::nested_position(places)
    {
        return ErrorFsOpsFailed {
            verb: "mv",
            cause: format!(
                "{path}: the position is held inside a tree this run does not make a version of"
            ),
        }
        .into();
    }

    if let (Some(records), Some(places)) = (records, places)
        && let Some(next) = refuse_unrecorded(records, places, &cwd, &from)
    {
        return next;
    }

    // A destination this Layout already names is refused before anything moves: a place of a tree
    // there would be the second record of one path, and only one of them describes the work.
    if let (Some(records), Some(places)) = (records, places)
        && tree_move
        && records.layout().id_of(&places.to_path).is_some()
    {
        return ErrorFsOpsBlocked {
            path: places.to_path.as_str().to_owned(),
            kind: FsOpsBlock::Named,
        }
        .into();
    }

    // A destination already holding a file or an entry is refused well before the disk changes, so
    // neither the work nor the staged record of a tree is overwritten.
    if let (Some(records), Some(places)) = (records, places)
        && tree_move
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
                    verb: "mv",
                    cause: error.to_string(),
                }
                .into();
            }
        }
    }

    let plan = if tree_move {
        None
    } else {
        records
            .as_ref()
            .and_then(|records| plan_mv(records, &cwd, &from, &to, same))
    };
    let mut journal = source.as_ref().map(|held| Journal::open(held, "fs-ops mv"));
    let trees_before = records
        .filter(|_| journal.is_some())
        .map(|records| StagingSnapshot::capture(records.root(), records.layout()));
    let before = plan.as_ref().map(|plan| LayoutSnapshot::of(plan.layout));

    // A destination that already names an entry is refused before anything moves: a move that took it
    // would leave two names for one path, which is the replacement the caller settled being made where
    // the Layout cannot hold it. Who holds an entry upstream is deliberately not read: a move is about
    // this tree, and what the Vault's Layout names is changed by recording and sending the change up
    // rather than by a path being put somewhere else (see `cmd_fs_ops`). A move that lands outside the
    // Workspace has no destination in this Layout at all, which is what the pattern leaves out.
    if let Some(MovePlan {
        layout,
        named,
        source,
        target: Some(target),
        ..
    }) = &plan
    {
        for (path, _) in named {
            let moved = cmd_fs_ops::moved(source, target, path);

            if moved != *path && layout.id_of(&moved).is_some() {
                return ErrorFsOpsBlocked {
                    path: moved.as_str().to_owned(),
                    kind: FsOpsBlock::Named,
                }
                .into();
            }
        }
    }

    // The filesystem first, since that is what was asked for, and the records follow it. A record
    // that could not be written leaves the two disagreeing, which is what `rola align` settles rather
    // than something this run can put back.
    if let Err(error) = cmd_fs_ops::move_to(&from, &to, allow_destroy_workspace) {
        return ErrorFsOpsFailed {
            verb: "mv",
            cause: error.to_string(),
        }
        .into();
    }

    if let Some(journal) = journal.as_mut() {
        journal.record(Effect::FileMoved {
            from: from.display().to_string(),
            to: to.display().to_string(),
        });
    }

    // A moved variant file is written down where it now lies, so the merge is not left looking for it
    // where the convention used to put it.
    if let Some((waiting, place)) = variant_place
        && let Some(held) = &source
    {
        let mut merging = Merging::read(held.get_root());

        if merging.relocate(waiting, Some(place))
            && let Err(error) = merging.write(held.get_root())
        {
            return ErrorFsOpsFailed {
                verb: "mv",
                cause: error.to_string(),
            }
            .into();
        }
    }

    if let (Some(records), Some(places)) = (records, places)
        && tree_move
        && let Err(next) = write_place(records, places, &to)
    {
        return next;
    }

    if let Some(plan) = plan {
        // A file a variant is waiting for takes that variant file with it, since both lie in the
        // same place by the convention; the merge is work in this tree and moves with it.
        let merging = Merging::read(plan.root);

        for (path, id) in plan.named {
            // A move out of the Workspace leaves the Layout naming a path that is not there, so the
            // entry is let go of instead: what left is not something this Layout still holds.
            let outcome = plan.target.as_ref().map_or_else(
                || plan.layout.remove_entry(id).map(|()| None),
                |target| {
                    let moved = cmd_fs_ops::moved(&plan.source, target, &path);

                    plan.layout.move_path(&path, &moved).map(|()| Some(moved))
                },
            );

            match outcome {
                Ok(Some(moved)) => {
                    if let Err(error) = merging.follow(plan.root, id, &path, &moved) {
                        return ErrorFsOpsFailed {
                            verb: "mv",
                            cause: error.to_string(),
                        }
                        .into();
                    }

                    if let Err(next) = remember(plan.layout, plan.root, &path, &moved) {
                        return next;
                    }
                }
                Ok(None) => {}
                Err(error) => return crate::layout::failed(&error),
            }
        }

        if let (Some(before), Some(journal)) = (before.as_ref(), journal.as_mut()) {
            let after = LayoutSnapshot::of(plan.layout);
            before.record(&after, journal);
        }
    }

    if let (Some(journal), Some(trees_before), Some(records)) =
        (journal.as_mut(), trees_before.as_ref(), records)
    {
        trees_before.record_changes(records.root(), records.layout(), journal);
    }

    if let Some(journal) = journal
        && let Err(error) = journal.finish()
    {
        return ErrorFsOpsFailed {
            verb: "mv",
            cause: error.to_string(),
        }
        .into();
    }

    ResultFsOps {
        verb: "mv",
        from: from.display().to_string(),
        to: Some(to.display().to_string()),
    }
    .into()
}

/// The whole of a path, so that a relative name is read where the run was made.
///
/// The project a move is in is looked for from the paths themselves, which needs the whole path:
/// a relative one walks up to nothing and would answer with the empty path for a root.
fn whole(cwd: &Path, path: &Path) -> PathBuf {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };

    normalize(&path)
}

/// Writes down that the moved path holds what it held where it was.
///
/// What the Layout agrees with is the entry rather than the path it is named at, so a move carries the
/// agreement with it: see [`librorolala::workspace_analyze::remember_moved`], which is where that is written down
/// and why it must be written down at all.
fn remember(
    layout: &Layout,
    root: &Path,
    path: &LayoutPath,
    moved: &LayoutPath,
) -> Result<(), Next> {
    if let Err(cause) = librorolala::workspace_analyze::remember_moved(root, layout, path, moved) {
        return Err(ErrorFsOpsFailed {
            verb: "mv",
            cause: cause.to_string(),
        }
        .into());
    }

    Ok(())
}

/// What the move is about in the Layout being worked in.
struct MovePlan<'a> {
    /// The Layout being worked in.
    layout: &'a Layout,
    /// The root of the Workspace the Layout belongs to.
    root: &'a Path,
    /// The paths the move takes in, with the entries they name.
    named: Vec<(LayoutPath, Uuid)>,
    /// Where the move starts, as a Layout path.
    source: String,
    /// Where it lands, or nothing when it lands outside the Workspace, which no Layout names.
    target: Option<String>,
}

/// What the move is about in the Layout being worked in, when the Layout names anything it takes.
///
/// Nothing is returned for a run whose Layout names none of it: the filesystem alone is then what the
/// operation is.
fn plan_mv<'a>(
    records: &'a Records,
    cwd: &Path,
    from: &Path,
    to: &Path,
    same: bool,
) -> Option<MovePlan<'a>> {
    let layout = records.layout();
    let touched = cmd_fs_ops::touched(layout, records.root(), cwd, from);
    let named = cmd_fs_ops::named(layout, &touched);

    if named.is_empty() {
        return None;
    }

    let source = cmd_fs_ops::inside(records.root(), cwd, from)?;
    let target = same
        .then(|| cmd_fs_ops::inside(records.root(), cwd, to))
        .flatten();

    Some(MovePlan {
        layout,
        root: records.root(),
        named,
        source,
        target,
    })
}

/// Writes the move down where a tree holds one end of it.
///
/// A place of a tree is held by the tree's staging area, and a path of the Layout by the Layout, so a
/// move takes the place out of one and writes it into the other, keeping the `Uuid` and the version it
/// pins. The mark follows the content: a directory that stops being a tree of its own loses its mark,
/// and a place that pinned a tree leaves one where it lands.
fn write_place(records: &Records, places: &Places, to: &Path) -> Result<(), Next> {
    let scope = records.scope();

    // A path the records do not hold is not a place: a plain file inside a tree becomes one through
    // `tree add` or `track`, and this operation is the filesystem's alone.
    let Some(moved) = &places.from else {
        return Ok(());
    };

    let from_tree = matches!(moved.position, Position::Entry { .. });
    let to_tree = matches!(places.to, Position::Entry { .. });

    for outcome in [
        entry::remove(&scope, moved),
        entry::create(
            &scope,
            &Located {
                id: moved.id,
                data: moved.data.clone(),
                position: places.to.clone(),
            },
        ),
    ] {
        if let Err(error) = outcome {
            return Err(ErrorFsOpsFailed {
                verb: "mv",
                cause: error.to_string(),
            }
            .into());
        }
    }

    // A position pinning a tree is a directory of content either way; what says whether it is a tree
    // of its own is the mark it carries.
    if from_tree || to_tree {
        let marked = if to_tree {
            entry::unmark_tree(to)
        } else if moved.data.kind() == EntryKind::Tree {
            entry::mark_tree(&scope, to, moved.id, &moved.data)
        } else {
            Ok(())
        };

        if let Err(error) = marked {
            return Err(ErrorFsOpsFailed {
                verb: "mv",
                cause: error.to_string(),
            }
            .into());
        }
    }

    Ok(())
}

/// Whether the move stops on work this build does not write down.
///
/// Two things a move into a tree does not record yet: a directory that stops being a tree of its own
/// loses the staging area it carried, so one that holds work nobody committed is refused; and a
/// directory of the work that holds entries would leave each of them named by a path the tree took
/// over, which is a place per file rather than a path.
fn refuse_unrecorded(records: &Records, places: &Places, cwd: &Path, from: &Path) -> Option<Next> {
    if !matches!(places.to, Position::Entry { .. }) {
        return None;
    }

    if let Some(moved) = &places.from
        && matches!(moved.position, Position::Layout(_))
        && moved.data.kind() == EntryKind::Tree
        && let Ok(tree) = rola_tree::Tree::open(records.root(), from)
    {
        match tree.pending() {
            Ok(false) => {}
            Ok(true) => {
                return Some(
                    ErrorFsOpsBlocked {
                        path: from.display().to_string(),
                        kind: FsOpsBlock::Staged,
                    }
                    .into(),
                );
            }
            Err(error) => {
                return Some(
                    ErrorFsOpsFailed {
                        verb: "mv",
                        cause: error.to_string(),
                    }
                    .into(),
                );
            }
        }
    }

    // The entries the directory holds, itself aside: one entry is the place this move writes, and
    // more than one is a directory of them.
    let held = cmd_fs_ops::named(
        records.layout(),
        &cmd_fs_ops::touched(records.layout(), records.root(), cwd, from),
    );

    let own = places.from_path.as_str();
    if held.iter().any(|(path, _)| path.as_str() != own) {
        return Some(
            ErrorFsOpsBlocked {
                path: from.display().to_string(),
                kind: FsOpsBlock::Holds,
            }
            .into(),
        );
    }

    None
}

/// Where a variant file is being moved to, when the path being moved is one.
///
/// A variant file is not a path the Layout names, so the move plan says nothing about it. What the
/// merge needs is the file it is for and the place it now lies at, relative to that file's
/// directory. A move out of the Workspace is refused rather than allowed: a place is read from the
/// Workspace's own root, and a variant file outside it is one no merge can say where is.
fn plan_variant_mv(
    held: &Workspace,
    cwd: &Path,
    from: &Path,
    to: &Path,
    same: bool,
) -> Result<Option<(Uuid, PathBuf)>, Next> {
    let Some(layout) = cmd_fs_ops::working(held) else {
        return Ok(None);
    };
    let Some(from_text) = cmd_fs_ops::inside(held.get_root(), cwd, from) else {
        return Ok(None);
    };
    let Ok(from_path) = LayoutPath::new(&from_text) else {
        return Ok(None);
    };

    let merging = Merging::read(held.get_root());
    let Some(pending) = merging.variant_of(&layout, &from_path) else {
        return Ok(None);
    };
    let Some(target) = layout.path_of(pending.target()) else {
        return Ok(None);
    };

    let Some(to_path) = same
        .then(|| cmd_fs_ops::inside(held.get_root(), cwd, to))
        .flatten()
        .and_then(|text| LayoutPath::new(&text).ok())
    else {
        return Err(ErrorFsOpsBlocked {
            path: from.display().to_string(),
            kind: FsOpsBlock::Variant,
        }
        .into());
    };

    Ok(Some((
        pending.target(),
        Merging::place_of(&target, &to_path),
    )))
}
