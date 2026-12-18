//! The `rola status` command: how the working tree stands beside the Layout it works from.
//!
//! It is the reading behind the two [porcelain](crate) commands that act on the tree, said for a
//! person rather than for a program: what is lost or untagged needs `rola align`, what changed in
//! place needs `rola track`, and a move is one `rola align` confirms and `track` confirms by
//! itself. What it is drawn as is a few lines, what moved, what is gone, what appeared, what
//! changed, and the one thing to do about each.
//!
//! A clean tree says so and nothing else. A run that asked for `--json` is answered with the same
//! reading as data, since a reading is what it is either way; a template is not offered, as what a
//! person is shown here is not a list of one shape but a sentence about several.

// The reading of how a file stands takes every part of it, the version, the Vault's copy, the
// index, the merge in progress, and gathering them into one value would only move the count
// somewhere else.
#![allow(clippy::too_many_arguments)]
// A status handler answers the tree a run stands in, a target it names, and the Workspace reading after
// both, so its length is the questions a run can ask rather than one step written long.
#![allow(clippy::too_many_lines)]

use std::collections::{BTreeSet, HashMap};

use std::path::{Component, Path, PathBuf};

use librorolala::ignore::IgnoreRuleSet;
use librorolala::layout::{EntryKind as TargetKind, Layout, LayoutPath, MutableData};
use librorolala::status::{
    Broken, Relation, Status, StatusReadOptions, VariantGraphFocus, VariantGraphSide,
    VariantGraphWindow, compare, locate_variant_graph_without_existence,
};
use librorolala::storage::{Blake3Hash, Key, StorageSet};
use librorolala::tree::{Change, ChangeKind, EntryRecord, EntryUpdate, Tree, TreeStatus};
use librorolala::tree_refs;
use librorolala::vcs::VCSIndex;
use librorolala::workspace::{Merging, Pending, Workspace};
use librorolala::workspace_analyze::{modified_at, tree_diff};
use librorolala::write::entry;
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, empty_result, help, metadata, r_eprintln,
        r_println, render, renderer, routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResStorageSet, ResVCSIndex, ResVault, ResWorkspace};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{Role, err_line, help_line, trd};
use rorolala_utils_constants::VAULT_LAYOUT_NAME;
use rorolala_utils_location::Locate as _;
use rust_i18n::t;
use serde::Serialize;
use uuid::Uuid;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{
    IndexObject, filling_flag, index_keys, positional, strip_written, typing_flag,
};
use crate::exit_codes::{EC_ERR_LAYOUT, EC_ERR_LAYOUT_ARGUMENT, EC_HELP};
use crate::failure::failure;
use crate::format::ResFormat;
use crate::graph::{self, Options};
use crate::hash::{
    hash_head, looks_like_uuid_head, resolve as resolve_hash, resolve_uuid, uuid_head,
};
use crate::layout::{
    ErrorLayoutFailed, ErrorLayoutShouldInWorkspace, chosen, readonly_layout_copy,
};
use crate::tree::cmd_tree::shown;
use crate::tree::cmd_tree_status::drawing as tree_drawing;
use crate::vcs_index::cmd_vcs_index_lookback::{
    ARG_SHOW_UNJOINED_VARIANTS, ARG_SHOW_VARIANT_HASH, MergeHint, ResLookback,
    ResultVcsIndexLookback, SourceEntry, Standing, StandingRelation, StatusRef, from_object,
};
use crate::vcs_index::{ErrorVcsIndexNoIndex, ErrorVcsIndexRead, runtime};

/// How alike two text files have to be to count as the same file moved, when nothing is said.
const DEFAULT_ALIKE: f32 = 0.6;

/// Draw the chain without the lines that say where the file comes from and how it stands.
const ARG_NO_HINT: PickerArg<'static, Flag> = arg![no_hint: Flag];

/// Do not write the verified file stamps and digests to the Workspace's cache.
const ARG_NO_CACHE: PickerArg<'static, Flag> = arg![no_cache: Flag];

#[help(buffer)]
pub fn help_status(_: EntryStatus, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("status.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryStatus)]
pub fn desc_status() -> Description {
    t!("status.description").to_string().into()
}

/// Completes what `rola status` can be given next.
///
/// What is read is the tree, so a target that names a path is answered by the filesystem. The flags
/// are the look-back ones the command shares with `vcs-index lookback`; the length one takes a
/// number, which is nothing a list of names can offer.
#[completion(EntryStatus)]
pub fn complete_status(ctx: ShellContext) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_SOURCE: t!("status.complete.no_source"),
                crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_MESSAGE: t!("status.complete.no_message"),
                crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_CREATOR: t!("status.complete.no_creator"),
                crate::vcs_index::cmd_vcs_index_lookback::ARG_MAX_MESSAGE_LENGTH: t!("status.complete.max_message_length"),
                ARG_NO_HINT: t!("status.complete.no_hint"),
                ARG_SHOW_UNJOINED_VARIANTS: t!("status.complete.show_unjoined_variants"),
                ARG_SHOW_VARIANT_HASH: t!("status.complete.show_variant_hash"),
                crate::ignore::ARG_INCLUDE_IGNORED: t!("ignore.complete.include_ignored"),
                ARG_NO_CACHE: t!("status.complete.no_cache"),
            },
        );
    }

    if filling_flag(
        &ctx,
        &crate::vcs_index::cmd_vcs_index_lookback::ARG_MAX_MESSAGE_LENGTH,
    ) {
        return suggest!();
    }

    if positional(&ctx, "status") == 0 {
        Suggest::file_comp()
    } else {
        suggest!()
    }
}

/// Shows how the working tree stands beside the Layout being worked in
///
/// What moved is shown first, then what the Layout names and the tree does not hold, then what the
/// tree holds and the Layout does not name; a line with none of the marks is content that changed
/// where it was. A move whose file was edited as well is marked with `*` in place of the move's
/// arrow.
///
/// What is lost is what `rola align` settles and what changed is what `rola track` records; a move
/// is confirmed by `rola align` or, by naming the file where it is now, by `rola track`.
///
/// # Errors
///
/// Renders the run-not-in-a-workspace failure when the run is not inside a Workspace, the argument
/// or not-there failures when there is no Layout to read, and [`ErrorLayoutFailed`] when the tree
/// or the Layout could not be read.
#[command(node = "status", entry = EntryStatus)]
pub fn status(args: EntryStatus, lookback: &mut ResLookback) -> Next {
    let picked = args
        .pick(crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_SOURCE)
        .pick(crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_MESSAGE)
        .pick(crate::vcs_index::cmd_vcs_index_lookback::ARG_NO_CREATOR)
        .pick(crate::vcs_index::cmd_vcs_index_lookback::ARG_MAX_MESSAGE_LENGTH)
        .pick(ARG_NO_HINT)
        .pick(ARG_SHOW_UNJOINED_VARIANTS)
        .pick(ARG_SHOW_VARIANT_HASH)
        .pick(crate::ignore::ARG_INCLUDE_IGNORED)
        .pick(ARG_NO_CACHE)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .to_result();
    let (
        no_source,
        no_message,
        no_creator,
        max_message_length,
        no_hint,
        show_unjoined_variants,
        show_variant_hash,
        include_ignored,
        no_cache,
        target,
        unmatched,
    ) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "status") {
        return next;
    }

    lookback.asked(
        no_source,
        no_message,
        no_creator,
        max_message_length,
        show_variant_hash,
    );
    lookback.asked_status(no_hint);
    lookback.asked_unjoined(show_unjoined_variants);

    StateStatus {
        target,
        show_unjoined_variants: matches!(show_unjoined_variants, Flag::Active),
        include_ignored: matches!(include_ignored, Flag::Active),
        no_cache: matches!(no_cache, Flag::Active),
    }
    .into()
}

/// The state a reading of the tree starts in.
#[derive(Grouped)]
pub struct StateStatus {
    /// What to look back from, when the run named something rather than asking how the work stands.
    target: Option<String>,
    /// Whether the target's unjoined variants are to be drawn with its chain.
    show_unjoined_variants: bool,
    /// Whether what the ignore rules govern is read too rather than left out.
    include_ignored: bool,
    /// Whether the reading leaves the analysis cache unwritten.
    no_cache: bool,
}

// The handler is the command's reading end to end: the tree it may be standing in, the target it names,
// and the Workspace reading that follows both.
#[chain(routeify)]
pub fn handle_status(
    state: StateStatus,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    account: &mut LazyRes<ResCurrentAccount>,
    index: &mut LazyRes<ResVCSIndex>,
    storage: &mut LazyRes<ResStorageSet>,
    lookback: &ResLookback,
    format: &ResFormat,
) -> Next {
    let layout = match chosen(workspace.get_ref(), vault.get_ref(), None, None) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    let Some(held) = workspace.get_ref().as_ref() else {
        return ErrorLayoutShouldInWorkspace.into();
    };

    let merging = Merging::read(held.get_root());

    // A run standing in a tree reads the tree rather than the Workspace: what a tree holds is one
    // unit of work, and what there is to do about it is what `tree status` says.
    if state.target.is_none()
        && let Some(next) = status_in_tree(
            held,
            &layout,
            account,
            index,
            storage,
            state.include_ignored,
        )
    {
        return next;
    }

    if let Some(target) = state.target {
        // A name is written against where the run was made, the way `rola track` and `rola align`
        // read one, so the reading starts there. A run whose own directory cannot be read still
        // reads the name as the Layout writes it.
        let cwd = std::env::current_dir().ok();

        // A position of a tree is answered: who holds it, and the chain it pins. A plain file of a
        // tree is still not a status's to draw.
        if position_at(
            held,
            &layout,
            index.get_ref().as_ref(),
            &target,
            cwd.as_deref(),
        )
        .is_none()
            && let Some(next) = status_tree_file(held, &target)
        {
            return next;
        }

        let me = account.get_ref().must_bind().ok();
        let me = me.as_deref();

        // A variant file is not a path the Layout names, so no chain hangs from it: what it is and
        // what it is waiting for are said instead of a drawing.
        if let Some((pending, path)) =
            variant_pending(&merging, &layout, held.get_root(), cwd.as_deref(), &target)
        {
            return ResultStatusMerge {
                variant: crate::vcs_index::hex(pending.variant()),
                path: path.as_str().to_owned(),
                target: layout
                    .path_of(pending.target())
                    .map(|path| path.as_str().to_owned()),
            }
            .into();
        }

        if state.show_unjoined_variants {
            return unjoined_of(
                &target,
                &layout,
                held,
                index,
                me,
                cwd.as_deref(),
                &merging,
                lookback.source(),
            );
        }

        return lookback_of(
            &target,
            &layout,
            held,
            index,
            me,
            cwd.as_deref(),
            &merging,
            lookback.source(),
        );
    }

    let me = account.get_ref().must_bind().ok();
    let rules = crate::ignore::rules(held, state.include_ignored);
    let status = match Status::read_with(
        held,
        &layout,
        me.as_deref(),
        index.get_ref().as_ref(),
        &rules,
        StatusReadOptions {
            cache: !state.no_cache,
        },
    ) {
        Ok(status) => status,
        Err(error) => return ErrorLayoutFailed::new(error.to_string()).into(),
    };

    let Some(index) = index.get_ref().as_ref() else {
        return ErrorLayoutFailed::new(t!("status.err_no_index").trim().to_string()).into();
    };
    let Some(store) = storage.get_ref().storage() else {
        return ErrorLayoutFailed::new(t!("status.err_no_store").trim().to_string()).into();
    };

    let (trees_structural, trees_content, entries) = match tree_reading(
        held,
        &layout,
        &status,
        Some(index),
        Some(store),
        state.include_ignored,
    ) {
        Ok(trees) => trees,
        Err(error) => return ErrorLayoutFailed::new(error).into(),
    };

    // A tree the reading found a move for is drawn once, as the move. What the tree's own reading
    // and the walk of the marks say about the two paths is the same fact seen separately.
    let (trees_structural, lost, untagged) = without_tree_duplicates(&status, trees_structural);

    // How the entries stand beside the Vault's copy is the reading's own answer: it already opened
    // the copy once and walked every chain, so the summary is grouped from the standings it holds
    // rather than by opening the copy and walking the chains a second time. A Workspace that
    // tracks no Vault, or one nobody has fetched, has no standings and says nothing.
    let vault = vault_relation_of(status.standings());

    let result = ResultStatus {
        trees_structural,
        trees_content,
        entries,
        lost,
        untagged,
        modified: status.modified,
        renamed: status
            .renamed
            .into_iter()
            .map(|rename| RenameItem {
                from: rename.from,
                to: rename.to,
                modified: rename.modified,
                strong: rename.strong,
            })
            .collect(),
        unowned: status.unowned,
        unclaimed: status.unclaimed,
        merging: status
            .merging
            .into_iter()
            .map(|merge| MergingItem {
                target: merge.target,
                variant: merge.variant,
                path: merge.path,
                moved: merge.moved,
            })
            .collect(),
        broken: status.broken.iter().map(broken_said).collect(),
        broken_items: status.broken.iter().map(BrokenItem::of).collect(),
        vault,
    };

    if format.is_structured() {
        emit_status(&result);

        return empty_result!();
    }

    result.into()
}

