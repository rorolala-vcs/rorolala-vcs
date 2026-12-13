//! The `rola tree refresh-entries` command: bring the entries a tree records to the Vault's versions.

// The handler's parameters are the resources the framework injects, so how many of them there are is
// what the command needs of the run rather than a signature this program shaped.
#![allow(clippy::too_many_arguments, clippy::trivially_copy_pass_by_ref)]

use std::path::Path;

use librorolala::write::Labels;
use librorolala::write::refresh::{RefreshRequest, Refreshed};
use librorolala::write::request::{Common, Target};
use mingling::{
    Grouped, LazyRes, ShellContext, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResConcurrency, ResOffline, ResProgressSetting, ResWorkspace};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rorolala_utils_location::Locate as _;
use rust_i18n::t;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::exit_codes::{EC_ERR_TREE_FAILED, EC_HELP};
use crate::failure::failure;
use crate::progress::Reporting;
use crate::tree::cmd_tree::{ErrorTreeArgument, ErrorTreeNotATree, ErrorTreeShouldInWorkspace};

#[help(buffer)]
pub fn help_tree_refresh_entries(_: EntryTreeRefreshEntries, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("tree.refresh_entries.help"),
            "rola tree"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeRefreshEntries)]
pub fn desc_tree_refresh_entries() -> Description {
    t!("tree.refresh_entries.description").to_string().into()
}

/// Completes what `rola tree refresh-entries` can be given next.
///
/// The tree is the filesystem's to answer, and the command takes no flag of its own.
#[completion(EntryTreeRefreshEntries)]
pub fn complete_tree_refresh_entries(ctx: ShellContext) -> Suggest {
    if crate::complete::typing_flag(&ctx) {
        return crate::complete::strip_written(&ctx, suggest!());
    }

    Suggest::file_comp()
}

/// Brings the entries a tree records to the versions the Vault holds
///
/// `TREE` is the tree to refresh, defaulting to where the run was made. Every entry the tree records
/// is read against the copy of the Vault's Layout a fetch left here, and what moved is brought in,
/// written where the entry stands, and recorded as the version it pins now. What the tree stages is
/// left staged: the tree's own version is still recorded by `rola track`.
///
/// An entry whose work was changed here is reported and left as it stands. An entry a Vault moved
/// inside a tree the entry pins makes a version of that structure, which names the account this run
/// acts as.
///
/// # Errors
///
/// Renders [`ErrorTreeNotATree`] when the path is not inside a tree, [`ErrorTreeShouldInWorkspace`]
/// when the run is not inside a Workspace, [`ErrorTreeArgument`] when the tree is named by more than
/// one path, and [`ErrorTreeRefreshEntriesFailed`] when the copy cannot be read, the Vault tracks
/// nothing this Workspace fetched, or a version cannot be brought here.
#[command(node = "tree.refresh-entries", entry = EntryTreeRefreshEntries)]
pub fn tree_refresh_entries(args: EntryTreeRefreshEntries) -> Next {
    let picked = args.pick(arg![Option<String>]).pick(&UNMATCHED).to_result();
    let (tree, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree refresh-entries") {
        return next;
    }

    StateTreeRefreshEntries { tree }.into()
}

/// The state a refresh of a tree's entries starts in.
#[derive(Grouped)]
pub struct StateTreeRefreshEntries {
    /// The tree named, as it was written.
    tree: Option<String>,
}

