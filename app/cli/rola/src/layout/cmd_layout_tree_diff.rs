//! The `rola layout tree-diff` command: what the working tree holds beside a Layout.

// The handler reads the Layout, the working tree, and the trees inside it in one answer, so its length is
// the questions the comparison answers rather than one step written long.
#![allow(clippy::too_many_lines)]
// A handler takes one resource per question the comparison asks of the run, and there are more than
// seven of them; they are read where they are asked rather than gathered into a struct of their own.
#![allow(clippy::too_many_arguments)]

use librorolala::layout::EntryKind;
use librorolala::tree::Tree;
use librorolala::workspace_analyze::tree_diff_entries;
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, empty_result, help, metadata, r_eprintln, r_print,
        r_println, render, renderer, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{
    ResCurrentRemoteVault, ResStorageSet, ResVCSIndex, ResVault, ResWorkspace,
};
use rorolala_utils_cli_theme::{err_line, trd};
use rorolala_utils_location::Locate as _;
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{
    filling_flag, is_flag, offer, positional, strip_written, typing_flag, workspace_layout_names,
};
use crate::exit_codes::{EC_ERR_FORMAT, EC_HELP};
use crate::format::ResFormat;
use crate::layout::ErrorLayoutShouldInWorkspace as ErrorShouldInWorkspace;
use crate::layout::{ARG_REMOTE, ErrorLayoutArgument, ErrorLayoutFailed, chosen, tracked_vault};

/// How alike two text files have to be to count as the same file moved, when nothing is said.
const DEFAULT_ALIKE: f32 = 0.6;

/// How alike two text files have to be to count as the same file moved, from 0 to 1.
const ARG_ALIKE: PickerArg<'static, Option<f32>> = arg![alike: Option<f32>];

#[help(buffer)]
pub fn help_layout_tree_diff(_: EntryLayoutTreeDiff, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_tree_diff.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutTreeDiff)]
pub fn desc_layout_tree_diff() -> Description {
    t!("cmd_layout_tree_diff.description").to_string().into()
}

/// Completes what `rola layout tree-diff` can be given next.
///
/// What is read is the tree beside a Layout, so the optional Layout is offered by name; `--alike` is
/// a number between nothing and one, which no list of names can offer.
#[completion(EntryLayoutTreeDiff)]
pub fn complete_layout_tree_diff(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_ALIKE: t!("cmd_layout_tree_diff.complete.alike"),
                ARG_REMOTE: t!("cmd_layout.complete.remote"),
                crate::ignore::ARG_INCLUDE_IGNORED: t!("ignore.complete.include_ignored"),
            },
        );
    }

    if filling_flag(&ctx, &ARG_ALIKE) {
        return suggest!();
    }

    // A run that asked for the Vault's own Layout names no Layout of the Workspace's, so there is
    // no name to offer for the word after it.
    if ctx.all_words.iter().any(|word| is_flag(word, &ARG_REMOTE)) {
        return suggest!();
    }

    if positional(&ctx, "tree-diff") == 0 {
        offer(&ctx, workspace_layout_names(workspace.get_ref()))
    } else {
        suggest!()
    }
}

