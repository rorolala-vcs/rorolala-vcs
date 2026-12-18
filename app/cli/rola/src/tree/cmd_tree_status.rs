//! The `rola tree status` command: how a tree's work stands beside what it records.

// The handler's parameters are the resources the framework injects, so how many of them there are is
// what the command needs of the run rather than a signature this program shaped.
#![allow(clippy::too_many_arguments, clippy::trivially_copy_pass_by_ref)]

use librorolala::layout::Layout;
use librorolala::status::tree_is_wrong;
use librorolala::storage::StorageSet;
use librorolala::tree::{Change, ChangeKind, Conflict, Tree, TreeStatus};
use librorolala::vcs::VCSIndex;
use librorolala::workspace::Workspace;
use mingling::{
    Grouped, LazyRes, Routable, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResStorageSet, ResVCSIndex, ResVault, ResWorkspace};
use rorolala_utils_cli_theme::{Role, help_line, trd, warn_line};
use rust_i18n::t;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{strip_written, typing_flag};
use crate::exit_codes::EC_HELP;
use crate::layout::chosen;
use crate::tree::cmd_tree::{ErrorTreeFailed, ErrorTreeShouldInWorkspace, locate, shown};
use crate::tree::position;

#[help(buffer)]
pub fn help_tree_status(_: EntryTreeStatus, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.status.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeStatus)]
pub fn desc_tree_status() -> Description {
    t!("tree.status.description").to_string().into()
}

/// Completes what `rola tree status` can be given next.
#[completion(EntryTreeStatus)]
pub fn complete_tree_status(ctx: ShellContext) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                crate::ignore::ARG_INCLUDE_IGNORED: t!("ignore.complete.include_ignored"),
            },
        );
    }

    Suggest::file_comp()
}

/// Reports how a tree's work stands
///
/// `TREE` names the tree: its root, a path inside it, or `.` for where the run was made. With no
/// name the tree the run is standing in is read.
///
/// What is reported is in three parts. **Staged** is what a commit would record: paths that differ
/// between the version the tree records and what is staged. **Unstaged** is what differs between
/// what is staged and the work on disk, and **untracked** is work that nothing staged holds. A path
/// a merge left in conflict is reported with the copy the merge left beside it, and it stops a
/// commit until it is settled.
///
/// `--json` answers with the same reading as data, and `--include-ignored` reads the work with the
/// ignore rules switched off.
///
/// # Errors
///
/// Renders [`ErrorTreeNotATree`](crate::tree::cmd_tree::ErrorTreeNotATree) when the path is not
/// inside a tree, [`ErrorTreeShouldInWorkspace`] when the run is not inside a Workspace,
/// [`ErrorTreeFailed`] when the tree's own files cannot be
/// read.
#[command(node = "tree.status", entry = EntryTreeStatus)]
pub fn tree_status(args: EntryTreeStatus) -> Next {
    let picked = args
        .pick(crate::ignore::ARG_INCLUDE_IGNORED)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .to_result();
    let (include_ignored, target, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree status") {
        return next;
    }

    StateTreeStatus {
        include_ignored: matches!(include_ignored, Flag::Active),
        target,
    }
    .into()
}

/// The state a status of a tree starts in.
#[derive(Grouped)]
pub struct StateTreeStatus {
    /// Whether the ignore rules are switched off.
    include_ignored: bool,
    /// The tree named, as it was written.
    target: Option<String>,
}

#[chain(routeify)]
pub fn handle_tree_status(
    state: StateTreeStatus,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    account: &mut LazyRes<ResCurrentAccount>,
    storage: &mut LazyRes<ResStorageSet>,
    index: &mut LazyRes<ResVCSIndex>,
) -> Next {
    let StateTreeStatus {
        include_ignored,
        target,
    } = state;

    let layout = match chosen(workspace.get_ref(), vault.get_ref(), None, None) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    let Some(held) = workspace.get_ref().as_ref() else {
        return ErrorTreeShouldInWorkspace.into();
    };

    let tree = locate(held, target.as_deref())?;
    let path = shown(&tree)?;

    let me = account.get_ref().must_bind().ok();
    let me = me.as_deref();

    let status = match status_of(held, &tree, &layout, storage, index, include_ignored, me) {
        Ok(status) => status,
        Err(next) => return next,
    };

    ResultTreeStatus { path, status }.into()
}

