//! The `rola tree refs` command: list the names this Workspace gives root trees.

use librorolala::layout::{EntryKind, Layout, LayoutPath};
use librorolala::storage::Key;
use librorolala::tree_refs;
use librorolala::workspace::Workspace;
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        buffer, chain, command, completion, empty_result, help, metadata, r_eprintln, r_print,
        r_println, render_each, renderer, routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::ResWorkspace;
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{Cell, Column, Table, err_line, help_line, trd};
use rorolala_utils_constants::VAULT_LAYOUT_NAME;
use rorolala_utils_location::Locate as _;
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::exit_codes::{EC_ERR_FORMAT, EC_ERR_TREE_ARGUMENT, EC_ERR_TREE_FAILED, EC_HELP};
use crate::failure::failure;
use crate::format::ResFormat;
use crate::layout::readonly_layout_copy;
use crate::table;
use crate::tree::cmd_tree::ErrorTreeShouldInWorkspace;

#[help(buffer)]
pub fn help_tree_refs(_: EntryTreeRefs, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.refs.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeRefs)]
pub fn desc_tree_refs() -> Description {
    t!("tree.refs.description").to_string().into()
}

/// Completes what `rola tree refs` can be given next.
///
/// The command names nothing, so there is nothing to answer.
#[completion(EntryTreeRefs)]
pub fn complete_tree_refs(_ctx: ShellContext) -> Suggest {
    suggest!()
}

/// Lists the local names of root trees
///
/// A name is `current`, the name a root tree with no upstream entry waits under, or a ref under
/// `.rola/info/tree/refs/`. One line each: the name, the `Uuid` it points at, and the head of the
/// object the `Uuid` recorded. `current` is listed only while no ref and no upstream entry names
/// the root, since a pending name that has done its work is stale. Neither `current` nor a ref
/// goes to a Vault; they name trees for this Workspace alone.
///
/// # Errors
///
/// Renders [`ErrorTreeRefsArgument`] when any argument is given, [`ErrorTreeShouldInWorkspace`] when
/// the run is not inside a Workspace, and [`ErrorTreeRefsFailed`] when the names cannot be read.
#[command(node = "tree.refs", entry = EntryTreeRefs)]
pub fn tree_refs(args: EntryTreeRefs) -> Next {
    let picked = args.pick(&UNMATCHED).to_result();
    let unmatched = match picked {
        Ok(unmatched) => unmatched,
        Err(next) => return next,
    };

    if !unmatched.is_empty() {
        return ErrorTreeRefsArgument.into();
    }

    StateTreeRefs.into()
}

/// The state `rola tree refs` starts in: it names nothing.
#[derive(Grouped)]
pub struct StateTreeRefs;

#[chain(routeify)]
pub fn handle_tree_refs(
    _: StateTreeRefs,
    workspace: &mut LazyRes<ResWorkspace>,
    format: &mut ResFormat,
) -> Next {
    workspace.get_ref().check()?;

    // UNWRAP: `check` above is what a run without a Workspace fails with, and this run did not
    // fail, so there is a Workspace here to read.
    let held = workspace.get_ref().as_ref().unwrap();

    let layout = match held.layout_if_there() {
        Ok(Some(layout)) => layout,
        Ok(None) => return ErrorTreeShouldInWorkspace.into(),
        Err(error) => return ErrorTreeRefsFailed::new(error.to_string()).into(),
    };

    let root = held.get_root();
    let refs = match tree_refs::refs(root) {
        Ok(refs) => refs,
        Err(error) => return ErrorTreeRefsFailed::new(error.to_string()).into(),
    };
    let root_id = layout.id_of(&LayoutPath::root()).filter(|id| {
        layout
            .entry(*id)
            .is_some_and(|data| data.kind() == EntryKind::Tree)
    });
    // `current` is the name a root tree waits under until something else names it, so it is listed
    // only while no ref and no upstream entry names the root. A name that has done its work is
    // stale rather than another name, and listing both would say the tree has two.
    let named = root_id.is_some_and(|id| {
        refs.iter().any(|tree_ref| tree_ref.id == id)
            || tracked_layout(held).is_some_and(|remote| remote.entry(id).is_some())
    });
    let mut items: Vec<TreeRefItem> = Vec::new();

    if !named
        && root_id.is_some()
        && let Ok(Some(name)) = tree_refs::current(root)
    {
        let (uuid, version) = root_record(&layout);

        items.push(TreeRefItem {
            name: name.to_string(),
            uuid,
            version,
        });
    }

    for tree_ref in refs {
        let version = Key::new(tree_ref.cached).hex();

        items.push(TreeRefItem {
            name: tree_ref.name.to_string(),
            uuid: tree_ref.id.to_string(),
            version,
        });
    }

    items.sort_by(|left, right| left.name.cmp(&right.name));

    if format.is_structured() {
        render_each!(&items);

        return empty_result!();
    }

    format.set(
        "refs",
        items.iter().map(|item| serde_json::json!(item)).collect(),
    );

    ResultTreeRefs { refs: items }.into()
}