/// Shows what the working tree holds beside a Layout
///
/// The Layout is the one being worked in, or the one named. Each line is a mode and a path: `lost`
/// for a path the Layout names that the tree does not hold, `untagged` for one the tree holds that
/// the Layout does not name, `modified` for one that stayed and changed, `rename` for one that
/// moved, and `failed` for one that could not be read.
///
/// `--remote` reads the Vault's own Layout instead, and cannot be written beside a name: both say
/// which Layout is compared, so a run that wrote both is refused rather than answered with either.
///
/// `--alike` is how alike two text files have to be to count as the same file moved, from `0` to
/// `1`; it is `0.6` when nothing is said. A binary file is the same file moved only when its
/// content is unchanged.
///
/// # Errors
///
/// Renders [`ErrorShouldInWorkspace`] when the run is not inside a Workspace, [`ErrorLayoutArgument`]
/// when `--remote` is written beside a name, [`ErrorLayoutMissing`](crate::layout::ErrorLayoutMissing)
/// when the one named is not there, and [`ErrorLayoutFailed`] when the tree or the Layout could not
/// be read.
#[command(node = "layout.tree-diff", entry = EntryLayoutTreeDiff)]
pub fn layout_tree_diff(args: EntryLayoutTreeDiff) -> Next {
    let picked = args
        .pick(ARG_ALIKE)
        .pick(ARG_REMOTE)
        .pick(crate::ignore::ARG_INCLUDE_IGNORED)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .to_result();
    let (alike, remote, include_ignored, name, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };
    let remote = matches!(remote, Flag::Active);

    if let Some(next) = crate::unmatched::refused(&unmatched, "layout tree-diff") {
        return next;
    }

    // Two answers to one question: a name points at a Layout and `--remote` at the Vault's own, so
    // a run that wrote both asked for two of them.
    if remote && name.is_some() {
        return ErrorLayoutArgument.into();
    }

    StateLayoutTreeDiff {
        name,
        remote,
        alike: alike.unwrap_or(DEFAULT_ALIKE),
        include_ignored: matches!(include_ignored, Flag::Active),
    }
    .into()
}

/// The state of reading a tree beside a Layout.
#[derive(Grouped)]
pub struct StateLayoutTreeDiff {
    /// The Layout to read beside, when one was named.
    name: Option<String>,
    /// Whether the Vault's own Layout is read rather than the one being worked in.
    remote: bool,
    /// How alike two text files have to be to count as moved.
    alike: f32,
    /// Whether what the ignore rules govern is read too rather than left out.
    include_ignored: bool,
}

#[chain]
pub fn handle_layout_tree_diff(
    state: StateLayoutTreeDiff,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    account: &mut LazyRes<ResCurrentAccount>,
    index: &mut LazyRes<ResVCSIndex>,
    storage: &mut LazyRes<ResStorageSet>,
    format: &mut ResFormat,
) -> Next {
    let StateLayoutTreeDiff {
        name,
        remote: asked,
        alike,
        include_ignored,
    } = state;

    let res = workspace.get_ref();
    let Some(held) = res.as_ref() else {
        return ErrorShouldInWorkspace.into();
    };

    let remote = if asked {
        match tracked_vault(res, remote.get_ref()) {
            Ok(vault_name) => Some(vault_name),
            Err(next) => return next,
        }
    } else {
        None
    };

    // A Vault's Layout is read the same way whether it is being listed or read beside the tree, so
    // `chosen` answers for `--remote` here and for a name written `NAME@VAULT` there.
    let layout = match chosen(res, vault.get_ref(), name.as_deref(), remote.as_deref()) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    let rules = crate::ignore::rules(held, include_ignored);
    // This command draws the paths the reading could not look at, and an untracked file the
    // read-only `tree_diff` leaves unopened cannot be one of them: the entry that keeps its readings
    // reads the whole tree, so the failed list stays what it was.
    let diff = match tree_diff_entries(&layout, held, alike, &rules) {
        Ok((diff, _)) => diff,
        Err(error) => {
            return ErrorLayoutFailed {
                cause: error.to_string(),
            }
            .into();
        }
    };

    let (trees_modified, wrong) =
        tree_changes(held, &layout, account, index, storage, include_ignored);

    let result = ResultLayoutTreeDiff::of(&diff, trees_modified, wrong);

    if format.is_structured() {
        mingling::begin_stream::<crate::ThisProgram>();

        for path in &result.lost {
            render!(&TreeDiffPathRecord {
                kind: "lost",
                path: path.clone(),
            });
        }
        for path in &result.untagged {
            render!(&TreeDiffPathRecord {
                kind: "untagged",
                path: path.clone(),
            });
        }
        for path in &result.modified {
            render!(&TreeDiffPathRecord {
                kind: "modified",
                path: path.clone(),
            });
        }
        for path in &result.trees_modified {
            render!(&TreeDiffPathRecord {
                kind: "trees_modified",
                path: path.clone(),
            });
        }
        for path in &result.wrong {
            render!(&TreeDiffPathRecord {
                kind: "wrong",
                path: path.clone(),
            });
        }
        for rename in &result.renamed {
            render!(&TreeDiffRenameRecord {
                kind: "renamed",
                from: rename.from.clone(),
                to: rename.to.clone(),
                strong: rename.strong,
            });
        }
        for failed in &result.failed {
            render!(&TreeDiffFailedRecord {
                kind: "failed",
                path: failed.path.clone(),
                reason: failed.reason.clone(),
            });
        }

        return empty_result!();
    }

    format.set(
        "lost",
        result
            .lost
            .iter()
            .map(|path| serde_json::json!(path))
            .collect(),
    );
    format.set(
        "untagged",
        result
            .untagged
            .iter()
            .map(|path| serde_json::json!(path))
            .collect(),
    );
    format.set(
        "modified",
        result
            .modified
            .iter()
            .map(|path| serde_json::json!(path))
            .collect(),
    );
    format.set(
        "renamed",
        result
            .renamed
            .iter()
            .map(|rename| {
                serde_json::json!({
                    "from": rename.from.as_str(),
                    "to": rename.to.as_str(),
                    "strong": rename.strong,
                })
            })
            .collect(),
    );
    format.set(
        "failed",
        result
            .failed
            .iter()
            .map(|failed| serde_json::json!({ "path": failed.path, "reason": failed.reason }))
            .collect(),
    );
    format.set(
        "trees_modified",
        result
            .trees_modified
            .iter()
            .map(|path| serde_json::json!(path))
            .collect(),
    );
    format.set(
        "wrong",
        result
            .wrong
            .iter()
            .map(|path| serde_json::json!(path))
            .collect(),
    );

    result.into()
}