/// The reading of one tree.
fn status_of(
    held: &Workspace,
    tree: &Tree,
    layout: &Layout,
    storage: &mut LazyRes<ResStorageSet>,
    index: &mut LazyRes<ResVCSIndex>,
    include_ignored: bool,
    me: Option<&str>,
) -> Result<TreeStatus, Next> {
    let Some(store): Option<&StorageSet> = storage.get_ref().storage() else {
        return Err(ErrorTreeFailed::new(t!("tree.err_no_store").trim().to_string()).to_chain());
    };
    let Some(index): Option<&VCSIndex> = index.get_ref().as_ref() else {
        return Err(ErrorTreeFailed::new(t!("tree.err_no_index").trim().to_string()).to_chain());
    };

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
    };

    let rules = crate::ignore::rules(held, include_ignored);
    let wrong = tree_is_wrong(held, layout, tree, me, Some(index), &runtime);

    match runtime.block_on(tree.status(layout, index, store, rules, include_ignored)) {
        Ok(mut status) => {
            status.wrong = wrong;

            Ok(status)
        }
        Err(error) => Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
    }
}

/// Result: one tree's work was read.
#[derive(Grouped, StructuralData, serde::Serialize)]
pub struct ResultTreeStatus {
    /// The tree as a person knows it.
    path: String,
    /// How its work stands.
    status: TreeStatus,
}

#[renderer(buffer)]
pub fn render_result_tree_status(result: ResultTreeStatus, ec: &mut ResExitCode) {
    for line in drawing(&result.path, &result.status) {
        r_println!("{line}");
    }

    let _ = ec;
}

/// The mark and colour one kind of change is drawn with.
const fn mark(change: ChangeKind) -> (&'static str, char) {
    match change {
        ChangeKind::Added => ("GREEN", '+'),
        ChangeKind::Deleted => ("RED", '-'),
        ChangeKind::Modified => ("YELLOW", '*'),
        ChangeKind::Metadata => ("YELLOW", 'X'),
        ChangeKind::TypeChanged => ("YELLOW", 'T'),
        ChangeKind::Renamed => ("BLUE", '>'),
    }
}

/// One change of a tree, as a line of the reading.
///
/// A change to a position says what the position is: the `Uuid` it follows, the version it pins and
/// what it projects to, with the move the staging area names when there is one. The `Uuid` and
/// version are shown by their heads; the structured answer holds the whole values.
fn change_line(change: &Change) -> String {
    let (colour, symbol) = mark(change.change);

    let held = change.record.as_ref().map_or_else(String::new, |record| {
        format!("  {}", position::change(record, change.update.as_ref()))
    });
    let path = Role::Path.paint(&change.path);

    change.old_path.as_ref().map_or_else(
        || format!("  [[{colour}]]{symbol}[[/]] {path}{held}"),
        |old| {
            format!(
                "  [[{colour}]]{symbol}[[/]] {} -> {path}{held}",
                Role::Path.paint(old)
            )
        },
    )
}

/// One conflict, as a line of the reading.
fn conflict_line(conflict: &Conflict) -> String {
    format!(
        "  [[RED]]![[/]] [[RED]]{}[[/]]{}",
        conflict.path,
        t!("tree.status.conflict_theirs", theirs = conflict.theirs)
    )
}

