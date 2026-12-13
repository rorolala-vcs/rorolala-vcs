//! The `rola tree init` command: make a directory a tree.

// The handler's parameters are the resources the framework injects, so how many of them there are is
// what the command needs of the run rather than a signature this program shaped.
#![allow(clippy::too_many_arguments, clippy::trivially_copy_pass_by_ref)]

use std::io::IsTerminal as _;

use mingling::{
    Grouped, LazyRes, ShellContext, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResForce, ResWorkspace};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rorolala_utils_location::Locate as _;

use crate::Next;
use crate::exit_codes::{
    EC_ERR_TREE_ARGUMENT, EC_ERR_TREE_FAILED, EC_ERR_TREE_INIT_STAGED, EC_HELP,
};
use crate::failure::failure;
use crate::tree::cmd_tree::ErrorTreeShouldInWorkspace;
use rust_i18n::t;

/// The name a root tree first goes to a Vault by.
const ARG_SET_NAME: PickerArg<'static, Option<String>> = arg![set_name: Option<String>];

#[help(buffer)]
pub fn help_tree_init(_: EntryTreeInit, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.init.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeInit)]
pub fn desc_tree_init() -> Description {
    t!("tree.init.description").to_string().into()
}

/// Completes what `rola tree init` can be given next.
///
/// The directory is the filesystem's to answer, and `--force` is a global flag rather than this
/// command's, so the only flag offered is the name a root tree first goes to a Vault by.
#[completion(EntryTreeInit)]
pub fn complete_tree_init(ctx: ShellContext) -> Suggest {
    if crate::complete::filling_flag(&ctx, &ARG_SET_NAME) {
        return suggest!();
    }

    if crate::complete::typing_flag(&ctx) {
        return crate::complete::strip_written(
            &ctx,
            suggest! {
                ARG_SET_NAME: t!("tree.init.complete.set_name"),
            },
        );
    }

    Suggest::file_comp()
}

/// Makes a directory a tree
///
/// `DIR` is the directory to make a tree of, defaulting to where the run was made. The directory
/// must exist and be inside the Workspace, and a directory that is already a tree is refused.
///
/// Making a tree of the Workspace root deletes everything under it except `.rola` and `.rola-tree`,
/// clears the local Layout, and makes an empty tree: every edit is lost and this cannot be undone.
/// The run asks before doing it, and `--force` answers yes for a run that cannot be asked. A root
/// tree has no path of its own, so `--set-name` is required and is what the first sync creates the
/// Vault entry by.
///
/// Making a tree of a directory under which files are recorded as files is not reversible: those
/// entries stop being files and their recorded content becomes the entries of the tree's staged
/// structure. The run asks before doing it, and `--force` answers yes for a run that cannot be
/// asked. What is recorded is the content each file was recorded with, not what the work holds now,
/// so anything unrecorded stays unrecorded and is shown as not staged.
///
/// # Errors
///
/// Renders [`ErrorTreeInitArgument`] when the directory cannot be a tree, [`ErrorTreeCancelled`]
/// when the confirmation is refused, [`ErrorTreeInitNameRequired`] when the root is made a tree
/// without a name, [`ErrorTreeInitName`] when the name cannot be one, [`ErrorTreeInitNameNotRoot`]
/// when a name is given for a tree under the root, [`ErrorTreeInitNameWrite`] when the name cannot
/// be written, [`ErrorTreeShouldInWorkspace`] when the run is not inside a Workspace, and
/// [`ErrorTreeInitFailed`] when the tree cannot be made.
#[command(node = "tree.init", entry = EntryTreeInit)]
pub fn tree_init(args: EntryTreeInit, force: &ResForce) -> Next {
    let picked = args
        .pick(ARG_SET_NAME)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .to_result();
    let (set_name, target, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree init") {
        return next;
    }

    StateTreeInit {
        force: **force,
        target,
        set_name,
    }
    .into()
}

/// The state a tree's making starts in.
#[derive(Grouped)]
pub struct StateTreeInit {
    /// Whether the confirmation is answered yes.
    force: bool,
    /// The directory named, as it was written.
    target: Option<String>,
    /// The name a root tree first goes to a Vault by.
    set_name: Option<String>,
}