/// What a merge that cannot go on is said as.
///
/// The reason is the reading's and the words are this program's, which is why the two are joined
/// here rather than in the library: what a person is shown is said where the command is, in the
/// run's language.
fn broken_said(broken: &Broken) -> String {
    let said = match broken {
        Broken::NoTarget { variant } => t!("status.merge_no_target", variant = variant),
        Broken::NoPlace { variant, target } => {
            t!("status.merge_no_place", variant = variant, target = target)
        }
        Broken::FileGone { target, path, .. } => {
            t!("status.merge_file_gone", target = target, path = path)
        }
        Broken::NoIndex { target, path, .. } => {
            t!("status.merge_no_index", target = target, path = path)
        }
        Broken::NoVariant { variant, target } => {
            t!(
                "status.merge_no_variant",
                variant = variant,
                target = target
            )
        }
        Broken::Unreadable { target, path, .. } => {
            t!("status.merge_unreadable", target = target, path = path)
        }
        Broken::Changed { target, path, .. } => {
            t!("status.merge_changed", target = target, path = path)
        }
    };

    said.trim().to_owned()
}

/// The yellow line one merge in progress is drawn as.
///
/// The target and the variant file are the two names the line is read by; the hash is in
/// parentheses because it is the same variant whichever file it lies in.
fn merge_line(item: &MergingItem) -> String {
    format!(
        "  [[YELLOW]]& {} <- {} ({})[[/]]",
        item.target,
        item.path,
        hash_head(&item.variant)
    )
}

/// The red line one merge that cannot go on is drawn as.
fn broken_line(item: &BrokenItem) -> String {
    let target = item.target.as_deref().unwrap_or("?");
    let path = item.path.as_deref().unwrap_or("?");
    let variant = hash_head(&item.variant);
    let reason = broken_reason(item.reason);

    format!("  [[RED]]& {target} <- {path} ({variant}) ({reason})[[/]]")
}

/// The shortest phrase a broken merge line appends.
fn broken_reason(reason: BrokenReason) -> String {
    let said = match reason {
        BrokenReason::NoTarget => t!("status.merge_short_no_target"),
        BrokenReason::NoPlace => t!("status.merge_short_no_place"),
        BrokenReason::FileGone => t!("status.merge_short_file_gone"),
        BrokenReason::NoIndex => t!("status.merge_short_no_index"),
        BrokenReason::NoVariant => t!("status.merge_short_no_variant"),
        BrokenReason::Unreadable => t!("status.merge_short_unreadable"),
        BrokenReason::Changed => t!("status.merge_short_changed"),
    };

    said.trim().to_owned()
}

/// The variant waiting whose file is at the path `target` names, when the target is one.
///
/// A variant file is not a path the Layout names, so it is found by the reading a name gets anywhere
/// else (from where the run was made, then as it stands) and answered from the merge in progress
/// rather than from the Layout.
fn variant_pending<'a>(
    merging: &'a Merging,
    layout: &Layout,
    root: &Path,
    cwd: Option<&Path>,
    target: &str,
) -> Option<(&'a Pending, LayoutPath)> {
    for path in targets(target, root, cwd) {
        if let Some(pending) = merging.variant_of(layout, &path) {
            return Some((pending, path));
        }
    }

    None
}

/// One thing a target named: the index object to look back from, and whether the work on it has
/// changes that were never recorded.
struct Found {
    /// The hash of the object the chain is drawn from.
    key: Key,
    /// Whether the file the version belongs to has changes that were never recorded.
    editing: bool,
    /// The entry the target named, when it named one rather than an object by hash.
    id: Option<Uuid>,
    /// Who holds the entry the target named, when this build knows.
    owner: Option<String>,
}

/// Draws the chain what `target` names sits at the top of.
///
/// What a target may name is read in the order a run is likely to have meant: a path read from where
/// the run was made, a path of the Layout being worked in, where a path of the Layout has moved to
/// in the tree, a path in the Vault's own Layout as the copy here has it, a `Uuid`, then the hash of
/// an index object. The first that names something is what is drawn, so a name that is a path of
/// this work is the work's, even when some object of the index happens to hash to it, and a target
/// that names nothing at all is refused rather than guessed at.
#[routeify]
fn lookback_of(
    target: &str,
    layout: &Layout,
    held: &Workspace,
    index: &mut LazyRes<ResVCSIndex>,
    me: Option<&str>,
    cwd: Option<&Path>,
    merging: &Merging,
    source: bool,
) -> Next {
    match chain_of_target(target, layout, held, index, me, cwd, merging, false, source) {
        Ok(result) => result.into(),
        Err(next) => next,
    }
}

/// The chain a target names, with how the file it names stands.
///
/// `unjoined` asks for the variants no link reaches too, which only a drawing reads: the shape of the
/// chain is the same either way. `source` is whether the drawing shows each row's source capsule:
/// when it does not, the variant graph the capsules are read from is not built at all.
fn chain_of_target(
    target: &str,
    layout: &Layout,
    held: &Workspace,
    index: &mut LazyRes<ResVCSIndex>,
    me: Option<&str>,
    cwd: Option<&Path>,
    merging: &Merging,
    unjoined: bool,
    source: bool,
) -> Result<ResultVcsIndexLookback, Next> {
    let Some(index) = index.get_ref().as_ref() else {
        return Err(ErrorVcsIndexNoIndex.into());
    };
    // `?` would need a conversion this function does not have: a failure becomes the command's answer
    // through the `#[renderer]` the routeified command is wired with, and this answers a result the
    // command wraps.
    #[allow(clippy::question_mark)]
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(error) => return Err(error.into()),
    };

    let remote = tracked_layout(held);
    let found = match found(
        target,
        layout,
        remote.as_ref().map(|(_, layout)| layout),
        held,
        Some(index),
        cwd,
    ) {
        Ok(found) => found,
        Err(cause) => {
            return Err(ErrorStatusTarget {
                target: target.to_owned(),
                cause,
            }
            .into());
        }
    };

    // Where the Vault's own Layout stands for this entry: the version it records, when it records
    // one. What the chain is read for is where the Vault is, so a target naming an entry the Vault
    // knows about is answered with the mark that says so.
    let origin = found.id.and_then(|id| {
        if let Some((vault, remote)) = remote.as_ref()
            && let Some(version) = remote.entry(id).map(|data| data.version())
            && version != [0; 32]
        {
            return Some((vault.as_str(), version));
        }

        None
    });
    let id = found.id;
    let editing = found.editing;
    let owner = found.owner;
    let shown_version = found.key.hex();

    let mut result = match from_object(index, &runtime, found.key, origin, unjoined) {
        Ok(result) => result,
        Err(cause) => return Err(ErrorVcsIndexRead::new(cause).into()),
    };
    if source {
        result.sources = sources_of(held, layout, id);
    }
    result.refs = local_refs(
        held,
        layout,
        id,
        &shown_version,
        remote.as_ref().map(|(_, layout)| layout),
    )?;
    result.owner.clone_from(&owner);
    if editing {
        result.editing();
    }
    if let Some(id) = id {
        result.local = layout.path_of(id).map(|path| path.as_str().to_owned());
        result.standing(standing(
            id,
            editing,
            layout,
            remote.as_ref(),
            index,
            &runtime,
            me,
            merging,
            owner.as_deref(),
        ));
    }

    Ok(result)
}

/// The names this Workspace gives the tree `id`, drawn on the version the chain shows.
///
/// A name is read only in a Workspace: a Vault's Layout is a copy of what the Vault holds, and the
/// names are this side's own. `current` is drawn only while the tree it names has no upstream entry,
/// since a name that has done its work is stale rather than wrong and is not a name of this chain
/// any more.
///
/// # Errors
///
/// Renders [`ErrorStatusRef`] when a name on disk does not read, since a status that guessed past a
/// broken name would draw a chain with a name it cannot show.
fn local_refs(
    held: &Workspace,
    layout: &Layout,
    id: Option<Uuid>,
    version: &str,
    remote: Option<&Layout>,
) -> Result<Vec<StatusRef>, Next> {
    let Some(id) = id else {
        return Ok(Vec::new());
    };
    let mut names: Vec<StatusRef> = Vec::new();

    let refs = tree_refs::refs(held.get_root()).map_err(|error| -> Next {
        let path = match &error {
            tree_refs::RefError::Malformed { path } => path.clone(),
            other => other.to_string(),
        };

        ErrorStatusRef { path }.into()
    })?;

    // A ref naming the tree is an upstream name for it, so the pending name has done its work and
    // is stale: drawing both would say the tree has two names where one is no longer needed.
    let upstream_named = refs.iter().any(|tree_ref| tree_ref.id == id);

    for tree_ref in refs {
        if tree_ref.id == id {
            names.push(StatusRef {
                name: tree_ref.name.to_string(),
                version: version.to_owned(),
                current: false,
            });
        }
    }

    if !upstream_named
        && layout.id_of(&LayoutPath::root()) == Some(id)
        && remote.is_none_or(|remote| remote.entry(id).is_none())
        && let Ok(Some(name)) = tree_refs::current(held.get_root())
    {
        names.push(StatusRef {
            name: name.to_string(),
            version: version.to_owned(),
            current: true,
        });
    }

    Ok(names)
}

/// Error: a local tree ref does not read.
#[derive(Grouped)]
pub struct ErrorStatusRef {
    /// The file that does not read, or the name that cannot be one.
    path: String,
}

impl Failure for ErrorStatusRef {
    fn name(&self) -> &'static str {
        "error_status_ref"
    }

    fn reason(&self) -> String {
        t!("status.err_ref_malformed", path = self.path)
            .trim()
            .to_string()
    }
}

failure!(ErrorStatusRef);

#[renderer(buffer)]
pub fn render_error_status_ref(error: ErrorStatusRef, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("status.err_ref_malformed_help").trim()));
    ec.exit_code = EC_ERR_LAYOUT;
}

/// The entries a chain's source capsules are read from.
///
/// The capsules are drawn from the same graph the Desktop draws, so a row names every side that
/// holds it rather than only the file the lookback was asked from. A graph that cannot be read
/// leaves the capsules out rather than failing the status, since the chain itself is still right.
fn sources_of(held: &Workspace, layout: &Layout, id: Option<Uuid>) -> Vec<SourceEntry> {
    let Some(id) = id else {
        return Vec::new();
    };
    let Some(path) = layout.path_of(id) else {
        return Vec::new();
    };

    let focus = [VariantGraphFocus {
        side: VariantGraphSide::Local,
        path: path.as_str().to_owned(),
    }];
    let window = VariantGraphWindow {
        back: 64,
        forward: 0,
        joins: true,
        branches: true,
        max_nodes: 400,
    };

    let Ok(graph) = locate_variant_graph_without_existence(held.get_root(), &window, &focus) else {
        return Vec::new();
    };

    let mut versions = HashMap::new();
    for index in 0..graph.version_count() {
        if let Some(version) = graph.version_at(index) {
            versions.insert(version.hash(), version.variant());
        }
    }

    let mut sources = Vec::new();
    for index in 0..graph.entry_count() {
        let Some(entry) = graph.entry_at(index) else {
            continue;
        };
        let Some(variant) = versions.get(&entry.version()) else {
            continue;
        };

        sources.push(SourceEntry {
            variant: variant.clone(),
            side: entry.side(),
            path: entry.path(),
            uuid: entry.uuid(),
        });
    }

    sources
}

/// Draws the chain the target names with the variants no link reaches added to it.
///
/// The target names what a lookback would draw, and the chain is read the same way; what is added is
/// the other half of it, the variants no link points at, each at the level of the version it is based
/// on. What `--json` prints is still the listing of them, and the drawing is the chain they belong to.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexNoIndex`] when there is no index, [`ErrorStatusTarget`] when the target
/// names nothing a chain hangs from, and [`ErrorVcsIndexRead`] when the index cannot be read.
#[routeify]
fn unjoined_of(
    target: &str,
    layout: &Layout,
    held: &Workspace,
    index: &mut LazyRes<ResVCSIndex>,
    me: Option<&str>,
    cwd: Option<&Path>,
    merging: &Merging,
    source: bool,
) -> Next {
    let chain = match chain_of_target(target, layout, held, index, me, cwd, merging, true, source) {
        Ok(chain) => chain,
        Err(next) => return next,
    };

    let variants = chain
        .unjoined
        .iter()
        .map(|variant| UnjoinedVariant {
            version_hash: variant.version.clone(),
            version_number: variant.number,
            variant_hash: variant.variant.hash.clone(),
            creator: variant.variant.creator.clone(),
            message: variant.variant.message.clone(),
        })
        .collect();

    ResultStatusUnjoined { variants, chain }.into()
}

