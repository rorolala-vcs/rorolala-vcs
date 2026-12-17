//! The `rola fs-ops rm` command: take a path away.

// The removal reads the git-rola record and the Workspace's Layout in one pass, so that what the
// filesystem is told and what is written down cannot drift apart.
#![allow(clippy::too_many_lines)]

use std::path::{Path, PathBuf};

use librorolala::layout::{Layout, LayoutPath};
use librorolala::workspace::{Merging, Workspace};
use librorolala::write::{FileStates, Journal, LayoutSnapshot};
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
    self, ARG_ALLOW_DESTROY_WORKSPACE, ErrorFsOpsArguments, ErrorFsOpsFailed, ResultFsOps,
};
use crate::complete::{strip_written, typing_flag};
use crate::exit_codes::EC_HELP;
use crate::path_arg::{ARG_PATH, raw_path};

#[help(buffer)]
pub fn help_fs_ops_rm(_: EntryFsOpsRm, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("fs_ops.rm_help"), "rola fs-ops")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryFsOpsRm)]
pub fn desc_fs_ops_rm() -> Description {
    t!("fs_ops.rm_description").to_string().into()
}

/// Completes what `rola fs-ops rm` can be given next.
///
/// The path is the filesystem's to answer; there are no flags to offer.
#[completion(EntryFsOpsRm)]
pub fn complete_fs_ops_rm(ctx: ShellContext) -> Suggest {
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

/// Takes `PATH` away, and everything under it when it is a directory.
///
/// One word for both kinds, because which kind a path is, is read from the path rather than asked of
/// the caller: a removal that had to be told whether it was removing a file or a directory would be a
/// caller keeping a fact the filesystem already has. There is no confirmation and no `-f`; asking
/// whether to remove is the caller's to do, and by the time this runs the answer is yes.
///
/// A symbolic link is unlinked and not followed: removing a link is removing the link.
///
/// Who holds the entry upstream is not read: a removal is about this tree, and the Vault's Layout goes on
/// naming the entry until the change is recorded and sent up.
///
/// # Errors
///
/// Renders [`ErrorFsOpsArguments`] when no path was named, and [`ErrorFsOpsFailed`] when the
/// filesystem refused the removal. A Workspace's `.rola` data is left where it is unless
/// `--allow-destroy-workspace` says to take it.
#[command(node = "fs-ops.rm")]
pub fn fs_ops_rm(args: EntryFsOpsRm) -> Next {
    let picked = args
        .pick_or_route(ARG_PATH, || {
            ErrorFsOpsArguments {
                verb: "rm",
                needs_to: false,
            }
            .to_chain()
        })
        .pick(ARG_ALLOW_DESTROY_WORKSPACE)
        .pick(&UNMATCHED)
        .to_result();
    let (path, allow_destroy_workspace, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "fs-ops rm") {
        return next;
    }

    StateFsOpsRm {
        path: raw_path(path),
        allow_destroy_workspace: matches!(allow_destroy_workspace, Flag::Active),
    }
    .into()
}

/// The state of removing one path.
#[derive(Grouped)]
pub struct StateFsOpsRm {
    /// What is being removed.
    path: PathBuf,
    /// Whether a Workspace's `.rola` data may be taken with the removal.
    allow_destroy_workspace: bool,
}

#[chain(routeify)]
pub fn handle_fs_ops_rm(state: StateFsOpsRm) -> Next {
    // Taken apart rather than borrowed from, so that the state is consumed rather than only read.
    let StateFsOpsRm {
        path,
        allow_destroy_workspace,
    } = state;

    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            return ErrorFsOpsFailed {
                verb: "rm",
                cause: error.to_string(),
            }
            .into();
        }
    };

    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    let path = normalize(&path);

    // A git-rola project keeps its record in `rola.toml` and `rola.lock`, so a removal inside one
    // takes the mapping and the material out of them. A file inside a tree is neither: the tree is
    // one material rather than the paths in it, so removing a file there leaves the record as it is
    // and is only the file's removal. A tree's own directory is the material itself, so its removal
    // takes the mapping and the whole directory with it.
    if let Some(root) = cmd_fs_ops::git_rola::project_of(&path) {
        let relative = cmd_fs_ops::git_rola::relative(&root, &path);

        let planned = match cmd_fs_ops::git_rola::removing(&root, &relative) {
            Ok(planned) => planned,
            Err(failed) => return cmd_fs_ops::failed_record("rm", &failed),
        };

        if let Err(error) = cmd_fs_ops::remove_at(&path, allow_destroy_workspace) {
            return ErrorFsOpsFailed {
                verb: "rm",
                cause: error.to_string(),
            }
            .into();
        }

        if let Err(failed) = cmd_fs_ops::git_rola::commit(planned) {
            return cmd_fs_ops::failed_record("rm", &failed);
        }

        return ResultFsOps {
            verb: "rm",
            from: path.display().to_string(),
            to: None,
        }
        .into();
    }

    // What the removal is about in the Layout being worked in, when there is one. It is the Workspace
    // the path itself sits in, and never the one the run was made in: a path in no Workspace has
    // nothing here to keep in step.
    //
    // Nothing is refused before it: who holds an entry upstream is deliberately not read, because a
    // removal is about this tree and the Vault's Layout goes on naming the entry until the change is
    // recorded and sent up (see `cmd_fs_ops`).
    let workspace = cmd_fs_ops::workspace_of(&cwd, &path);
    let plan = workspace
        .as_ref()
        .and_then(|held| plan_rm(held, &cwd, &path).map(|(layout, named)| (held, layout, named)));

    // What the run is what `rola undo` reverses. The path is read before it is removed, since what a
    // file held is not something the Layout answers once it is gone.
    let mut journal = workspace
        .as_ref()
        .map(|held| Journal::open(held, "fs-ops rm"));
    let files = workspace.as_ref().map(|_| FileStates::read(&path));
    let before = plan
        .as_ref()
        .map(|(_, layout, _)| LayoutSnapshot::of(layout));

    // The filesystem first, since that is what was asked for, and the Layout follows it. A removal
    // that could not be written leaves the path the Layout names unheld, which is what `rola align`
    // settles rather than something this run can put back.
    if let Err(error) = cmd_fs_ops::remove_at(&path, allow_destroy_workspace) {
        return ErrorFsOpsFailed {
            verb: "rm",
            cause: error.to_string(),
        }
        .into();
    }

    if let Some((held, layout, named)) = &plan {
        // A file the Layout no longer names has no merge waiting for it either: its variant file, if
        // there is one, is left where it lies as a file of its own, the way `rola align --delete`
        // leaves it.
        let mut merging = Merging::read(held.get_root());
        let mut ended = false;

        for (_, id) in named {
            if let Err(error) = layout.remove_entry(*id) {
                return crate::layout::failed(&error);
            }

            ended |= merging.remove(*id);
        }

        if ended && let Err(error) = merging.write(held.get_root()) {
            return ErrorFsOpsFailed {
                verb: "rm",
                cause: error.to_string(),
            }
            .into();
        }
    }

    if let Some(journal) = journal.as_mut() {
        if let Some(files) = &files {
            files.record(journal);
        }

        if let (Some(before), Some((_, layout, _))) = (before.as_ref(), plan.as_ref()) {
            before.record(&LayoutSnapshot::of(layout), journal);
        }
    }

    if let Some(journal) = journal
        && let Err(error) = journal.finish()
    {
        return ErrorFsOpsFailed {
            verb: "rm",
            cause: error.to_string(),
        }
        .into();
    }

    ResultFsOps {
        verb: "rm",
        from: path.display().to_string(),
        to: None,
    }
    .into()
}

/// What the removal is about in the Layout being worked in, when the Layout names anything it takes.
///
/// Nothing is returned for a run whose Layout names none of it: the filesystem alone is then what the
/// operation is.
fn plan_rm(held: &Workspace, cwd: &Path, path: &Path) -> Option<(Layout, Vec<(LayoutPath, Uuid)>)> {
    let layout = cmd_fs_ops::working(held)?;
    let touched = cmd_fs_ops::touched(&layout, held.get_root(), cwd, path);
    let named = cmd_fs_ops::named(&layout, &touched);

    (!named.is_empty()).then_some((layout, named))
}
