//! The `rola fs-ops mv` command: put a path at another.

// What a move is about, the two paths, the Workspace each sits in, the entries it renames, and the
// merge a variant file carries with it, is read in one place, so the order the two are kept in step
// reads off the handler rather than being assembled from helpers.
#![allow(clippy::too_many_lines)]

use std::path::{Path, PathBuf};

use librorolala::layout::{Layout, LayoutPath};
use librorolala::workspace::{Merging, Workspace};
use librorolala::write::{Effect, Journal, LayoutSnapshot};
use mingling::{
    Grouped, Routable, ShellContext, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, routeify, suggest,
    },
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
        .pick_or_route(arg![PathBuf], || {
            ErrorFsOpsArguments {
                verb: "mv",
                needs_to: true,
            }
            .to_chain()
        })
        .pick_or_route(arg![PathBuf], || {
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
        from,
        to,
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

    let plan = source
        .as_ref()
        .and_then(|held| plan_mv(held, &cwd, &from, &to, same).map(|plan| (held, plan)));
    let mut journal = source.as_ref().map(|held| Journal::open(held, "fs-ops mv"));
    let before = plan
        .as_ref()
        .map(|(_, plan)| LayoutSnapshot::of(&plan.layout));

    // A destination that already names an entry is refused before anything moves: a move that took it
    // would leave two names for one path, which is the replacement the caller settled being made where
    // the Layout cannot hold it. Who holds an entry upstream is deliberately not read: a move is about
    // this tree, and what the Vault's Layout names is changed by recording and sending the change up
    // rather than by a path being put somewhere else (see `cmd_fs_ops`). A move that lands outside the
    // Workspace has no destination in this Layout at all, which is what the pattern leaves out.
    if let Some((
        _,
        MovePlan {
            layout,
            named,
            source,
            target: Some(target),
        },
    )) = &plan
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

    // The filesystem first, since that is what was asked for, and the Layout follows it. A Layout that
    // could not be written leaves the two disagreeing, which is what `rola align` settles rather than
    // something this run can put back.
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

    if let Some((held, plan)) = plan {
        // A file a variant is waiting for takes that variant file with it, since both lie in the
        // same place by the convention; the merge is work in this tree and moves with it.
        let merging = Merging::read(held.get_root());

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
                    if let Err(error) = merging.follow(held.get_root(), id, &path, &moved) {
                        return ErrorFsOpsFailed {
                            verb: "mv",
                            cause: error.to_string(),
                        }
                        .into();
                    }

                    if let Err(next) = remember(&plan.layout, held, &path, &moved) {
                        return next;
                    }
                }
                Ok(None) => {}
                Err(error) => return crate::layout::failed(&error),
            }
        }

        if let (Some(before), Some(journal)) = (before.as_ref(), journal.as_mut()) {
            let after = LayoutSnapshot::of(&plan.layout);
            before.record(&after, journal);
        }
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
    held: &Workspace,
    path: &LayoutPath,
    moved: &LayoutPath,
) -> Result<(), Next> {
    if let Err(cause) =
        librorolala::workspace_analyze::remember_moved(held.get_root(), layout, path, moved)
    {
        return Err(ErrorFsOpsFailed {
            verb: "mv",
            cause: cause.to_string(),
        }
        .into());
    }

    Ok(())
}

/// What the move is about in the Layout being worked in.
struct MovePlan {
    /// The Layout being worked in.
    layout: Layout,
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
fn plan_mv(held: &Workspace, cwd: &Path, from: &Path, to: &Path, same: bool) -> Option<MovePlan> {
    let layout = cmd_fs_ops::working(held)?;
    let touched = cmd_fs_ops::touched(&layout, held, cwd, from);
    let named = cmd_fs_ops::named(&layout, &touched);

    if named.is_empty() {
        return None;
    }

    let source = cmd_fs_ops::inside(held, cwd, from)?;
    let target = same.then(|| cmd_fs_ops::inside(held, cwd, to)).flatten();

    Some(MovePlan {
        layout,
        named,
        source,
        target,
    })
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
    let Some(from_text) = cmd_fs_ops::inside(held, cwd, from) else {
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
        .then(|| cmd_fs_ops::inside(held, cwd, to))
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