/// How the file the target named stands, for the lines drawn above its chain.
///
/// The Vault's copy is what ownership and the version to compare are read from. A Layout that tracks
/// no Vault, or one whose copy does not hold the entry, falls back to what this Layout itself says,
/// and there is then no version to compare: the state says who holds the file and whether it was
/// changed, and nothing about how far the two sides are apart.
fn standing(
    id: Uuid,
    modified: bool,
    layout: &Layout,
    remote: Option<&(String, Layout)>,
    index: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
    me: Option<&str>,
    merging: &Merging,
    owner: Option<&str>,
) -> Standing {
    let local = layout
        .entry(id)
        .map(|data| data.version())
        .filter(|version| *version != [0; 32]);

    let (vault, holder, source, upstream) = match remote {
        Some((vault, copy)) => {
            let data = copy.entry(id);

            (
                vault.clone(),
                data.as_ref()
                    .and_then(|data| data.owner().map(str::to_owned)),
                copy.path_of(id).map(|path| path.as_str().to_owned()),
                data.map(|data| data.version())
                    .filter(|version| *version != [0; 32]),
            )
        }
        None => (
            String::new(),
            layout
                .entry(id)
                .and_then(|data| data.owner().map(str::to_owned)),
            None,
            None,
        ),
    };

    // A position a tree holds has no Layout entry of its own; the record it carries is who holds
    // it when neither this Layout nor the Vault's copy names the same `Uuid`.
    let holder = holder.or_else(|| owner.map(str::to_owned));

    let (relation, distance) = match (local, upstream) {
        (Some(local), Some(upstream)) => apart(index, runtime, &local, &upstream),
        _ => (StandingRelation::Unknown, None),
    };

    Standing {
        vault,
        source,
        mine: holder.is_some() && holder.as_deref() == me,
        holder,
        modified,
        relation,
        distance,
        merging: merging.at(id).map(|pending| MergeHint {
            variant: crate::vcs_index::hex(pending.variant()),
            path: merging
                .variant_path(layout, pending)
                .map_or_else(String::new, |path| path.as_str().to_owned()),
        }),
    }
}

/// How the version this Layout is at stands beside the Vault's, and how many versions apart they are.
///
/// The comparison itself is the status module's, see [`librorolala::status::compare`], and what is
/// added here is the command's own spelling of the answer: the chain drawn above a target names the
/// relation in words of its own, and the reading that calls a base wrong speaks of it in terms of the
/// work rather than of a drawing.
fn apart(
    index: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
    local: &Blake3Hash,
    upstream: &Blake3Hash,
) -> (StandingRelation, Option<u64>) {
    let base = compare(index, runtime, local, upstream);

    let relation = match base.relation {
        Relation::Same => StandingRelation::Same,
        Relation::Ahead => StandingRelation::Ahead,
        Relation::Behind => StandingRelation::Behind,
        Relation::Apart => StandingRelation::Apart,
        Relation::Unknown => StandingRelation::Unknown,
    };

    (relation, base.distance)
}

/// Groups what [`Status::standings`] read into the three lists a status draws, and nothing when
/// they agree.
///
/// The reading walks this Layout's own paths against the copy, so a path the Vault does not name
/// is counted as ahead: the Vault has never been told of it. Entries in step, and versions the
/// index cannot place, are left out, since the summary is about the work that has to move.
fn vault_relation_of(
    standings: &[(String, librorolala::status::Standing)],
) -> Option<VaultRelation> {
    let mut relation = VaultRelation {
        ahead: Vec::new(),
        behind: Vec::new(),
        apart: Vec::new(),
    };

    for (path, standing) in standings {
        let item = RelationItem {
            path: path.clone(),
            distance: standing.distance,
        };

        match standing.relation {
            Relation::Ahead => relation.ahead.push(item),
            Relation::Behind => relation.behind.push(item),
            Relation::Apart => relation.apart.push(item),
            Relation::Same | Relation::Unknown => {}
        }
    }

    if relation.ahead.is_empty() && relation.behind.is_empty() && relation.apart.is_empty() {
        return None;
    }

    relation
        .ahead
        .sort_by(|left, right| left.path.cmp(&right.path));
    relation
        .behind
        .sort_by(|left, right| left.path.cmp(&right.path));
    relation
        .apart
        .sort_by(|left, right| left.path.cmp(&right.path));

    Some(relation)
}

/// The copy of the Vault's own Layout the Layout being worked in tracks, when there is one here,
/// under the name the Vault is bound by.
///
/// A target that names a path of the Vault's is read from it. A Layout that tracks no Vault, or one
/// nobody has fetched, has no copy: what the run named is then read as something else, or refused.
fn tracked_layout(held: &Workspace) -> Option<(String, Layout)> {
    let track = held.layout_track().ok().flatten()?;
    let dir = readonly_layout_copy(held, &track, VAULT_LAYOUT_NAME)?;

    // Opened as something that has to be there: a cache directory with none of the Layout in it, one a fetch was cut
    // short of, or one an older build made, is not a copy, and opening it as a writable Layout would make one and read
    // it as a Layout holding nothing.
    Layout::open_existing(&dir)
        .ok()
        .map(|layout| (track, layout))
}

/// The paths `target` may name, in the order a run is likely to have meant them.
///
/// A name is written the way a shell writes one, against the directory the run was made in, or
/// absolute, while a Layout names a path from the Workspace root. Where the run was made is what
/// the name is read against first, since that is what the completion offered and what the commands
/// acting on the tree take. A relative name as it stands is read after, so a path written from the
/// root keeps working from anywhere in the tree. An absolute name has no such second reading: a
/// Layout path is always relative, and taking the leading separator off would name a path of the
/// root beginning with the name's own first component rather than the file that was named.
fn targets(target: &str, root: &Path, cwd: Option<&Path>) -> Vec<LayoutPath> {
    let mut paths = Vec::new();

    if let Some(cwd) = cwd {
        let root = normalize(root);
        let absolute = normalize(&resolve(cwd, target));

        // The Workspace root is the reserved path, which names the root tree when there is one;
        // a name that resolves to the root is read as it rather than as a path with no components.
        if absolute == root {
            paths.push(LayoutPath::root());
        } else if let Ok(relative) = absolute.strip_prefix(&root)
            && let Ok(path) = LayoutPath::from_relative(relative)
        {
            paths.push(path);
        }
    }

    if !Path::new(target).is_absolute()
        && let Ok(path) = LayoutPath::new(target)
        && !paths.contains(&path)
    {
        paths.push(path);
    }

    paths
}

/// The path `given` names, made absolute against the directory the run was made in.
fn resolve(cwd: &Path, given: &str) -> PathBuf {
    if Path::new(given).is_absolute() {
        PathBuf::from(given)
    } else {
        cwd.join(given)
    }
}

/// `path` with its `.` dropped and its `..` climbed, worked out lexically rather than on disk.
///
/// Working it out here, before the disk is asked anything, is what lets a name be read from where
/// the run was made even when the path it makes does not exist, a file the Layout names and the
/// tree has lost is exactly what a status is asked about.
fn normalize(path: &Path) -> PathBuf {
    let mut components: Vec<Component<'_>> = Vec::new();

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if matches!(components.last(), Some(Component::Normal(_))) => {
                components.pop();
            }
            other => components.push(other),
        }
    }

    components.into_iter().collect()
}

/// Reads what `target` names, in the order a run is likely to have meant it.
///
/// Every path is read from where the run was made first, which is how a shell writes a name and how
/// `rola track`, `rola align` and the completion read one, and a relative one is read again as it
/// stands, which is how a Layout names a path from its root. The first reading that names something
/// is what is answered, so a name means the file beside the run when there is one, and keeps meaning
/// the file at the root otherwise. A `Uuid` and a hash are read by shape and name no path at all;
/// a hash may be only the head of one, which is settled against what `index` holds last of all.
fn found(
    target: &str,
    layout: &Layout,
    remote: Option<&Layout>,
    held: &Workspace,
    index: Option<&VCSIndex>,
    cwd: Option<&Path>,
) -> Result<Found, String> {
    for path in targets(target, held.get_root(), cwd) {
        if let Some(id) = layout.id_of(&path) {
            return Ok(Found {
                key: Key::new(version_of(layout, id)?),
                editing: editing(held, layout, &path)?,
                id: Some(id),
                owner: layout
                    .entry(id)
                    .and_then(|data| data.owner().map(str::to_owned)),
            });
        }

        // A position of a tree is a place a `Uuid` sits in its own right: what it pins is the chain
        // to draw, and who holds it is read the way a reading of the work reads it — the Layout when
        // it names the same `Uuid`, the record the position carries otherwise.
        if let Some(located) = position_of(held, layout, index, &path) {
            return Ok(Found {
                key: Key::new(located.data.version()),
                editing: false,
                id: Some(located.id),
                owner: layout
                    .entry(located.id)
                    .and_then(|data| data.owner().map(str::to_owned))
                    .or_else(|| located.data.owner().map(str::to_owned)),
            });
        }

        // A path the Layout does not name is still a path of this work when the tree reading finds a
        // path it does name moved there: a move's destination is how a run asks after the file that
        // moved, since that is where it is now. What is on disk is asked before the reading is, so a
        // hash, which also reads as a path, does not walk the tree for nothing.
        if held.get_root().join(path.to_path_buf()).is_file() {
            // What is asked here is whether the tree's gain is a tracked path's move, and the
            // ignore rules have no say in that: the reading is taken unfiltered.
            let diff = tree_diff(layout, held, DEFAULT_ALIKE, &IgnoreRuleSet::empty())
                .map_err(|error| error.to_string())?;

            if let Some(rename) = diff.renamed.iter().find(|rename| rename.to == path)
                && let Some(id) = layout.id_of(&rename.from)
            {
                return Ok(Found {
                    key: Key::new(version_of(layout, id)?),
                    editing: diff.modified.contains(&rename.to),
                    id: Some(id),
                    owner: layout
                        .entry(id)
                        .and_then(|data| data.owner().map(str::to_owned)),
                });
            }
        }

        if let Some(remote) = remote
            && let Some(id) = remote.id_of(&path)
        {
            return Ok(Found {
                key: Key::new(version_of(remote, id)?),
                editing: false,
                id: Some(id),
                owner: remote
                    .entry(id)
                    .and_then(|data| data.owner().map(str::to_owned)),
            });
        }
    }

    if looks_like_uuid_head(target) || Uuid::parse_str(target).is_ok() {
        let mut candidates: Vec<Uuid> = layout.entries().into_iter().map(|(id, _)| id).collect();

        if let Some(remote) = remote {
            candidates.extend(remote.entries().into_iter().map(|(id, _)| id));
        }

        candidates.sort();
        candidates.dedup();

        let id = match resolve_uuid(target, || candidates) {
            Ok(id) => id,
            Err(miss) => {
                return Err(miss.reason(target, || {
                    t!("status.err_target_names_nothing").trim().to_owned()
                }));
            }
        };

        if let Some(path) = layout.path_of(id) {
            return Ok(Found {
                key: Key::new(version_of(layout, id)?),
                editing: editing(held, layout, &path)?,
                id: Some(id),
                owner: layout
                    .entry(id)
                    .and_then(|data| data.owner().map(str::to_owned)),
            });
        }

        if let Some(remote) = remote
            && remote.entry(id).is_some()
        {
            return Ok(Found {
                key: Key::new(version_of(remote, id)?),
                editing: false,
                id: Some(id),
                owner: remote
                    .entry(id)
                    .and_then(|data| data.owner().map(str::to_owned)),
            });
        }
    }

    // A `Uuid` and a path are read by shape, so what is left is a hash: which kind of object it is
    // is what reading it settles, and one that is no chain is refused where it is read.
    match resolve_hash(target, || index_keys(index, IndexObject::Any)) {
        Ok(key) => Ok(Found {
            key,
            editing: false,
            id: None,
            owner: None,
        }),
        Err(miss) => Err(miss.reason(target, || {
            t!("status.err_target_names_nothing").trim().to_owned()
        })),
    }
}

/// The version the Layout names the entry `id` at.
///
/// A `Uuid` the Layout names but was never given a version for is one no chain hangs from: what was
/// recorded is what a lookback reads, and there is nothing recorded.
fn version_of(layout: &Layout, id: Uuid) -> Result<Blake3Hash, String> {
    let Some(data) = layout.entry(id) else {
        return Err(t!("status.err_target_no_version").trim().to_owned());
    };
    let version = data.version();

    if version == [0; 32] {
        return Err(t!("status.err_target_no_version").trim().to_owned());
    }

    Ok(version)
}