/// The trees whose own work changed, and the ones among them that are wrong changes.
///
/// A tree is one Layout entry, so its contents are not a file comparison: the tree's own reading is what
/// says whether it holds unrecorded work, and the Layout's copy of its entry is what says whether that work
/// is this account's to record.
fn tree_changes(
    held: &librorolala::workspace::Workspace,
    layout: &librorolala::layout::Layout,
    account: &mut LazyRes<ResCurrentAccount>,
    index: &mut LazyRes<ResVCSIndex>,
    storage: &mut LazyRes<ResStorageSet>,
    include_ignored: bool,
) -> (Vec<String>, Vec<String>) {
    let (Some(index), Some(store)) = (index.get_ref().as_ref(), storage.get_ref().storage()) else {
        return (Vec::new(), Vec::new());
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return (Vec::new(), Vec::new());
    };
    let me = account.get_ref().must_bind().ok();

    let mut modified = Vec::new();
    let mut wrong = Vec::new();

    for (path, id) in layout.paths() {
        let Some(data) = layout.entry(id) else {
            continue;
        };

        if data.kind() != EntryKind::Tree {
            continue;
        }

        let disk = held.get_root().join(path.to_path_buf());
        let Ok(tree) = Tree::open(held.get_root(), &disk) else {
            continue;
        };
        let rules = crate::ignore::rules(held, include_ignored);
        let Ok(status) =
            runtime.block_on(tree.status(layout, index, store, rules, include_ignored))
        else {
            continue;
        };

        if status.is_clean() {
            continue;
        }

        if librorolala::status::tree_is_wrong(
            held,
            layout,
            &tree,
            me.as_deref(),
            Some(index),
            &runtime,
        ) {
            wrong.push(path.as_str().to_owned());
        }

        modified.push(path.as_str().to_owned());
    }

    (modified, wrong)
}

/// Result: the tree was read beside a Layout.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutTreeDiff {
    /// Paths the Layout names that the tree does not hold.
    lost: Vec<String>,
    /// Paths the tree holds that the Layout does not name.
    untagged: Vec<String>,
    /// Paths that stayed where they were and changed.
    modified: Vec<String>,
    /// Trees whose own work changed.
    trees_modified: Vec<String>,
    /// Trees whose change must not be recorded.
    wrong: Vec<String>,
    /// Paths that moved.
    renamed: Vec<RenameItem>,
    /// Paths that could not be read.
    failed: Vec<FailedItem>,
}