/// The copy of the Vault's own Layout the Layout being worked in tracks, when there is one here.
fn tracked_layout(held: &Workspace) -> Option<Layout> {
    let vault = held.layout_track().ok().flatten()?;
    let dir = readonly_layout_copy(held, &vault, VAULT_LAYOUT_NAME)?;

    Layout::open_existing(&dir).ok()
}

/// The `Uuid` and version the root entry records, or empty strings when it records none.
fn root_record(layout: &Layout) -> (String, String) {
    let Some(id) = layout.id_of(&LayoutPath::root()) else {
        return (String::new(), String::new());
    };
    let version = layout
        .entry(id)
        .map_or_else(String::new, |data| Key::new(data.version()).hex());

    (id.to_string(), version)
}

/// One name a tree is known by.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct TreeRefItem {
    /// The name the tree is known by.
    name: String,
    /// The `Uuid` of the tree.
    uuid: String,
    /// The version the name records, as hex.
    version: String,
}

/// Result: the local names were listed.
#[derive(Grouped, StructuralData, Serialize)]
pub struct ResultTreeRefs {
    /// One entry per name, in name order.
    refs: Vec<TreeRefItem>,
}

#[renderer(buffer)]
pub fn render_result_tree_refs(result: ResultTreeRefs, format: &ResFormat, ec: &mut ResExitCode) {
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
    } else if result.refs.is_empty() {
        return mingling::RenderResult::default();
    } else {
        let mut drawn = Table::new([
            Column::auto(t!("common.table.name")),
            Column::auto(t!("common.table.uuid")),
            Column::auto(t!("common.table.version")),
        ]);

        for item in &result.refs {
            drawn.row([
                Cell::text(&item.name),
                table::identity(&item.uuid),
                table::revision(&item.version),
            ]);
        }

        r_println!("{}", drawn.render());
    }
}

/// Error: `rola tree refs` takes no arguments.
#[derive(Grouped)]
pub struct ErrorTreeRefsArgument;

impl Failure for ErrorTreeRefsArgument {
    fn name(&self) -> &'static str {
        "error_tree_refs_argument"
    }

    fn reason(&self) -> String {
        t!("tree.refs.err_argument").trim().to_string()
    }
}

failure!(ErrorTreeRefsArgument);

#[renderer(buffer)]
pub fn render_error_tree_refs_argument(_: ErrorTreeRefsArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.refs.err_argument").trim()));
    r_eprintln!("{}", help_line!(t!("tree.refs.err_argument_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: a ref names a file, or the target names no tree.
#[derive(Grouped)]
pub struct ErrorTreeRefsNotTree {
    /// The target as the run wrote it.
    pub(crate) target: String,
}

impl Failure for ErrorTreeRefsNotTree {
    fn name(&self) -> &'static str {
        "error_tree_refs_not_tree"
    }

    fn reason(&self) -> String {
        t!("tree.refs.err_not_tree", target = self.target)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeRefsNotTree);

#[renderer(buffer)]
pub fn render_error_tree_refs_not_tree(error: ErrorTreeRefsNotTree, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.refs.err_not_tree_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: no local ref has the name the run gave.
#[derive(Grouped)]
pub struct ErrorTreeRefsNotFound {
    /// The name as the run wrote it.
    pub(crate) name: String,
}

impl Failure for ErrorTreeRefsNotFound {
    fn name(&self) -> &'static str {
        "error_tree_refs_not_found"
    }

    fn reason(&self) -> String {
        t!("tree.refs.err_not_found", name = self.name)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeRefsNotFound);

#[renderer(buffer)]
pub fn render_error_tree_refs_not_found(error: ErrorTreeRefsNotFound, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.refs.err_not_found_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: the Vault's cached Layout is not here.
#[derive(Grouped)]
pub struct ErrorTreeRefsNotCached;

impl Failure for ErrorTreeRefsNotCached {
    fn name(&self) -> &'static str {
        "error_tree_refs_not_cached"
    }

    fn reason(&self) -> String {
        t!("tree.refs.err_not_cached").trim().to_string()
    }
}

failure!(ErrorTreeRefsNotCached);

#[renderer(buffer)]
pub fn render_error_tree_refs_not_cached(_: ErrorTreeRefsNotCached, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.refs.err_not_cached").trim()));
    r_eprintln!("{}", help_line!(t!("tree.refs.err_not_cached_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: the ref could not be read or written.
#[derive(Grouped)]
pub struct ErrorTreeRefsFailed {
    /// What happened.
    cause: String,
}

impl ErrorTreeRefsFailed {
    /// The failure of an operation on a ref, for `cause`.
    pub(crate) fn new(cause: impl Into<String>) -> Self {
        Self {
            cause: cause.into(),
        }
    }
}

impl Failure for ErrorTreeRefsFailed {
    fn name(&self) -> &'static str {
        "error_tree_refs_failed"
    }

    fn reason(&self) -> String {
        t!("tree.refs.err_failed", cause = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeRefsFailed);

#[renderer(buffer)]
pub fn render_error_tree_refs_failed(error: ErrorTreeRefsFailed, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.refs.err_failed_help").trim()));
    ec.exit_code = EC_ERR_TREE_FAILED;
}