/// The position of a tree `path` names, when it names one.
///
/// A path inside a tree is read against the tree's staged structure, or what it records when
/// nothing is staged, the same way the version commands read one.
fn position_of(
    held: &Workspace,
    layout: &Layout,
    index: Option<&VCSIndex>,
    path: &LayoutPath,
) -> Option<entry::Located> {
    let index = index?;
    let store = held.storage_set().ok()?;
    let runtime = tokio::runtime::Runtime::new().ok()?;
    let scope = entry::Scope {
        workspace: held,
        layout,
        index,
        store: &store,
        runtime: &runtime,
    };

    entry::locate(&scope, path).ok().flatten()
}

/// The position of a tree the name `target` names, when it names one.
///
/// The name is read the way any target is: from where the run was made, then as it stands.
fn position_at(
    held: &Workspace,
    layout: &Layout,
    index: Option<&VCSIndex>,
    target: &str,
    cwd: Option<&Path>,
) -> Option<entry::Located> {
    for path in targets(target, held.get_root(), cwd) {
        if let Some(located) = position_of(held, layout, index, &path) {
            return Some(located);
        }
    }

    None
}

/// Whether the file at `path` has changes the Layout does not name yet.
///
/// A move whose file was edited is already among the modified: the tree reading counts a move's
/// destination there as well, since what changed is the content at the path the file is at now.
fn editing(held: &Workspace, layout: &Layout, path: &LayoutPath) -> Result<bool, String> {
    // A tree's being changed is its own reading: a staged structure, a description or a conflict is
    // work to record, and so is work its recorded structure does not hold.
    if let Some(id) = layout.id_of(path)
        && layout
            .entry(id)
            .is_some_and(|data| data.kind() == librorolala::layout::EntryKind::Tree)
    {
        let disk = held.get_root().join(path.to_path_buf());
        let Ok(tree) = Tree::open(held.get_root(), &disk) else {
            return Ok(false);
        };

        if tree.pending().map_err(|error| error.to_string())? {
            return Ok(true);
        }

        let Some(recorded) = baseline_structure(held, &tree)? else {
            return Ok(false);
        };
        let store = held.storage_set().map_err(|error| error.to_string())?;
        let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
        let positions = runtime.block_on(librorolala::tree::pinned_positions(&store, &recorded));
        let rules =
            librorolala::tree::TreeRules::workspace(tree.root(), crate::ignore::rules(held, false));
        let scanned = tree
            .scan_positions(&positions, &rules, false)
            .map_err(|error| error.to_string())?;

        return Ok(!librorolala::tree::diff(&recorded, &scanned.structure).is_empty());
    }

    // A path's being changed is read from that path alone: its cache entry answers while the
    // stamp holds, and only the path itself is read when it changed, so a target query does not
    // walk or hash the rest of the tree. The ignore rules do not govern a path the Layout names.
    modified_at(layout, held, path).map_err(|error| error.to_string())
}

/// The recorded structure of `tree`, read from the Workspace's store through its baseline.
///
/// It is `None` when the tree keeps no baseline, which is a tree whose work has never been read
/// against a version; a failure to read one is a failure of the run.
fn baseline_structure(
    held: &Workspace,
    tree: &Tree,
) -> Result<Option<librorolala::tree::TreeStructure>, String> {
    let store = held.storage_set().map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;

    runtime
        .block_on(tree.baseline().structure(&store))
        .map_err(|error| error.to_string())
}

/// One path that moved, as `status` shows it.
#[derive(Serialize)]
pub struct RenameItem {
    /// The path the Layout names it by.
    from: String,
    /// The path the tree holds it at.
    to: String,
    /// Whether it was edited as well as moved.
    modified: bool,
    /// Whether the move is one the two being the same bytes makes rather than one their likeness
    /// suggests.
    strong: bool,
}

/// Error: what the run named is nothing a chain can be looked back from.
#[derive(Grouped)]
pub struct ErrorStatusTarget {
    /// What the run named.
    pub target: String,
    /// Why nothing was read from it.
    pub cause: String,
}

impl Failure for ErrorStatusTarget {
    fn name(&self) -> &'static str {
        "error_status_target"
    }

    fn reason(&self) -> String {
        t!(
            "status.err_target",
            target = self.target,
            cause = self.cause
        )
        .trim()
        .to_string()
    }
}

failure!(ErrorStatusTarget);

#[renderer(buffer)]
pub fn render_error_status_target(error: ErrorStatusTarget, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("status.err_target_help").trim()));
    ec.exit_code = EC_ERR_LAYOUT_ARGUMENT;
}

/// The refusal for a file inside a tree, when the target names one.
///
/// A tree is one version unit, so a path of its own is not a chain to look back from: the run is
/// told to ask about the tree. A directory the run names is a chain like any other entry, and
/// answers nothing here.
fn status_tree_file(held: &Workspace, target: &str) -> Option<Next> {
    let cwd = std::env::current_dir().ok()?;
    let resolved = resolve(&cwd, target);
    Tree::locate(held.get_root(), &resolved).ok()?;

    if resolved.is_dir() {
        return None;
    }

    Some(
        ErrorStatusTreeFile {
            path: target.to_owned(),
        }
        .into(),
    )
}

/// Error: a status was asked about a file inside a tree.
#[derive(Grouped)]
pub struct ErrorStatusTreeFile {
    /// The path named.
    path: String,
}

impl Failure for ErrorStatusTreeFile {
    fn name(&self) -> &'static str {
        "error_status_tree_file"
    }

    fn reason(&self) -> String {
        t!("status.err_tree_file", path = self.path)
            .trim()
            .to_string()
    }
}

failure!(ErrorStatusTreeFile);

#[renderer(buffer)]
pub fn render_error_status_tree_file(error: ErrorStatusTreeFile, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("status.err_tree_file_help").trim()));
    ec.exit_code = crate::exit_codes::EC_ERR_TREE_ARGUMENT;
}

/// The tree a run is standing in, when it is standing in one, read as a tree's status.
///
/// It answers nothing when the run is not inside a tree, so the Workspace reading goes on as it
/// would have; what it answers is what the run ends with, whether that is a reading or a refusal.
fn status_in_tree(
    held: &Workspace,
    layout: &Layout,
    account: &mut LazyRes<ResCurrentAccount>,
    index: &mut LazyRes<ResVCSIndex>,
    storage: &mut LazyRes<ResStorageSet>,
    include_ignored: bool,
) -> Option<Next> {
    let cwd = std::env::current_dir().ok()?;
    let tree = Tree::locate(held.get_root(), &cwd).ok()?;

    let Some(store): Option<&StorageSet> = storage.get_ref().storage() else {
        return Some(ErrorLayoutFailed::new(t!("status.err_no_store").trim().to_string()).into());
    };
    let Some(index) = index.get_ref().as_ref() else {
        return Some(ErrorLayoutFailed::new(t!("status.err_no_index").trim().to_string()).into());
    };

    let rules = crate::ignore::rules(held, include_ignored);
    let me = account.get_ref().must_bind().ok();
    let me = me.as_deref();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return Some(ErrorLayoutFailed::new(error.to_string()).into()),
    };
    let wrong = librorolala::status::tree_is_wrong(held, layout, &tree, me, Some(index), &runtime);

    let mut status =
        match runtime.block_on(tree.status(layout, index, store, rules, include_ignored)) {
            Ok(status) => status,
            Err(error) => return Some(ErrorLayoutFailed::new(error.to_string()).into()),
        };
    status.wrong = wrong;

    match shown(&tree) {
        Ok(path) => Some(ResultStatusTree { path, status }.into()),
        Err(next) => Some(next),
    }
}

/// How the trees of the Workspace stand: their structural lines, their content lines, and the
/// changes at their positions.
type TreeReading = (
    Vec<TreeStructuralLine>,
    Vec<TreeContentLine>,
    Vec<StatusEntryRecord>,
);

#[cfg(test)]
thread_local! {
    /// How many times a tree reading loaded the Workspace's rules on this test thread, so a test
    /// can say a reading loads them once however many trees it reads.
    static WORKSPACE_RULES_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Workspace's rules a tree reading hands every tree.
///
/// A tree's own `.rolaignore` files are read as the tree is walked, so the Workspace's rules are
/// read once for the whole reading and shared with every tree by cloning.
fn workspace_rules(held: &Workspace, include_ignored: bool) -> IgnoreRuleSet {
    #[cfg(test)]
    WORKSPACE_RULES_LOADS.with(|loads| loads.set(loads.get() + 1));

    crate::ignore::rules(held, include_ignored)
}

/// Clears what a test thread counted before a tree reading.
#[cfg(test)]
fn reset_workspace_rules_loads() {
    WORKSPACE_RULES_LOADS.with(|loads| loads.set(0));
}

/// How many Workspace rule loads the tree reading on this test thread made.
#[cfg(test)]
fn workspace_rules_loads() -> usize {
    WORKSPACE_RULES_LOADS.with(std::cell::Cell::get)
}

/// How the trees of the Workspace stand, beside the Layout and in their own work.
///
/// A tree the Layout records and the work does not hold is a lost tree; a directory holding a tree
/// mark the Layout does not name is an added one. Both are structural, and are drawn among the other
/// structural changes rather than in a block of their own. A tree the work holds is content: its own
/// reading says how much is staged, changed, untracked or in conflict, and a clean tree is no line at
/// all, since a reading of the Workspace is about what there is to do.
///
/// The positions of those trees are collected for the structured answer: a change a tree's own
/// reading finds at one of its positions is one place a `Uuid` sits. The human drawing leaves that
/// detail to `rola tree status` and lets the tree's content line stand for the counts.
fn tree_reading(
    held: &Workspace,
    layout: &Layout,
    status: &Status,
    index: Option<&VCSIndex>,
    store: Option<&StorageSet>,
    include_ignored: bool,
) -> Result<TreeReading, String> {
    let Some(index) = index else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    let Some(store) = store else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };

    let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
    let root = held.get_root();
    let mut structural = Vec::new();
    let mut content = Vec::new();
    let mut entries = Vec::new();
    // The Workspace's rules are the same for every tree of the reading: a tree's own rules are read
    // as each tree is walked, so the Workspace's are loaded once here rather than per tree.
    let rules = workspace_rules(held, include_ignored);

    for (id, data) in layout.entries() {
        if data.kind() != librorolala::layout::EntryKind::Tree {
            continue;
        }
        let Some(path) = layout.path_of(id) else {
            continue;
        };

        let disk = root.join(path.to_path_buf());
        if !disk.is_dir() {
            structural.push(TreeStructuralLine {
                path: path.as_str().to_owned(),
                change: "lost",
            });

            continue;
        }

        let Ok(tree) = Tree::open(root, &disk) else {
            structural.push(TreeStructuralLine {
                path: path.as_str().to_owned(),
                change: "lost",
            });

            continue;
        };

        let status = runtime
            .block_on(tree.status(layout, index, store, rules.clone(), include_ignored))
            .map_err(|error| error.to_string())?;

        push_positions(&mut entries, &path, true, &status.staged);
        push_positions(&mut entries, &path, false, &status.unstaged);

        if status.is_clean() {
            continue;
        }

        content.push(TreeContentLine {
            path: path.as_str().to_owned(),
            staged: status.staged.len(),
            unstaged: status.unstaged.len(),
            untracked: status.untracked.len(),
            conflicts: status.conflicts.len(),
            unstaged_change: summarize_unstaged(&status.unstaged),
        });
    }

    // The reading already says which marked directories the Layout does not name, so it is asked
    // rather than the tree walked a second time: one list answers both a file and a tree, and what
    // is a tree is the mark on disk.
    for path in &status.untagged {
        let disk = root.join(path);
        if librorolala::tree::marked(&disk) {
            structural.push(TreeStructuralLine {
                path: path.clone(),
                change: "added",
            });
        }
    }

    Ok((structural, content, entries))
}

/// Lists the changes a tree's reading found at its positions, one place a `Uuid` sits each.
fn push_positions(
    entries: &mut Vec<StatusEntryRecord>,
    tree: &LayoutPath,
    staged: bool,
    changes: &[Change],
) {
    for change in changes {
        let Some(record) = &change.record else {
            continue;
        };

        let update = change.update.as_ref().map(|update| match update {
            EntryUpdate::Uuid { old, new, .. } => StatusEntryMove {
                kind: "U".to_owned(),
                old: old.map_or_else(|| "-".to_owned(), |was| was.to_string()),
                new: new.to_string(),
            },
            EntryUpdate::Version { old, new, .. } => StatusEntryMove {
                kind: "V".to_owned(),
                old: Key::new(*old).to_string(),
                new: Key::new(*new).to_string(),
            },
        });

        entries.push(StatusEntryRecord {
            kind: "entry",
            path: under_tree(tree, &change.path),
            tree: tree.as_str().to_owned(),
            old_path: change.old_path.as_deref().map(|old| under_tree(tree, old)),
            staged,
            change: change.status().to_owned(),
            uuid: record.id().to_string(),
            version: Key::new(record.version()).to_string(),
            target_kind: match record.kind() {
                librorolala::layout::EntryKind::File => "file",
                librorolala::layout::EntryKind::Tree => "tree",
            }
            .to_owned(),
            update,
        });
    }
}