impl ResultLayoutTreeDiff {
    /// The result the reading described.
    fn of(
        diff: &librorolala::workspace_analyze::TreeDiff,
        trees_modified: Vec<String>,
        wrong: Vec<String>,
    ) -> Self {
        let mut untagged: Vec<&librorolala::layout::LayoutPath> = diff
            .untagged
            .iter()
            .chain(diff.untagged_trees.iter().filter(|path| !path.is_root()))
            .collect();
        untagged.sort_unstable();

        Self {
            lost: diff
                .lost
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            untagged: untagged
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            modified: diff
                .modified
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            trees_modified,
            wrong,
            renamed: diff
                .renamed
                .iter()
                .map(|rename| RenameItem {
                    from: rename.from.as_str().to_owned(),
                    to: rename.to.as_str().to_owned(),
                    strong: rename.strong,
                })
                .collect(),
            failed: diff
                .failed
                .iter()
                .map(|failed| FailedItem {
                    path: failed.path.clone(),
                    reason: failed.reason.clone(),
                })
                .collect(),
        }
    }
}

/// One path that moved.
#[derive(Serialize)]
pub struct RenameItem {
    /// The path the Layout named it by.
    from: String,
    /// The path the tree holds it at.
    to: String,
    /// Whether the move is one the two being the same bytes makes rather than one their likeness
    /// suggests.
    strong: bool,
}

/// One path the reading could not look at.
#[derive(Serialize)]
pub struct FailedItem {
    /// The path as it was seen.
    path: String,
    /// Why it could not be read.
    reason: String,
}

/// One path a tree-diff found, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct TreeDiffPathRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path.
    path: String,
}

/// One move a tree-diff found, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct TreeDiffRenameRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path the Layout names it by.
    from: String,
    /// The path the tree holds it at.
    to: String,
    /// Whether the move is one the two being the same bytes makes.
    strong: bool,
}

/// One path a tree-diff could not read, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct TreeDiffFailedRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path as it was seen.
    path: String,
    /// Why it could not be read.
    reason: String,
}

/// What one path is drawn as, in the plain listing and in the stream's fallback.
#[renderer(buffer)]
pub fn render_tree_diff_path(record: TreeDiffPathRecord) {
    r_println!("{} {}", record.kind, record.path);
}

/// What one move is drawn as.
#[renderer(buffer)]
pub fn render_tree_diff_rename(record: TreeDiffRenameRecord) {
    r_println!("rename {} -> {}", record.from, record.to);
}

/// What one unread path is drawn as.
#[renderer(buffer)]
pub fn render_tree_diff_failed(record: TreeDiffFailedRecord) {
    r_println!("failed {}", record.path);
}

#[renderer(buffer)]
pub fn render_result_layout_tree_diff(
    result: ResultLayoutTreeDiff,
    format: &ResFormat,
    ec: &mut ResExitCode,
) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    if let Some(drawn) = format.drawn() {
        match drawn {
            Ok(text) => r_print!("{text}"),
            Err(error) => {
                r_eprintln!(
                    "{}",
                    err_line!(t!("format.err_format", reason = error).trim())
                );
                ec.exit_code = EC_ERR_FORMAT;
            }
        }
    } else {
        for path in &result.lost {
            r_println!("{}", trd!(format!("  [[RED]]-[[/]] {path}")));
        }
        for path in &result.untagged {
            r_println!("{}", trd!(format!("  [[GREEN]]+[[/]] {path}")));
        }
        for path in &result.modified {
            r_println!("{}", trd!(format!("  [[YELLOW]]*[[/]] {path}")));
        }
        for path in &result.trees_modified {
            if !result.wrong.contains(path) {
                r_println!("{}", trd!(format!("  [[YELLOW]]*[[/]] {path}")));
            }
        }
        for path in &result.wrong {
            r_println!("{}", trd!(format!("  [[RED]]![[/]] {path}")));
        }
        for rename in &result.renamed {
            r_println!(
                "{}",
                trd!(format!("  [[BLUE]]>[[/]] {} -> {}", rename.from, rename.to))
            );
        }
        for failed in &result.failed {
            r_println!(
                "{}",
                trd!(format!("  [[RED]]![[/]] failed {}", failed.path))
            );
        }
    }
}
