//! The `rola tree rm-refs` command: remove a local name of a root tree.

use librorolala::tree_refs::{self, RefName};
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
use rorolala_cli_setups::ResWorkspace;
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rorolala_utils_location::Locate as _;
use rust_i18n::t;

use crate::Next;
use crate::complete::offer;
use crate::exit_codes::{EC_ERR_TREE_ARGUMENT, EC_HELP};
use crate::failure::failure;
use crate::tree::cmd_tree_refs::{ErrorTreeRefsFailed, ErrorTreeRefsNotFound};

#[help(buffer)]
pub fn help_tree_rm_refs(_: EntryTreeRmRefs, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.rm_refs.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeRmRefs)]
pub fn desc_tree_rm_refs() -> Description {
    t!("tree.rm_refs.description").to_string().into()
}

/// Completes what `rola tree rm-refs` can be given next.
#[completion(EntryTreeRmRefs)]
pub fn complete_tree_rm_refs(ctx: ShellContext, workspace: &mut LazyRes<ResWorkspace>) -> Suggest {
    let Some(held) = workspace.get_ref().as_ref() else {
        return suggest!();
    };
    let Ok(refs) = tree_refs::refs(held.get_root()) else {
        return suggest!();
    };

    offer(
        &ctx,
        refs.into_iter().map(|tree_ref| tree_ref.name.to_string()),
    )
}

/// Removes a local name of a root tree
///
/// Only the file under `.rola/info/tree/refs/` goes: the Workspace's `current` name, the tree the
/// name pointed at, and every other name are left as they are.
///
/// # Errors
///
/// Renders [`ErrorTreeRefsNotFound`] when no ref has the name, [`ErrorTreeShouldInWorkspace`](crate::tree::cmd_tree::ErrorTreeShouldInWorkspace) when
/// the run is not inside a Workspace, and [`ErrorTreeRefsFailed`] when the ref cannot be removed.
#[command(node = "tree.rm-refs", entry = EntryTreeRmRefs)]
pub fn tree_rm_refs(args: EntryTreeRmRefs) -> Next {
    let picked = args.pick(arg![Vec<String>]).pick(&UNMATCHED).to_result();
    let (words, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree rm-refs") {
        return next;
    }

    if words.len() != 1 {
        return ErrorTreeRmRefsArgument.into();
    }

    StateTreeRmRefs {
        name: words[0].clone(),
    }
    .into()
}

/// The state a ref's removal starts in.
#[derive(Grouped)]
pub struct StateTreeRmRefs {
    /// The name the run gave.
    name: String,
}

#[chain(routeify)]
pub fn handle_tree_rm_refs(state: StateTreeRmRefs, workspace: &mut LazyRes<ResWorkspace>) -> Next {
    let StateTreeRmRefs { name } = state;

    workspace.get_ref().check()?;

    // UNWRAP: `check` above is what a run without a Workspace fails with, and this run did not
    // fail, so there is a Workspace here to remove from.
    let held = workspace.get_ref().as_ref().unwrap();

    let Ok(name) = RefName::new(&name) else {
        return ErrorTreeRmRefsArgument.into();
    };

    match tree_refs::ref_by_name(held.get_root(), &name) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return ErrorTreeRefsNotFound {
                name: name.to_string(),
            }
            .into();
        }
        Err(error) => return ErrorTreeRefsFailed::new(error.to_string()).into(),
    }

    if let Err(error) = tree_refs::remove_ref(held.get_root(), &name) {
        return ErrorTreeRefsFailed::new(error.to_string()).into();
    }

    ResultTreeRmRefs {
        name: name.to_string(),
    }
    .into()
}

/// Result: a ref was removed.
#[derive(Grouped)]
pub struct ResultTreeRmRefs {
    /// The name it was removed by.
    name: String,
}

#[renderer(buffer)]
pub fn render_result_tree_rm_refs(result: ResultTreeRmRefs) {
    r_println!("{}", t!("tree.refs.removed", name = result.name).trim());
}

/// Error: `rm-refs` needs one name.
#[derive(Grouped)]
pub struct ErrorTreeRmRefsArgument;

impl Failure for ErrorTreeRmRefsArgument {
    fn name(&self) -> &'static str {
        "error_tree_refs_argument"
    }

    fn reason(&self) -> String {
        t!("tree.rm_refs.err_argument").trim().to_string()
    }
}

failure!(ErrorTreeRmRefsArgument);

#[renderer(buffer)]
pub fn render_error_tree_rm_refs_argument(_: ErrorTreeRmRefsArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.rm_refs.err_argument").trim()));
    r_eprintln!(
        "{}",
        help_line!(t!("tree.rm_refs.err_argument_help").trim())
    );
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}