/// `relative` under `tree`, or `relative` alone when the tree is the Workspace's own root.
fn under_tree(tree: &LayoutPath, relative: &str) -> String {
    if tree.is_root() {
        relative.to_owned()
    } else {
        format!("{}/{}", tree.as_str(), relative)
    }
}

#[cfg(test)]
mod tree_reading_tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use librorolala::ignore::IgnoreRuleSet;
    use librorolala::layout::{EntryKind as TargetKind, LayoutPath, MutableData};
    use librorolala::status::Status;
    use librorolala::storage::{RorolalaStorage, StorageSet};
    use librorolala::vcs::VCSIndex;
    use librorolala::workspace::Workspace;
    use rorolala_utils_location::Locate as _;
    use uuid::Uuid;

    use super::{reset_workspace_rules_loads, tree_reading, workspace_rules_loads};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-cmd-status-tree-reading-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// A reading of several trees loads the Workspace's rules once, and every tree still reads
    /// its own work: the rules are shared while each tree's `.rolaignore` is read during its walk.
    #[test]
    fn a_multi_tree_reading_loads_the_workspace_rules_once() {
        let dir = scratch("multi-tree");
        for (at, file) in [("alpha", "one.psd"), ("beta", "two.psd")] {
            fs::create_dir_all(dir.join(at).join(".rola-tree")).unwrap();
            fs::write(dir.join(at).join(".rolaignore"), "*.tmp\n").unwrap();
            fs::write(dir.join(at).join(file), file.as_bytes()).unwrap();
            fs::write(dir.join(at).join("skip.tmp"), b"ignored by the tree").unwrap();
        }
        Workspace::create(&dir).unwrap();
        let held = Workspace::locate(&dir).unwrap();
        let layout = held.layout().unwrap();

        for (at, id) in [("alpha", Uuid::from_u128(1)), ("beta", Uuid::from_u128(2))] {
            layout
                .create_entry(
                    id,
                    MutableData::new(None, [0_u8; 32], at.to_owned()).with_kind(TargetKind::Tree),
                )
                .unwrap();
            layout
                .create_path(&LayoutPath::new(at).unwrap(), id)
                .unwrap();
        }

        let index = VCSIndex::create(dir.join(".rola/index"));
        let store = StorageSet::sole(RorolalaStorage::create(dir.join(".rola/storage")));
        let status = Status::read(&held, &layout, None, None, &IgnoreRuleSet::empty()).unwrap();

        reset_workspace_rules_loads();
        let (_, content, _) =
            tree_reading(&held, &layout, &status, Some(&index), Some(&store), false).unwrap();

        assert_eq!(workspace_rules_loads(), 1);
        assert_eq!(content.len(), 2);
        let mut paths: Vec<&str> = content.iter().map(|line| line.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["alpha", "beta"]);
        // Each tree reports its own rules file and its one file as work the reading does not name.
        assert!(content.iter().all(|line| line.untracked == 2));

        let _ = fs::remove_dir_all(&dir);
    }
}

/// Takes the trees out of the path lists, since a tree's structural line is the whole of what the
/// structural block says about it, and drops a structural line for a tree the reading found a move
/// for: the move is drawn as the move rather than as its two ends.
fn without_tree_duplicates(
    status: &Status,
    trees: Vec<TreeStructuralLine>,
) -> (Vec<TreeStructuralLine>, Vec<String>, Vec<String>) {
    let renamed_from: BTreeSet<&str> = status
        .renamed
        .iter()
        .map(|rename| rename.from.as_str())
        .collect();
    let renamed_to: BTreeSet<&str> = status
        .renamed
        .iter()
        .map(|rename| rename.to.as_str())
        .collect();
    let trees: Vec<TreeStructuralLine> = trees
        .into_iter()
        .filter(|tree| match tree.change {
            "lost" => !renamed_from.contains(tree.path.as_str()),
            "added" => !renamed_to.contains(tree.path.as_str()),
            _ => true,
        })
        .collect();
    let tree_paths: BTreeSet<&str> = trees.iter().map(|tree| tree.path.as_str()).collect();

    let lost = status
        .lost
        .iter()
        .filter(|path| !tree_paths.contains(path.as_str()))
        .cloned()
        .collect();
    let untagged = status
        .untagged
        .iter()
        .filter(|path| !tree_paths.contains(path.as_str()))
        .cloned()
        .collect();

    (trees, lost, untagged)
}

/// Result: how a tree stands, as `rola status` draws it when the run is inside one.
#[derive(Grouped, StructuralData, serde::Serialize)]
pub struct ResultStatusTree {
    /// The tree as a person knows it.
    path: String,
    /// How its work stands.
    status: TreeStatus,
}

#[renderer(buffer)]
pub fn render_result_status_tree(result: ResultStatusTree, ec: &mut ResExitCode) {
    for line in tree_drawing(&result.path, &result.status) {
        r_println!("{line}");
    }

    let _ = ec;
}

/// One tree the Layout and the work disagree about structurally.
#[derive(Serialize)]
pub struct TreeStructuralLine {
    /// The tree's path in the Layout, or where the work holds it.
    path: String,
    /// What the disagreement is: `added` for a tree the work holds and the Layout does not, `lost`
    /// for one the Layout names and the work does not.
    change: &'static str,
}

/// One tree whose own reading finds work to record.
#[derive(Serialize)]
pub struct TreeContentLine {
    /// The tree's path in the Layout.
    path: String,
    /// How many paths are staged.
    staged: usize,
    /// How many paths changed and were not staged.
    unstaged: usize,
    /// How many paths the tree holds and nothing staged has.
    untracked: usize,
    /// How many paths a merge left in conflict.
    conflicts: usize,
    /// The kind of the unstaged changes, as the line's leading mark reads it.
    #[serde(skip)]
    unstaged_change: TreeChange,
}

/// The kind of change a tree's unstaged work is made of.
#[derive(Clone, Copy)]
enum TreeChange {
    /// Nothing is unstaged.
    None,
    /// Every unstaged path was added.
    Added,
    /// Every unstaged path was deleted.
    Deleted,
    /// Every unstaged path was modified in place.
    Modified,
    /// More than one kind is unstaged.
    Mixed,
}

/// Summarizes a tree's unstaged changes as the one kind its leading mark can show.
fn summarize_unstaged(changes: &[Change]) -> TreeChange {
    let mut added = false;
    let mut deleted = false;
    let mut modified = false;

    for change in changes {
        match change.change {
            ChangeKind::Added => added = true,
            ChangeKind::Deleted => deleted = true,
            ChangeKind::Modified
            | ChangeKind::Metadata
            | ChangeKind::TypeChanged
            | ChangeKind::Renamed => modified = true,
        }
    }

    match (added, deleted, modified) {
        (false, false, false) => TreeChange::None,
        (true, false, false) => TreeChange::Added,
        (false, true, false) => TreeChange::Deleted,
        (false, false, true) => TreeChange::Modified,
        _ => TreeChange::Mixed,
    }
}

/// The leading mark a tree's content line is drawn with: a bright colour and one symbol.
fn tree_mark(tree: &TreeContentLine) -> (&'static str, char) {
    if tree.staged > 0 {
        return if tree.unstaged == 0 && tree.untracked == 0 && tree.conflicts == 0 {
            ("GREEN", '*')
        } else {
            ("YELLOW", '-')
        };
    }

    match tree.unstaged_change {
        TreeChange::Added => ("GREEN", '?'),
        TreeChange::Deleted => ("RED", '?'),
        TreeChange::Modified | TreeChange::Mixed => ("YELLOW", '?'),
        TreeChange::None => {
            if tree.untracked > 0 {
                ("GREEN", '?')
            } else {
                ("YELLOW", '?')
            }
        }
    }
}

/// Result: how the tree stood beside the Layout.
///
/// The reading is the same one `rola layout tree-diff` gives, so what a `--json` run reads here is
/// what a reader of that command would: every path the two disagree about, with `modified` holding
/// the ones that changed where they were as well as the destinations of moves, except the ones the
/// fetched copy says are not this account's, which are held apart in `unowned` rather than counted
/// among the run's own work.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultStatus {
    /// Paths the Layout names that the tree does not hold.
    lost: Vec<String>,
    /// Paths the tree holds that the Layout does not name.
    untagged: Vec<String>,
    /// Paths that changed where they were, including the destinations of moves.
    modified: Vec<String>,
    /// Paths that moved.
    renamed: Vec<RenameItem>,
    /// Paths the fetched copy of the Vault's Layout says another account holds.
    unowned: Vec<String>,
    /// Paths the fetched copy leaves unheld, which changed here and are this account's to claim first.
    unclaimed: Vec<String>,
    /// Trees the Layout and the work disagree about structurally, one line each.
    trees_structural: Vec<TreeStructuralLine>,
    /// Trees whose own reading finds work to record, one line each.
    trees_content: Vec<TreeContentLine>,
    /// Changes to the positions the trees hold, one place a `Uuid` sits each.
    ///
    /// The structured answer carries each change; the human drawing folds them into the tree's
    /// content line, and `rola tree status` says what changed at them.
    entries: Vec<StatusEntryRecord>,
    /// Files a variant is waiting to be joined into, and the variant waiting.
    merging: Vec<MergingItem>,
    /// Merges that cannot go on, one line each.
    broken: Vec<String>,
    /// Merges that cannot go on, with the parts their lines can still name.
    #[serde(skip)]
    broken_items: Vec<BrokenItem>,
    /// How the entries stand beside the Vault's copy, when its copy is here.
    vault: Option<VaultRelation>,
}

/// One path a status found, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusPathRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path.
    path: String,
}

/// One move a status found, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusRenameRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path the Layout names it by.
    from: String,
    /// The path the tree holds it at.
    to: String,
    /// Whether it was edited as well as moved.
    modified: bool,
    /// Whether the move is one the two being the same bytes makes.
    strong: bool,
}

/// One tree the Layout and the work disagree about, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusTreeStructuralRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The tree's path.
    path: String,
    /// What the disagreement is.
    change: &'static str,
}

/// One tree whose own reading finds work to record, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusTreeContentRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The tree's path.
    path: String,
    /// How many paths are staged.
    staged: usize,
    /// How many paths changed and were not staged.
    unstaged: usize,
    /// How many paths the tree holds and nothing staged has.
    untracked: usize,
    /// How many paths a merge left in conflict.
    conflicts: usize,
}

/// One change to a position of a tree, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusEntryRecord {
    /// Which list it came from: a position is always `entry`.
    kind: &'static str,
    /// Where the position sits in the Workspace: the tree's path, and its path under the tree.
    path: String,
    /// The tree the position belongs to, as the Layout names it.
    ///
    /// The structured answer carries the full path and leaves the tree out; the human drawing
    /// groups the positions under the tree's own line by it.
    #[serde(skip)]
    tree: String,
    /// Where the position was, when a move is what the reading found.
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
    /// Whether the change is between the recorded version and what is staged.
    staged: bool,
    /// What happened to it: `added`, `modified`, `deleted`, `metadata`, `type_changed` or
    /// `renamed`.
    change: String,
    /// The identity the position follows.
    uuid: String,
    /// The version it pins, as every other key is written.
    version: String,
    /// What the position projects to: `file` or `tree`.
    target_kind: String,
    /// What moved at the position, when a change to its record is what the reading found.
    update: Option<StatusEntryMove>,
}

/// What moved at a position, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusEntryMove {
    /// `U` for a `Uuid` that changed, `V` for a version that moved.
    kind: String,
    /// What it was before, or `-` for a path that held no position.
    old: String,
    /// What it is now.
    new: String,
}

/// One variant waiting to be joined, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusMergingRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The file it is to be joined into.
    target: String,
    /// The variant that was brought in.
    variant: String,
    /// The path its file lies at.
    path: String,
    /// Where the tree holds its file now, when a move was found.
    moved: Option<String>,
}

/// One merge that cannot go on, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusBrokenRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The reason it cannot go on.
    reason: String,
}

/// One entry's standing beside the Vault, as a streamed record.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct StatusRelationRecord {
    /// Which list it came from.
    kind: &'static str,
    /// The path this Layout names it by.
    path: String,
    /// How many versions apart the two are, when the chain says.
    distance: Option<u64>,
}