#[chain(routeify)]
pub fn handle_tree_init(state: StateTreeInit, workspace: &mut LazyRes<ResWorkspace>) -> Next {
    let StateTreeInit {
        force,
        target,
        set_name,
    } = state;

    let Some(held) = workspace.get_ref().as_ref() else {
        return ErrorTreeShouldInWorkspace.into();
    };
    let Ok(cwd) = std::env::current_dir() else {
        return ErrorTreeInitArgument.into();
    };
    let target = target.as_deref().unwrap_or_default();

    let plan = match librorolala::write::tree_init::plan_at(held, &cwd, target) {
        Ok(plan) => plan,
        Err(librorolala::write::WriteError::InvalidPath { .. }) => {
            return ErrorTreeInitArgument.into();
        }
        Err(error) => return ErrorTreeInitFailed::new(error.to_string()).into(),
    };

    if plan.is_root {
        let Some(given) = set_name else {
            return ErrorTreeInitNameRequired.into();
        };
        let Ok(name) = librorolala::tree_refs::RefName::new(&given) else {
            return ErrorTreeInitName::new(given).into();
        };
        if !force && !confirmed(true) {
            return ErrorTreeCancelled.into();
        }
        let layout = match held.layout() {
            Ok(layout) => layout,
            Err(error) => return ErrorTreeInitFailed::new(error.to_string()).into(),
        };
        let cleared = match librorolala::write::tree_init::clear_root(held, &layout) {
            Ok(cleared) => cleared,
            Err(error) => return ErrorTreeInitFailed::new(error.to_string()).into(),
        };
        let staging = librorolala::tree::Staging::new(held.get_root());
        if let Err(error) = staging.ensure_store() {
            return ErrorTreeInitFailed::new(error.to_string()).into();
        }
        if let Err(error) = librorolala::tree_refs::write_current(held.get_root(), &name) {
            return ErrorTreeInitNameWrite::new(error.to_string()).into();
        }

        return ResultTreeInit {
            path: ".".to_owned(),
            collapsed: 0,
            is_root: true,
            name: Some(name.as_str().to_owned()),
            cleared,
        }
        .into();
    }

    if set_name.is_some() {
        let path = plan
            .prefix
            .as_ref()
            .map_or_else(|| ".".to_owned(), |prefix| prefix.as_str().to_owned());

        return ErrorTreeInitNameNotRoot::new(path).into();
    }

    // A tree under the directory still holds work its staging area has not committed: taking its
    // mark off would drop that work, so the run that made it commits it first.
    if let Some(staged) = &plan.staged {
        return ErrorTreeInitStaged::new(staged.as_str()).into();
    }

    if !plan.collapse.is_empty() && !force && !confirmed(false) {
        return ErrorTreeCancelled.into();
    }

    match librorolala::write::tree_init::init(held, &cwd, target, true) {
        Ok(done) => ResultTreeInit {
            path: done.path,
            collapsed: done.collapsed,
            is_root: done.is_root,
            name: None,
            cleared: 0,
        }
        .into(),
        Err(librorolala::write::WriteError::InvalidPath { .. }) => ErrorTreeInitArgument.into(),
        Err(librorolala::write::WriteError::NoIndex) => {
            ErrorTreeInitFailed::new(t!("tree.err_no_index").trim().to_string()).into()
        }
        Err(error) => ErrorTreeInitFailed::new(error.to_string()).into(),
    }
}

/// Whether the run is to go ahead, asking on a terminal and answering no when there is none.
fn confirmed(is_root: bool) -> bool {
    let prompt = if is_root {
        t!("root_mode.confirm")
    } else {
        t!("tree.init.confirm_collapse")
    };
    eprintln!("{}", prompt.trim());

    if !std::io::stdin().is_terminal() {
        return false;
    }

    let mut answer = String::new();
    if std::io::stdin().read_line(&mut answer).is_err() {
        return false;
    }

    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Result: a directory was made a tree.
#[derive(Grouped)]
pub struct ResultTreeInit {
    /// The tree as a person knows it.
    path: String,
    /// How many recorded files became entries of the tree.
    collapsed: usize,
    /// Whether the tree is the Workspace root.
    is_root: bool,
    /// The name the root tree first goes to a Vault by.
    name: Option<String>,
    /// How many paths under the Workspace root were deleted.
    cleared: usize,
}

#[renderer(buffer)]
pub fn render_result_tree_init(result: ResultTreeInit, ec: &mut ResExitCode) {
    if result.is_root {
        r_println!("{}", t!("tree.init.result_root", path = result.path).trim());
        if let Some(name) = &result.name {
            r_println!("{}", t!("tree.init.result_root_name", name = name).trim());
        }
        if result.cleared > 0 {
            r_println!(
                "{}",
                t!(
                    "tree.init.result_cleared",
                    count = result.cleared.to_string()
                )
                .trim()
            );
        }
    } else {
        r_println!("{}", t!("tree.init.result", path = result.path).trim());
    }

    if result.collapsed > 0 {
        r_println!(
            "{}",
            t!(
                "tree.init.result_collapsed",
                count = result.collapsed.to_string()
            )
            .trim()
        );
    }

    let _ = ec;
}

/// Error: the directory cannot be made a tree.
#[derive(Grouped)]
pub struct ErrorTreeInitArgument;

impl Failure for ErrorTreeInitArgument {
    fn name(&self) -> &'static str {
        "error_tree_init_argument"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_argument").trim().to_string()
    }
}