/// The lines one tree's reading is drawn as, in the theme's colours.
///
/// The drawing is shared by `rola tree status` and by `rola status` when the run stands inside a
/// tree, so the two never say the same work two ways.
pub fn drawing(path: &str, status: &TreeStatus) -> Vec<String> {
    let mut lines = Vec::new();

    if status.is_clean() {
        lines.push(
            trd!(t!("tree.status.clean", path = path))
                .trim()
                .to_string(),
        );

        return lines;
    }

    lines.push(
        trd!(t!("tree.status.header", path = path))
            .trim()
            .to_string(),
    );

    // A tree that must not be recorded says so before anything else: the work below is read as
    // this account's, and recording it would be the one thing not to do.
    if status.wrong {
        lines.push(String::new());
        lines.push(warn_line!(t!("tree.status.wrong").trim()));
    }

    if !status.conflicts.is_empty() {
        lines.push(String::new());
        lines.push(
            trd!(t!(
                "tree.status.conflicts_header",
                count = status.conflicts.len().to_string()
            ))
            .trim()
            .to_string(),
        );

        for conflict in &status.conflicts {
            lines.push(trd!(conflict_line(conflict)));
        }
    }

    for (header, changes) in [
        (
            t!(
                "tree.status.staged_header",
                count = status.staged.len().to_string()
            ),
            &status.staged,
        ),
        (
            t!(
                "tree.status.unstaged_header",
                count = status.unstaged.len().to_string()
            ),
            &status.unstaged,
        ),
    ] {
        if changes.is_empty() {
            continue;
        }

        lines.push(String::new());
        lines.push(trd!(&header).trim().to_string());

        for change in changes {
            lines.push(trd!(change_line(change)));
        }
    }

    if !status.untracked.is_empty() {
        lines.push(String::new());
        lines.push(
            trd!(t!(
                "tree.status.untracked_header",
                count = status.untracked.len().to_string()
            ))
            .trim()
            .to_string(),
        );

        for path in &status.untracked {
            lines.push(trd!(format!("  [[GREEN]]?[[/]] {}", path.path)));
        }
    }

    // The hints all come last, under one blank line: a hint in the middle of the readings reads as
    // though it belonged to the block above it.
    let mut hints = Vec::new();

    if !status.conflicts.is_empty() {
        hints.push(help_line!(t!("tree.status.help_conflict").trim()));
    }

    if !status.staged.is_empty() {
        // A tree that must not be recorded is not told to record: the warning above is the answer,
        // and the two together would say opposite things.
        if !status.wrong {
            hints.push(help_line!(t!("tree.status.help_record").trim()));
        }
    }

    if status.unstaged.iter().any(|change| change.record.is_some()) {
        hints.push(help_line!(t!("tree.status.help_position").trim()));
    }

    if status.unstaged.iter().any(|change| change.record.is_none()) || !status.untracked.is_empty()
    {
        hints.push(help_line!(t!("tree.status.help_stage").trim()));
    }

    if !hints.is_empty() {
        lines.push(String::new());
        lines.extend(hints);
    }

    lines
}

#[cfg(test)]
mod tests {
    use librorolala::layout::MutableData;
    use librorolala::storage::Key;
    use librorolala::tree::{Change, ChangeKind, EntryKind, EntryRecord, TreeStatus};
    use uuid::Uuid;

    use super::drawing;

    /// A change to a position, with nothing else in the tree's reading.
    fn position_only() -> TreeStatus {
        let data = MutableData::new(None, [1; 32], String::new());
        let record = EntryRecord::of(Uuid::from_u128(1), &data, Key::new([2; 32])).unwrap();

        TreeStatus {
            staged: Vec::new(),
            unstaged: vec![Change {
                path: "a.psd".to_owned(),
                kind: EntryKind::Entry,
                change: ChangeKind::Modified,
                old_path: None,
                record: Some(record),
                update: None,
            }],
            untracked: Vec::new(),
            conflicts: Vec::new(),
            wrong: false,
        }
    }

    /// Only a changed position is unstaged: the hint names `rola track`, not `tree add`, which
    /// would skip the position.
    #[test]
    fn an_unstaged_position_hints_at_track_not_tree_add() {
        let text = drawing("t", &position_only()).join("\n");

        assert!(text.contains("rola track <PATH>"), "{text}");
        assert!(!text.contains("rola tree add"), "{text}");
    }

    /// A plain unstaged change still hints at `tree add`, beside the position hint.
    #[test]
    fn a_plain_unstaged_change_still_hints_at_tree_add() {
        let mut status = position_only();
        status.unstaged.push(Change {
            path: "plain.psd".to_owned(),
            kind: EntryKind::File,
            change: ChangeKind::Modified,
            old_path: None,
            record: None,
            update: None,
        });

        let text = drawing("t", &status).join("\n");

        assert!(text.contains("rola track <PATH>"), "{text}");
        assert!(text.contains("rola tree add"), "{text}");
        assert_eq!(status.unstaged.len(), 2);
    }
}