/// Emits one record a line for a structural run.
fn emit_status(result: &ResultStatus) {
    mingling::begin_stream::<crate::ThisProgram>();

    for path in &result.lost {
        render!(&StatusPathRecord {
            kind: "lost",
            path: path.clone(),
        });
    }
    for path in &result.untagged {
        render!(&StatusPathRecord {
            kind: "untagged",
            path: path.clone(),
        });
    }
    for path in &result.modified {
        render!(&StatusPathRecord {
            kind: "modified",
            path: path.clone(),
        });
    }
    for rename in &result.renamed {
        render!(&StatusRenameRecord {
            kind: "renamed",
            from: rename.from.clone(),
            to: rename.to.clone(),
            modified: rename.modified,
            strong: rename.strong,
        });
    }
    for path in &result.unowned {
        render!(&StatusPathRecord {
            kind: "unowned",
            path: path.clone(),
        });
    }
    for path in &result.unclaimed {
        render!(&StatusPathRecord {
            kind: "unclaimed",
            path: path.clone(),
        });
    }
    for line in &result.trees_structural {
        render!(&StatusTreeStructuralRecord {
            kind: "trees_structural",
            path: line.path.clone(),
            change: line.change,
        });
    }
    for line in &result.trees_content {
        render!(&StatusTreeContentRecord {
            kind: "trees_content",
            path: line.path.clone(),
            staged: line.staged,
            unstaged: line.unstaged,
            untracked: line.untracked,
            conflicts: line.conflicts,
        });
    }
    for entry in &result.entries {
        render!(entry);
    }
    for item in &result.merging {
        render!(&StatusMergingRecord {
            kind: "merging",
            target: item.target.clone(),
            variant: item.variant.clone(),
            path: item.path.clone(),
            moved: item.moved.clone(),
        });
    }
    for reason in &result.broken {
        render!(&StatusBrokenRecord {
            kind: "broken",
            reason: reason.clone(),
        });
    }
    if let Some(vault) = &result.vault {
        for item in &vault.ahead {
            render!(&StatusRelationRecord {
                kind: "vault_ahead",
                path: item.path.clone(),
                distance: item.distance,
            });
        }
        for item in &vault.behind {
            render!(&StatusRelationRecord {
                kind: "vault_behind",
                path: item.path.clone(),
                distance: item.distance,
            });
        }
        for item in &vault.apart {
            render!(&StatusRelationRecord {
                kind: "vault_apart",
                path: item.path.clone(),
                distance: item.distance,
            });
        }
    }
}

/// What one path is drawn as, in the plain listing and in the stream's fallback.
#[renderer(buffer)]
pub fn render_status_path(record: StatusPathRecord) {
    r_println!("{} {}", record.kind, record.path);
}

/// What one move is drawn as.
#[renderer(buffer)]
pub fn render_status_rename(record: StatusRenameRecord) {
    r_println!("rename {} -> {}", record.from, record.to);
}

/// What one structural tree is drawn as.
#[renderer(buffer)]
pub fn render_status_tree_structural(record: StatusTreeStructuralRecord) {
    r_println!("{} {}", record.kind, record.path);
}

/// What one content tree is drawn as.
#[renderer(buffer)]
pub fn render_status_tree_content(record: StatusTreeContentRecord) {
    r_println!("{} {}", record.kind, record.path);
}

/// What one waiting variant is drawn as.
#[renderer(buffer)]
pub fn render_status_merging(record: StatusMergingRecord) {
    r_println!("merging {}", record.target);
}

/// What one broken merge is drawn as.
#[renderer(buffer)]
pub fn render_status_broken(record: StatusBrokenRecord) {
    r_println!("{}", record.reason);
}

/// What one standing beside the Vault is drawn as.
#[renderer(buffer)]
pub fn render_status_relation(record: StatusRelationRecord) {
    r_println!("{} {}", record.kind, record.path);
}

/// One entry this side and the Vault do not agree on.
#[derive(Serialize)]
pub struct RelationItem {
    /// The path this Layout names it by.
    path: String,
    /// How many versions apart the two are, when the chain says.
    distance: Option<u64>,
}

/// How the entries both sides name stand beside one another.
///
/// A path the Vault does not name is ahead, since the Vault has never been told of it; an entry in
/// step, or one the index cannot place, is in none of the three lists.
#[derive(Serialize)]
pub struct VaultRelation {
    /// Entries this side is ahead on.
    ahead: Vec<RelationItem>,
    /// Entries the Vault is ahead on.
    behind: Vec<RelationItem>,
    /// Entries whose two versions have diverged.
    apart: Vec<RelationItem>,
}

/// One variant waiting to be joined into one file.
#[derive(Serialize)]
pub struct MergingItem {
    /// The file it is to be joined into.
    target: String,
    /// The variant that was brought in.
    variant: String,
    /// The path its file lies at, or lay at before a move.
    path: String,
    /// Where the tree holds its file now, when a move was found.
    moved: Option<String>,
}

/// One merge that cannot go on, with the parts its line can still name.
pub struct BrokenItem {
    /// The file the variant is for, when the Layout still names it.
    target: Option<String>,
    /// The path the variant file lies at, when the reading found it.
    path: Option<String>,
    /// The variant waiting, as the hex it is named by.
    variant: String,
    /// The shortest reason the merge cannot go on.
    reason: BrokenReason,
}

/// Why a merge cannot go on, as the short phrase a broken merge line appends.
#[derive(Clone, Copy)]
pub enum BrokenReason {
    /// The target file is no longer named by the Layout.
    NoTarget,
    /// There is nowhere to hold the variant file.
    NoPlace,
    /// The variant file is gone.
    FileGone,
    /// The reading has no index.
    NoIndex,
    /// The index does not hold the variant.
    NoVariant,
    /// The variant file cannot be read.
    Unreadable,
    /// The variant file no longer holds the variant's content.
    Changed,
}

impl BrokenItem {
    /// The parts of a broken merge its line can still name.
    fn of(broken: &Broken) -> Self {
        match broken {
            Broken::NoTarget { variant } => Self {
                target: None,
                path: None,
                variant: variant.clone(),
                reason: BrokenReason::NoTarget,
            },
            Broken::NoPlace { variant, target } => Self {
                target: Some(target.clone()),
                path: None,
                variant: variant.clone(),
                reason: BrokenReason::NoPlace,
            },
            Broken::FileGone {
                target,
                path,
                variant,
            } => Self {
                target: Some(target.clone()),
                path: Some(path.clone()),
                variant: variant.clone(),
                reason: BrokenReason::FileGone,
            },
            Broken::NoIndex {
                target,
                path,
                variant,
            } => Self {
                target: Some(target.clone()),
                path: Some(path.clone()),
                variant: variant.clone(),
                reason: BrokenReason::NoIndex,
            },
            Broken::NoVariant { variant, target } => Self {
                target: Some(target.clone()),
                path: None,
                variant: variant.clone(),
                reason: BrokenReason::NoVariant,
            },
            Broken::Unreadable {
                target,
                path,
                variant,
            } => Self {
                target: Some(target.clone()),
                path: Some(path.clone()),
                variant: variant.clone(),
                reason: BrokenReason::Unreadable,
            },
            Broken::Changed {
                target,
                path,
                variant,
            } => Self {
                target: Some(target.clone()),
                path: Some(path.clone()),
                variant: variant.clone(),
                reason: BrokenReason::Changed,
            },
        }
    }
}

/// Result: one thing a variant is waiting to be joined into.
///
/// A variant file is no path the Layout names, so there is no chain to draw for it: what is said is
/// the variant it holds and the file it is waiting for, which is what a run that named it wanted.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultStatusMerge {
    /// The variant the file holds.
    variant: String,
    /// The path the variant file lies at.
    path: String,
    /// The file it is to be joined into, when the Layout still names one.
    target: Option<String>,
}

#[renderer(buffer)]
pub fn render_result_status_merge(result: ResultStatusMerge, lookback: &ResLookback) {
    r_println!(
        "{}",
        trd!(t!(
            "status.merge_variant_from",
            variant = hash_head(&result.variant),
            path = result.path
        ))
        .trim()
    );

    if lookback.hint()
        && let Some(target) = &result.target
    {
        r_println!(
            "{}",
            help_line!(t!("status.merge_variant_into", target = target).trim())
        );
    }
}

/// Result: the unjoined variants of one chain, the highest base version first.
///
/// The variants are the listing `--json` prints, and the chain is what the drawing needs: the same
/// rows a lookback draws, with the variants no link reaches added at the level of the version each of
/// them is based on.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultStatusUnjoined {
    /// The variants, one line each.
    variants: Vec<UnjoinedVariant>,
    /// The chain the variants belong to.
    #[serde(skip)]
    chain: ResultVcsIndexLookback,
}

/// One unjoined variant, with the version it is based on.
#[derive(Serialize)]
pub struct UnjoinedVariant {
    /// The hash of the version the variant is based on.
    #[serde(rename = "version_hash")]
    version_hash: String,
    /// The number of the version the variant is based on.
    #[serde(rename = "version_number")]
    version_number: u64,
    /// The variant's own hash.
    #[serde(rename = "variant_hash")]
    variant_hash: String,
    /// Who made the variant.
    creator: String,
    /// What the variant says.
    message: String,
}

#[renderer(buffer)]
pub fn render_result_status_unjoined(result: ResultStatusUnjoined, lookback: &ResLookback) {
    for line in graph::draw(&result.chain, &Options::of(lookback)) {
        r_println!("{line}");
    }
}