failure!(ErrorTreeInitArgument);

#[renderer(buffer)]
pub fn render_error_tree_init_argument(_: ErrorTreeInitArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.init.err_argument").trim()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_argument_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: the confirmation to make the tree was refused.
#[derive(Grouped)]
pub struct ErrorTreeCancelled;

impl Failure for ErrorTreeCancelled {
    fn name(&self) -> &'static str {
        "error_tree_cancelled"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_cancelled").trim().to_string()
    }
}

failure!(ErrorTreeCancelled);

#[renderer(buffer)]
pub fn render_error_tree_cancelled(_: ErrorTreeCancelled, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.init.err_cancelled").trim()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_cancelled_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: the Workspace root was made a tree without a name for its first sync.
#[derive(Grouped)]
pub struct ErrorTreeInitNameRequired;

impl Failure for ErrorTreeInitNameRequired {
    fn name(&self) -> &'static str {
        "error_tree_init_name_required"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_name_required").trim().to_string()
    }
}

failure!(ErrorTreeInitNameRequired);

#[renderer(buffer)]
pub fn render_error_tree_init_name_required(_: ErrorTreeInitNameRequired, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.init.err_name_required").trim()));
    r_eprintln!(
        "{}",
        help_line!(t!("tree.init.err_name_required_help").trim())
    );
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: a name cannot name a root tree.
#[derive(Grouped)]
pub struct ErrorTreeInitName {
    /// The name as it was written.
    name: String,
}

impl ErrorTreeInitName {
    /// The refusal of `name` as a root tree's name.
    fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl Failure for ErrorTreeInitName {
    fn name(&self) -> &'static str {
        "error_tree_init_name"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_name", name = self.name)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeInitName);

#[renderer(buffer)]
pub fn render_error_tree_init_name(error: ErrorTreeInitName, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_name_help").trim()));
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: a name was given for a tree under the Workspace root.
#[derive(Grouped)]
pub struct ErrorTreeInitNameNotRoot {
    /// The path that already names the tree.
    path: String,
}

impl ErrorTreeInitNameNotRoot {
    /// The refusal of a name for the tree at `path`.
    fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

impl Failure for ErrorTreeInitNameNotRoot {
    fn name(&self) -> &'static str {
        "error_tree_init_name_not_root"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_name_not_root", path = self.path)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeInitNameNotRoot);

#[renderer(buffer)]
pub fn render_error_tree_init_name_not_root(error: ErrorTreeInitNameNotRoot, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!(
        "{}",
        help_line!(t!("tree.init.err_name_not_root_help").trim())
    );
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}

/// Error: the root tree was made, but its name could not be written.
#[derive(Grouped)]
pub struct ErrorTreeInitNameWrite {
    /// What happened.
    cause: String,
}

impl ErrorTreeInitNameWrite {
    /// The failure of writing the name, for `cause`.
    fn new(cause: impl Into<String>) -> Self {
        Self {
            cause: cause.into(),
        }
    }
}

impl Failure for ErrorTreeInitNameWrite {
    fn name(&self) -> &'static str {
        "error_tree_init_name_write"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_name_write", cause = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeInitNameWrite);

#[renderer(buffer)]
pub fn render_error_tree_init_name_write(error: ErrorTreeInitNameWrite, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_name_write_help").trim()));
    ec.exit_code = EC_ERR_TREE_FAILED;
}

/// Error: a tree under the directory has work its staging area still holds.
#[derive(Grouped)]
pub struct ErrorTreeInitStaged {
    /// The tree that holds it.
    path: String,
}

impl ErrorTreeInitStaged {
    /// The refusal of a directory over the tree at `path`.
    fn new(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }
}

impl Failure for ErrorTreeInitStaged {
    fn name(&self) -> &'static str {
        "error_tree_init_staged"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_staged", path = self.path)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeInitStaged);

#[renderer(buffer)]
pub fn render_error_tree_init_staged(error: ErrorTreeInitStaged, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_staged_help").trim()));
    ec.exit_code = EC_ERR_TREE_INIT_STAGED;
}

/// Error: the tree could not be made.
#[derive(Grouped)]
pub struct ErrorTreeInitFailed {
    /// What happened.
    cause: String,
}

impl ErrorTreeInitFailed {
    /// The failure of a tree's making, for `cause`.
    fn new(cause: impl Into<String>) -> Self {
        Self {
            cause: cause.into(),
        }
    }
}

impl Failure for ErrorTreeInitFailed {
    fn name(&self) -> &'static str {
        "error_tree_init_failed"
    }

    fn reason(&self) -> String {
        t!("tree.init.err_failed", cause = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeInitFailed);

#[renderer(buffer)]
pub fn render_error_tree_init_failed(error: ErrorTreeInitFailed, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.init.err_failed_help").trim()));
    ec.exit_code = EC_ERR_TREE_FAILED;
}