#[chain(routeify)]
pub fn handle_tree_refresh_entries(
    state: StateTreeRefreshEntries,
    workspace: &mut LazyRes<ResWorkspace>,
    current: &mut LazyRes<ResCurrentAccount>,
    offline: &ResOffline,
    concurrency: &ResConcurrency,
    progress: &ResProgressSetting,
) -> Next {
    let StateTreeRefreshEntries { tree } = state;

    let Some(held) = workspace.get_ref().as_ref() else {
        return ErrorTreeShouldInWorkspace.into();
    };
    let Ok(cwd) = std::env::current_dir() else {
        return ErrorTreeArgument.into();
    };

    // The tree as a path the request can read: a request resolves nothing against the directory the
    // process happens to stand in, so the run's own directory is what a relative name is joined to.
    let at = match tree.as_deref() {
        None | Some("") => cwd,
        Some(given) => {
            let given = Path::new(given);
            if given.is_absolute() {
                given.to_path_buf()
            } else {
                cwd.join(given)
            }
        }
    };

    let request = RefreshRequest::new(
        Common {
            workspace: held.get_root().to_path_buf(),
            account: current.get_ref().name().unwrap_or_default().to_owned(),
            target: Target::Tracked,
            offline: **offline,
            force: false,
            concurrency: **concurrency,
            labels: Labels::default(),
        },
        at.display().to_string(),
    );

    let reporting = Reporting::start(*progress);
    let refreshed = request.run(&reporting.progress(), crate::cancel::on_ctrl_c());
    reporting.finish();

    match refreshed {
        Ok(done) => ResultTreeRefreshEntries::of(done).into(),
        Err(librorolala::write::WriteError::NotATree { path }) => {
            ErrorTreeNotATree::new(path).into()
        }
        Err(librorolala::write::WriteError::NoTrack) => ErrorTreeRefreshEntriesFailed::new(
            t!("tree.refresh_entries.err_no_track").trim().to_string(),
        )
        .into(),
        Err(librorolala::write::WriteError::NotCached) => ErrorTreeRefreshEntriesFailed::new(
            t!("tree.refresh_entries.err_not_cached").trim().to_string(),
        )
        .into(),
        Err(librorolala::write::WriteError::NoAccount) => ErrorTreeRefreshEntriesFailed::new(
            t!("tree.refresh_entries.err_no_account").trim().to_string(),
        )
        .into(),
        Err(error) => ErrorTreeRefreshEntriesFailed::new(error.to_string()).into(),
    }
}

/// Result: the entries a tree records were read against the Vault's versions.
#[derive(Grouped)]
pub struct ResultTreeRefreshEntries {
    /// The tree as a person knows it.
    tree: String,
    /// Whether every position was already at the version the Vault holds.
    current: bool,
    /// The positions written.
    updated: Vec<String>,
    /// The positions left as they stand, with the work modified here.
    blocked: Vec<String>,
    /// The positions the Vault's copy names no version for.
    unknown: Vec<String>,
}

impl ResultTreeRefreshEntries {
    /// The answer a refresh is rendered from.
    fn of(done: Refreshed) -> Self {
        Self {
            current: done.current(),
            tree: done.tree,
            updated: done.updated,
            blocked: done.blocked,
            unknown: done.unknown,
        }
    }
}

#[renderer(buffer)]
pub fn render_result_tree_refresh_entries(result: ResultTreeRefreshEntries, ec: &mut ResExitCode) {
    if result.current {
        r_println!(
            "{}",
            t!("tree.refresh_entries.current", tree = result.tree).trim()
        );
    }

    for path in &result.updated {
        r_println!("{}", t!("tree.refresh_entries.updated", path = path).trim());
    }
    for path in &result.blocked {
        r_println!("{}", t!("tree.refresh_entries.blocked", path = path).trim());
    }
    for path in &result.unknown {
        r_println!("{}", t!("tree.refresh_entries.unknown", path = path).trim());
    }

    let _ = ec;
}

/// Error: the tree's entries could not be refreshed.
#[derive(Grouped)]
pub struct ErrorTreeRefreshEntriesFailed {
    /// What happened.
    cause: String,
}

impl ErrorTreeRefreshEntriesFailed {
    /// The failure of a refresh, for `cause`.
    fn new(cause: impl Into<String>) -> Self {
        Self {
            cause: cause.into(),
        }
    }
}

impl Failure for ErrorTreeRefreshEntriesFailed {
    fn name(&self) -> &'static str {
        "error_tree_refresh_entries_failed"
    }

    fn reason(&self) -> String {
        t!("tree.refresh_entries.err_failed", cause = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeRefreshEntriesFailed);

#[renderer(buffer)]
pub fn render_error_tree_refresh_entries_failed(
    error: ErrorTreeRefreshEntriesFailed,
    ec: &mut ResExitCode,
) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!(
        "{}",
        help_line!(t!("tree.refresh_entries.err_failed_help").trim())
    );
    ec.exit_code = EC_ERR_TREE_FAILED;
}