#[renderer(buffer)]
pub fn render_result_status(result: ResultStatus) {
    let structural = result.renamed.len()
        + result.lost.len()
        + result.untagged.len()
        + result.trees_structural.len();

    // A move's destination is already a line of its own among the moves, so what is left for the
    // content that changed is everything modified that did not move.
    let moved: BTreeSet<&str> = result
        .renamed
        .iter()
        .map(|rename| rename.to.as_str())
        .collect();
    let changed: Vec<&str> = result
        .modified
        .iter()
        .filter(|path| !moved.contains(path.as_str()))
        .map(String::as_str)
        .collect();

    let content = changed.len() + result.trees_content.len();

    // What the worktree holds is one axis, and what the two sides hold of the same entries is
    // another: a workspace with nothing unrecorded can still be behind the Vault.
    let local = structural > 0
        || content > 0
        || !result.entries.is_empty()
        || !result.unowned.is_empty()
        || !result.unclaimed.is_empty()
        || !result.merging.is_empty()
        || !result.broken_items.is_empty();

    if !local && result.vault.is_none() {
        r_println!("{}", trd!(t!("status.clean")).trim());
    } else {
        if !local {
            r_println!("{}", trd!(t!("status.clean")).trim());
        }
        let unowned = !result.unowned.is_empty();
        let unclaimed = !result.unclaimed.is_empty();
        let merging = !result.merging.is_empty() || !result.broken_items.is_empty();

        // What is being merged is said first: it is work already under way, and what the next
        // `rola track` of the file would record.
        if merging {
            r_println!(
                "{}",
                trd!(t!(
                    "status.header_merging",
                    count = result.merging.len() + result.broken_items.len()
                ))
                .trim()
            );
            r_println!("{}", trd!(t!("status.body_merging")).trim());
            r_println!("");

            for item in &result.merging {
                r_println!("{}", trd!(merge_line(item)));

                // Where the file moved from and to is said on a line of its own: the merge line
                // already names the variant file, and this says where the tree holds it now.
                if let Some(to) = &item.moved {
                    r_println!(
                        "{}",
                        trd!(format!("  [[BLUE]]>[[/]] {} -> {}", item.path, to))
                    );
                }
            }

            for item in &result.broken_items {
                r_println!("{}", trd!(broken_line(item)));
            }
        }

        // What must not be recorded is said first: a run that reads the rest as its work has read past
        // the one thing it is not to do.
        if unowned {
            if merging {
                r_println!("");
            }

            r_println!(
                "{}",
                trd!(t!("status.header_unowned", count = result.unowned.len())).trim()
            );
            r_println!("{}", trd!(t!("status.body_unowned")).trim());
            r_println!("");

            for path in &result.unowned {
                r_println!("{}", trd!(format!("  [[RED]]*[[/]] [[RED]]{path}[[/]]")));
            }
        }

        // What changed and is nobody's is the same refusal with a different way out: the run claims it
        // rather than asking whoever holds it, since nobody does.
        if unclaimed {
            if unowned || merging {
                r_println!("");
            }

            r_println!(
                "{}",
                trd!(t!(
                    "status.header_unclaimed",
                    count = result.unclaimed.len()
                ))
                .trim()
            );
            r_println!("{}", trd!(t!("status.body_unclaimed")).trim());
            r_println!("");

            for path in &result.unclaimed {
                r_println!("{}", trd!(format!("  [[YELLOW]]! {path}[[/]]")));
            }
        }

        if structural > 0 {
            // A blank line separates the blocks; the first block has none before it.
            if unowned || unclaimed || merging {
                r_println!("");
            }

            let header = if changed.is_empty() || result.renamed.is_empty() {
                trd!(t!("status.header_structural", count = structural))
            } else {
                trd!(t!(
                    "status.header_structural_matched",
                    count = structural,
                    renamed = result.renamed.len()
                ))
            };

            r_println!("{}", header.trim());
            r_println!("");

            let object = t!("status.tree_object");
            for tree in &result.trees_structural {
                let (color, symbol) = if tree.change == "lost" {
                    ("RED", "-")
                } else {
                    ("GREEN", "+")
                };
                r_println!(
                    "{}",
                    trd!(format!(
                        "  [[{color}]]{symbol}[[/]] {} ({object})",
                        tree.path
                    ))
                );
            }
            for rename in &result.renamed {
                let (color, symbol) = if rename.modified {
                    ("YELLOW", '*')
                } else {
                    ("BLUE", '>')
                };

                r_println!(
                    "{}",
                    trd!(format!(
                        "  [[{color}]]{symbol}[[/]] {} -> {}",
                        rename.from, rename.to
                    ))
                );
            }
            for path in &result.lost {
                r_println!("{}", trd!(format!("  [[RED]]-[[/]] {path}")));
            }
            for path in &result.untagged {
                r_println!("{}", trd!(format!("  [[GREEN]]+[[/]] {path}")));
            }
        }

        if content > 0 {
            // A blank line separates the blocks; the first block has none before it.
            if unowned || unclaimed || merging || structural > 0 {
                r_println!("");
            }

            let header = if structural == 0 {
                trd!(t!("status.header_content", count = content))
            } else {
                trd!(t!("status.header_content_more", count = content))
            };
            r_println!("{}", header.trim());
            r_println!("");

            for tree in &result.trees_content {
                let mut parts: Vec<String> = Vec::new();
                if tree.staged > 0 {
                    parts.push(
                        t!("status.tree_part_staged", count = tree.staged.to_string())
                            .trim()
                            .to_string(),
                    );
                }
                if tree.unstaged > 0 {
                    parts.push(
                        t!(
                            "status.tree_part_unstaged",
                            count = tree.unstaged.to_string()
                        )
                        .trim()
                        .to_string(),
                    );
                }
                if tree.untracked > 0 {
                    parts.push(
                        t!(
                            "status.tree_part_untracked",
                            count = tree.untracked.to_string()
                        )
                        .trim()
                        .to_string(),
                    );
                }
                if tree.conflicts > 0 {
                    parts.push(
                        t!(
                            "status.tree_part_conflicts",
                            count = tree.conflicts.to_string()
                        )
                        .trim()
                        .to_string(),
                    );
                }

                let (color, symbol) = tree_mark(tree);
                r_println!(
                    "{}",
                    trd!(format!(
                        "  [[{color}]]{symbol}[[/]] {} ({})",
                        tree.path,
                        parts.join(", ")
                    ))
                );

                for entry in result
                    .entries
                    .iter()
                    .filter(|entry| entry.tree == tree.path)
                {
                    let (color, symbol) = status_entry_mark(&entry.change, entry.staged);
                    let path = Role::Path.paint(&entry.path);
                    let uuid = Role::Identity.paint(uuid_head(&entry.uuid));
                    let version = entry
                        .version
                        .strip_prefix("blake3:")
                        .unwrap_or(&entry.version);
                    let version = Role::Revision.paint(hash_head(version));
                    let change = status_entry_change(&entry.change);
                    let line = t!(
                        "status.entry_line",
                        path = path,
                        uuid = uuid,
                        version = version,
                        change = change
                    );
                    r_println!(
                        "    {}",
                        trd!(format!("[[{color}]]{symbol}[[/]] {line}")).trim()
                    );
                }
            }

            for path in &changed {
                r_println!("{}", trd!(format!("  [[GREEN]]*[[/]] {path}")));
            }
        }

        if let Some(vault) = &result.vault {
            // The block is its own reading, so it is set off from what the worktree holds, and the
            // sentence says what the list is about before the list says which paths.
            r_println!("");

            let count = vault.ahead.len() + vault.behind.len() + vault.apart.len();
            let header = match (count, vault.apart.len()) {
                (1, 0) => trd!(t!("status.header_vault_one")),
                (1, _) => trd!(t!("status.header_vault_apart_one")),
                (_, 0) => trd!(t!("status.header_vault", count = count)),
                (_, apart) => trd!(t!(
                    "status.header_vault_apart",
                    count = count,
                    apart = apart
                )),
            };
            r_println!("{}", header.trim());
            r_println!("");

            for item in &vault.apart {
                r_println!(
                    "{}",
                    trd!(format!("  {}", t!("status.vault_apart", path = item.path)))
                );
            }

            for item in &vault.behind {
                let line = match item.distance {
                    Some(1) => t!("status.vault_behind_one", path = item.path).to_string(),
                    Some(distance) => t!(
                        "status.vault_behind_distance",
                        path = item.path,
                        distance = distance
                    )
                    .to_string(),
                    None => t!("status.vault_behind", path = item.path).to_string(),
                };

                r_println!("{}", trd!(format!("  {line}")));
            }

            for item in &vault.ahead {
                let line = match item.distance {
                    Some(1) => t!("status.vault_ahead_one", path = item.path).to_string(),
                    Some(distance) => t!(
                        "status.vault_ahead_distance",
                        path = item.path,
                        distance = distance
                    )
                    .to_string(),
                    None => t!("status.vault_ahead", path = item.path).to_string(),
                };

                r_println!("{}", trd!(format!("  {line}")));
            }
        }

        // The hints all come last: a `Help:` line in the middle of the readings reads as though it
        // belonged to the block above it rather than to the run. A run with nothing to advise writes
        // no blank line before the hints it does not have.
        let apart = result
            .vault
            .as_ref()
            .is_some_and(|vault| !vault.apart.is_empty());

        if local || apart {
            r_println!("");
        }

        if !result.unowned.is_empty() {
            r_println!("{}", help_line!(t!("status.help_unowned").trim()));
        }
        if !result.unclaimed.is_empty() {
            r_println!("{}", help_line!(t!("status.help_unclaimed").trim()));
        }
        if merging {
            if result.merging.iter().any(|item| item.moved.is_some()) {
                r_println!("{}", help_line!(t!("status.help_merging_moved").trim()));
            }

            r_println!("{}", help_line!(t!("status.help_merging").trim()));
        }
        if structural > 0 {
            let said = if changed.is_empty() {
                t!("status.help_align")
            } else {
                t!("status.help_align_both")
            };
            r_println!("{}", help_line!(said.trim()));
        }
        if content > 0 {
            r_println!("{}", help_line!(t!("status.help_track").trim()));
        }
        if result.entries.iter().any(|entry| !entry.staged) {
            r_println!("{}", help_line!(t!("status.help_track_entry").trim()));
        }
        if apart {
            r_println!("{}", help_line!(t!("status.help_apart").trim()));
        }
    }
}

/// The mark and colour a position change of the Workspace reading is drawn with.
///
/// The symbols keep the meanings `rola tree status` gives them, and the colour says which side of
/// the reading the change is on: a deleted position is red and a renamed one blue, while the rest
/// are green when staged and yellow when not.
fn status_entry_mark(change: &str, staged: bool) -> (&'static str, char) {
    let symbol = match change {
        "added" => '+',
        "deleted" => '-',
        "renamed" => '>',
        "metadata" => 'X',
        "type_changed" => 'T',
        // A modified position and any change this build does not know draw as '*'.
        _ => '*',
    };
    let color = match change {
        "deleted" => "RED",
        "renamed" => "BLUE",
        _ if staged => "GREEN",
        _ => "YELLOW",
    };

    (color, symbol)
}

/// What one position change is called in the Workspace drawing, in the run's language.
fn status_entry_change(change: &str) -> String {
    let word = match change {
        "added" => t!("status.entry_added"),
        "modified" => t!("status.entry_modified"),
        "deleted" => t!("status.entry_deleted"),
        "metadata" => t!("status.entry_metadata"),
        "type_changed" => t!("status.entry_type_changed"),
        "renamed" => t!("status.entry_renamed"),
        other => other.into(),
    };

    word.trim().to_owned()
}

/// A fabricated workspace reading for `rola renderer-probe status-workspace`.
///
/// The cases are the shapes the drawing has to lay out: a clean worktree, one holding every kind of
/// finding at once, and one whose only difference from the Vault is where the entries stand. The
/// positions are present in the reading's data; the human drawing folds them into the tree's line.
#[must_use]
pub fn probe_status_workspace(kind: usize) -> ResultStatus {
    let empty = |vault: Option<VaultRelation>| ResultStatus {
        lost: Vec::new(),
        untagged: Vec::new(),
        modified: Vec::new(),
        renamed: Vec::new(),
        unowned: Vec::new(),
        unclaimed: Vec::new(),
        trees_structural: Vec::new(),
        trees_content: Vec::new(),
        entries: Vec::new(),
        merging: Vec::new(),
        broken: Vec::new(),
        broken_items: Vec::new(),
        vault,
    };

    let broken = Broken::FileGone {
        target: "Assets/logo.psd".to_owned(),
        path: "Assets/logo.psd.variant".to_owned(),
        variant: "1b7c9d2e4f08".to_owned(),
    };

    match kind {
        1 => ResultStatus {
            lost: vec!["Assets/old.psd".to_owned()],
            untagged: vec!["Assets/new.psd".to_owned()],
            modified: vec![
                "Assets/changed.psd".to_owned(),
                "Assets/moved.psd".to_owned(),
            ],
            renamed: vec![RenameItem {
                from: "Assets/hero.psd".to_owned(),
                to: "Assets/hero-final.psd".to_owned(),
                modified: true,
                strong: true,
            }],
            unowned: vec!["Assets/someone-else.psd".to_owned()],
            unclaimed: vec!["Assets/nobody.psd".to_owned()],
            trees_structural: vec![
                TreeStructuralLine {
                    path: "Textures".to_owned(),
                    change: "lost",
                },
                TreeStructuralLine {
                    path: "Models".to_owned(),
                    change: "added",
                },
            ],
            trees_content: vec![TreeContentLine {
                path: "Renders".to_owned(),
                staged: 2,
                unstaged: 1,
                untracked: 3,
                conflicts: 1,
                unstaged_change: TreeChange::Modified,
            }],
            // The drawing folds these into the tree's content line; the structured reading keeps them.
            entries: vec![
                StatusEntryRecord {
                    kind: "entry",
                    path: "Renders/doc.psd".to_owned(),
                    tree: "Renders".to_owned(),
                    old_path: None,
                    staged: true,
                    change: "modified".to_owned(),
                    uuid: "00000000-0000-0000-0000-000000000007".to_owned(),
                    version: "blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned(),
                    target_kind: "file".to_owned(),
                    update: Some(StatusEntryMove {
                        kind: "V".to_owned(),
                        old: "blake3:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_owned(),
                        new: "blake3:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned(),
                    }),
                },
                StatusEntryRecord {
                    kind: "entry",
                    path: "Renders/plain.txt".to_owned(),
                    tree: "Renders".to_owned(),
                    old_path: None,
                    staged: false,
                    change: "modified".to_owned(),
                    uuid: "00000000-0000-0000-0000-000000000008".to_owned(),
                    version: "blake3:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".to_owned(),
                    target_kind: "file".to_owned(),
                    update: None,
                },
            ],
            merging: vec![MergingItem {
                target: "Assets/hero.psd".to_owned(),
                variant: "9f3a2c4d5e6f".to_owned(),
                path: "Assets/hero.psd.variant".to_owned(),
                moved: None,
            }],
            broken: vec![broken_said(&broken)],
            broken_items: vec![BrokenItem::of(&broken)],
            vault: Some(VaultRelation {
                ahead: vec![RelationItem {
                    path: "Assets/ahead.psd".to_owned(),
                    distance: Some(2),
                }],
                behind: vec![RelationItem {
                    path: "Assets/behind.psd".to_owned(),
                    distance: None,
                }],
                apart: vec![RelationItem {
                    path: "Assets/apart.psd".to_owned(),
                    distance: None,
                }],
            }),
        },
        2 => empty(Some(VaultRelation {
            ahead: vec![RelationItem {
                path: "Assets/ahead.psd".to_owned(),
                distance: Some(1),
            }],
            behind: vec![RelationItem {
                path: "Assets/behind.psd".to_owned(),
                distance: None,
            }],
            apart: vec![RelationItem {
                path: "Assets/apart.psd".to_owned(),
                distance: None,
            }],
        })),
        _ => empty(None),
    }
}

/// The record a fabricated position carries.
fn probe_record(id: u128, kind: TargetKind, version: u8, projection: u8) -> EntryRecord {
    let data =
        MutableData::new(Some("alice".to_owned()), [version; 32], "a position").with_kind(kind);

    // UNWRAP: the fixed version and projection are non-zero, so the record is well formed.
    EntryRecord::of(Uuid::from_u128(id), &data, Key::new([projection; 32]))
        .expect("a fabricated position record is well formed")
}

/// A fabricated tree reading for `rola renderer-probe status-tree`.
///
/// Number 0 is a clean tree, 1 holds one path of every kind a reading can report, with positions
/// whose `Uuid` and version moved, and 2 adds a tree that must not be recorded.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one fabricated reading of every shape the drawing has to lay out"
)]
pub fn probe_status_tree(kind: usize) -> ResultStatusTree {
    use librorolala::tree::{Conflict, EntryKind, TreeStatus, Untracked};

    // The leading digits give every position a distinct `Uuid` head.
    const DOC: u128 = 0x1a2b_3c4d_0000_0000_0000_0000_0000_000d;
    const COVER: u128 = 0x2b3c_4d5e_0000_0000_0000_0000_0000_000e;
    const ADDED: u128 = 0x3c4d_5e6f_0000_0000_0000_0000_0000_000f;
    const FORK: u128 = 0x4d5e_6f70_0000_0000_0000_0000_0000_0010;
    const FORK_OLD: u128 = 0x5e6f_7081_0000_0000_0000_0000_0000_0011;
    const MOVED: u128 = 0x6f70_8192_0000_0000_0000_0000_0000_0012;

    let status = if kind == 0 {
        TreeStatus::default()
    } else {
        TreeStatus {
            staged: vec![
                Change {
                    path: "Assets/hero.psd".to_owned(),
                    kind: EntryKind::File,
                    change: ChangeKind::Added,
                    old_path: None,
                    record: None,
                    update: None,
                },
                Change {
                    path: "Assets/old.psd".to_owned(),
                    kind: EntryKind::File,
                    change: ChangeKind::Deleted,
                    old_path: None,
                    record: None,
                    update: None,
                },
                Change {
                    path: "Assets/doc.psd".to_owned(),
                    kind: EntryKind::Entry,
                    change: ChangeKind::Modified,
                    old_path: None,
                    record: Some(probe_record(DOC, TargetKind::File, 0x22, 0x0A)),
                    update: Some(EntryUpdate::Version {
                        path: "Assets/doc.psd".to_owned(),
                        id: Uuid::from_u128(DOC),
                        old: [0x11; 32],
                        new: [0x22; 32],
                    }),
                },
                Change {
                    path: "Assets/cover".to_owned(),
                    kind: EntryKind::Entry,
                    change: ChangeKind::Modified,
                    old_path: None,
                    record: Some(probe_record(COVER, TargetKind::Tree, 0x44, 0x0B)),
                    update: Some(EntryUpdate::Version {
                        path: "Assets/cover".to_owned(),
                        id: Uuid::from_u128(COVER),
                        old: [0x33; 32],
                        new: [0x44; 32],
                    }),
                },
                Change {
                    path: "Assets/added.psd".to_owned(),
                    kind: EntryKind::Entry,
                    change: ChangeKind::Added,
                    old_path: None,
                    record: Some(probe_record(ADDED, TargetKind::File, 0x55, 0x0C)),
                    update: Some(EntryUpdate::Uuid {
                        path: "Assets/added.psd".to_owned(),
                        old: None,
                        new: Uuid::from_u128(ADDED),
                    }),
                },
            ],
            unstaged: vec![
                Change {
                    path: "Assets/hero.psd".to_owned(),
                    kind: EntryKind::File,
                    change: ChangeKind::Modified,
                    old_path: None,
                    record: None,
                    update: None,
                },
                Change {
                    path: "Assets/hero-final.psd".to_owned(),
                    kind: EntryKind::File,
                    change: ChangeKind::Renamed,
                    old_path: Some("Assets/hero.psd".to_owned()),
                    record: None,
                    update: None,
                },
                Change {
                    path: "Assets/fork.psd".to_owned(),
                    kind: EntryKind::Entry,
                    change: ChangeKind::Modified,
                    old_path: None,
                    record: Some(probe_record(FORK, TargetKind::File, 0x66, 0x0D)),
                    update: Some(EntryUpdate::Uuid {
                        path: "Assets/fork.psd".to_owned(),
                        old: Some(Uuid::from_u128(FORK_OLD)),
                        new: Uuid::from_u128(FORK),
                    }),
                },
                Change {
                    path: "Assets/moved.psd".to_owned(),
                    kind: EntryKind::Entry,
                    change: ChangeKind::Renamed,
                    old_path: Some("Assets/old-name.psd".to_owned()),
                    record: Some(probe_record(MOVED, TargetKind::File, 0x77, 0x0E)),
                    update: None,
                },
            ],
            untracked: vec![Untracked {
                path: "Assets/draft.psd".to_owned(),
                kind: EntryKind::File,
            }],
            conflicts: vec![Conflict {
                path: "Assets/hero.psd".to_owned(),
                theirs: "Assets/hero.conflict.psd".to_owned(),
            }],
            wrong: kind > 1,
        }
    };

    ResultStatusTree {
        path: "Renders".to_owned(),
        status,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use librorolala::status::{Relation, Standing};

    use super::{TreeChange, TreeContentLine, targets, tree_mark, vault_relation_of};

    /// The paths a run in `cwd` makes of `target`, in the order they would be tried.
    fn candidates(target: &str, cwd: &str) -> Vec<String> {
        targets(target, Path::new("/ws"), Some(Path::new(cwd)))
            .into_iter()
            .map(|path| path.as_str().to_owned())
            .collect()
    }

    #[test]
    fn the_tree_probe_draws_position_heads_and_updates() {
        let result = super::probe_status_tree(1);
        let text = crate::tree::cmd_tree_status::drawing(&result.path, &result.status).join("\n");

        assert!(
            text.contains("entry 1a2b3c4d@1111111 -> 2222222 file"),
            "{text}"
        );
        assert!(
            text.contains("entry 2b3c4d5e@3333333 -> 4444444 tree"),
            "{text}"
        );
        assert!(text.contains("entry 3c4d5e6f@5555555 file"), "{text}");
        assert!(
            text.contains("entry 5e6f7081 -> 4d5e6f70@6666666 file"),
            "{text}"
        );
        assert!(text.contains("entry 6f708192@7777777 file"), "{text}");
        assert!(!text.contains("0000-0000"), "{text}");
        assert!(!text.contains("blake3:"), "{text}");
    }

    /// The workspace probe draws each position change under its tree's line and hints at `rola
    /// track` for the unstaged one.
    #[test]
    fn the_workspace_probe_draws_position_lines_and_the_track_hint() {
        let drawn: String = super::render_result_status(super::probe_status_workspace(1)).into();

        assert!(
            drawn.contains("Renders/doc.psd (entry 00000000@aaaaaaa, modified)"),
            "{drawn}"
        );
        assert!(
            drawn.contains("Renders/plain.txt (entry 00000000@ccccccc, modified)"),
            "{drawn}"
        );
        assert!(drawn.contains("rola track <PATH>"), "{drawn}");
    }

    #[test]
    fn a_tree_line_is_marked_by_how_much_of_it_is_staged() {
        let mut tree = TreeContentLine {
            path: "Renders".to_owned(),
            staged: 0,
            unstaged: 1,
            untracked: 0,
            conflicts: 0,
            unstaged_change: TreeChange::Added,
        };

        assert_eq!(tree_mark(&tree), ("GREEN", '?'));

        tree.unstaged_change = TreeChange::Deleted;
        assert_eq!(tree_mark(&tree), ("RED", '?'));

        tree.unstaged_change = TreeChange::Modified;
        assert_eq!(tree_mark(&tree), ("YELLOW", '?'));

        // Half of it is staged, so the line says so above what kind the work is.
        tree.staged = 1;
        assert_eq!(tree_mark(&tree), ("YELLOW", '-'));

        tree.unstaged = 0;
        assert_eq!(tree_mark(&tree), ("GREEN", '*'));

        // A conflict is still work the tree has not staged, even when the rest is.
        tree.conflicts = 1;
        assert_eq!(tree_mark(&tree), ("YELLOW", '-'));
    }

    #[test]
    fn a_name_beside_the_run_is_read_from_where_the_run_was_made() {
        assert_eq!(
            candidates("hero.psd", "/ws/models"),
            vec!["models/hero.psd".to_owned(), "hero.psd".to_owned()]
        );
    }

    #[test]
    fn a_path_written_from_the_root_is_read_after_the_name_beside_the_run() {
        assert_eq!(
            candidates("models/hero.psd", "/ws/models"),
            vec![
                "models/models/hero.psd".to_owned(),
                "models/hero.psd".to_owned()
            ]
        );
    }

    #[test]
    fn a_name_read_at_the_root_is_read_once() {
        assert_eq!(
            candidates("models/hero.psd", "/ws"),
            vec!["models/hero.psd".to_owned()]
        );
    }

    #[test]
    fn a_run_that_climbs_out_of_its_directory_is_read_where_it_lands() {
        assert_eq!(
            candidates("../hero.psd", "/ws/models/sub"),
            vec!["models/hero.psd".to_owned()]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_absolute_name_is_read_from_the_root_once() {
        assert_eq!(
            candidates("/ws/models/hero.psd", "/elsewhere"),
            vec!["models/hero.psd".to_owned()]
        );
    }

    #[test]
    fn a_name_climbing_out_of_the_root_names_nothing() {
        assert_eq!(candidates("../hero.psd", "/ws"), Vec::<String>::new());
    }

    /// The three lists a status draws, and the standings it leaves out.
    #[test]
    fn the_vault_summary_groups_ahead_behind_and_apart() {
        let standing = |relation, distance| Standing { relation, distance };
        let path = |text: &str| text.to_owned();

        let vault = vault_relation_of(&[
            (path("behind.psd"), standing(Relation::Behind, Some(2))),
            (path("same.psd"), standing(Relation::Same, Some(0))),
            (path("apart.psd"), standing(Relation::Apart, None)),
            (path("unknown.psd"), standing(Relation::Unknown, None)),
            (path("ahead.psd"), standing(Relation::Ahead, Some(1))),
            (path("new.psd"), standing(Relation::Ahead, None)),
        ])
        .expect("the two sides are out of step");

        assert_eq!(vault.ahead.len(), 2);
        assert_eq!(vault.behind.len(), 1);
        assert_eq!(vault.apart.len(), 1);
        assert_eq!(vault.ahead[0].path, "ahead.psd");
        assert_eq!(vault.ahead[1].path, "new.psd");
        assert_eq!(vault.behind[0].distance, Some(2));
        assert_eq!(vault.apart[0].path, "apart.psd");

        assert!(
            vault_relation_of(&[
                (path("same.psd"), standing(Relation::Same, Some(0))),
                (path("unknown.psd"), standing(Relation::Unknown, None)),
            ])
            .is_none()
        );
    }

    /// The three lists are read from the standings a status already walked, not from a second walk.
    #[test]
    fn the_vault_summary_is_read_from_the_status_standings() {
        use std::fs;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicUsize, Ordering};

        use librorolala::ignore::IgnoreRuleSet;
        use librorolala::layout::{Layout, LayoutPath, MutableData};
        use librorolala::status::{Status, StatusReadOptions};
        use librorolala::vcs::VCSIndex;
        use librorolala::workspace::Workspace;
        use rorolala_utils_constants::VAULT_LAYOUT_NAME;
        use rorolala_utils_location::Locate as _;
        use uuid::Uuid;

        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir: PathBuf = std::env::temp_dir().join(format!(
            "rola-cmd-status-vault-summary-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");

        Workspace::create(&dir).expect("a Workspace");
        let held = Workspace::locate(&dir).expect("the Workspace");
        held.set_layout_track("vault").expect("a tracked Vault");
        let layout = held.layout().expect("the Layout");

        let copy_dir = held.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).expect("the copy's directory");
        let copy = Layout::open(&copy_dir).expect("the copy");

        let entry = Uuid::from_u128(1);
        layout
            .create_entry(
                entry,
                MutableData::new(Some("bob".to_owned()), [1; 32], String::new()),
            )
            .expect("the local entry");
        layout
            .create_path(&LayoutPath::new("hero.psd").expect("a path"), entry)
            .expect("the local path");
        copy.create_entry(
            entry,
            MutableData::new(Some("bob".to_owned()), [2; 32], String::new()),
        )
        .expect("the upstream entry");

        let index = VCSIndex::create(dir.join(".rola/index"));
        let status = Status::read_with(
            &held,
            &layout,
            Some("bob"),
            Some(&index),
            &IgnoreRuleSet::empty(),
            StatusReadOptions::default(),
        )
        .expect("the reading");

        let vault = vault_relation_of(status.standings()).expect("the sides are out of step");
        assert!(vault.ahead.is_empty());
        assert!(vault.apart.is_empty());
        assert_eq!(vault.behind.len(), 1);
        assert_eq!(vault.behind[0].path, "hero.psd");
        assert_eq!(vault.behind[0].distance, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_that_cannot_say_where_it_is_reads_the_name_as_written() {
        let paths = targets("hero.psd", Path::new("/ws"), None);

        assert_eq!(
            paths
                .into_iter()
                .map(|path| path.as_str().to_owned())
                .collect::<Vec<_>>(),
            vec!["hero.psd".to_owned()]
        );
    }
}
