//! The `rola tree set-refs` command: create or move a local name of a root tree.

use librorolala::layout::{EntryKind, LayoutPath};
use librorolala::storage::Key;
use librorolala::tree_refs::{self, RefName, TreeRef};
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
use uuid::Uuid;

use crate::Next;
use crate::exit_codes::{EC_ERR_TREE_ARGUMENT, EC_HELP};
use crate::failure::failure;
use crate::hash::{looks_like_uuid_head, resolve_uuid};
use crate::layout::ErrorLayoutUuid;
use crate::tree::cmd_tree::ErrorTreeShouldInWorkspace;
use crate::tree::cmd_tree_refs::{
    ErrorTreeRefsFailed, ErrorTreeRefsNotCached, ErrorTreeRefsNotTree,
};

#[help(buffer)]
pub fn help_tree_set_refs(_: EntryTreeSetRefs, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.set_refs.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeSetRefs)]
pub fn desc_tree_set_refs() -> Description {
    t!("tree.set_refs.description").to_string().into()
}

/// Completes what `rola tree set-refs` can be given next.
///
/// A name is the run's own, and a target is a `Uuid` or a path of the Vault's Layout, so there is
/// nothing here to offer.
#[completion(EntryTreeSetRefs)]
pub fn complete_tree_set_refs(_ctx: ShellContext) -> Suggest {
    suggest!()
}

/// Creates or moves a local name of a root tree
///
/// `NAME` is the name the ref takes under `.rola/info/tree/refs/`, and `TARGET` is the tree it
/// points at: a `Uuid` this Layout or the Vault's cached Layout holds, or a path of the Vault's
/// cached Layout. A name another ref holds is moved to the new tree, which is what a branch does.
///
/// Neither the Workspace's `current` name nor the Vault is changed: a ref names a tree for this
/// Workspace alone.
///
/// # Errors
///
/// Renders [`ErrorTreeRefsNotTree`] when the target is a file, [`ErrorTreeRefsNotCached`] when a
/// target of the Vault's side is read and its Layout was never fetched, [`ErrorTreeRefsFailed`] when
/// the target names nothing or the ref cannot be written, [`ErrorTreeShouldInWorkspace`] when the
/// run is not inside a Workspace, and [`ErrorTreeSetRefsArgument`] when a name or a target cannot be
/// used.
#[command(node = "tree.set-refs", entry = EntryTreeSetRefs)]
pub fn tree_set_refs(args: EntryTreeSetRefs) -> Next {
    let picked = args.pick(arg![Vec<String>]).pick(&UNMATCHED).to_result();
    let (words, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree set-refs") {
        return next;
    }

    if words.len() != 2 {
        return ErrorTreeSetRefsArgument.into();
    }

    StateTreeSetRefs {
        name: words[0].clone(),
        target: words[1].clone(),
    }
    .into()
}

/// The state a ref's creation starts in.
#[derive(Grouped)]
pub struct StateTreeSetRefs {
    /// The name the ref takes.
    name: String,
    /// The tree it points at.
    target: String,
}

#[chain(routeify)]
pub fn handle_tree_set_refs(
    state: StateTreeSetRefs,
    workspace: &mut LazyRes<ResWorkspace>,
) -> Next {
    let StateTreeSetRefs { name, target } = state;

    workspace.get_ref().check()?;

    // UNWRAP: `check` above is what a run without a Workspace fails with, and this run did not
    // fail, so there is a Workspace here to write into.
    let held = workspace.get_ref().as_ref().unwrap();

    let Ok(name) = RefName::new(&name) else {
        return ErrorTreeSetRefsArgument.into();
    };

    let layout = match held.layout_if_there() {
        Ok(Some(layout)) => layout,
        Ok(None) => return ErrorTreeShouldInWorkspace.into(),
        Err(error) => return ErrorTreeRefsFailed::new(error.to_string()).into(),
    };

    let copy = cached(held);
    let mut candidates: Vec<Uuid> = layout.entries().into_iter().map(|(id, _)| id).collect();

    if let Some(copy) = &copy {
        candidates.extend(copy.entries().into_iter().map(|(id, _)| id));
    }

    candidates.sort();
    candidates.dedup();

    let (id, data) = if looks_like_uuid_head(&target) || Uuid::parse_str(&target).is_ok() {
        let id = match resolve_uuid(&target, || candidates.clone()) {
            Ok(id) => id,
            Err(miss) => {
                return ErrorLayoutUuid {
                    uuid: target.clone(),
                    miss,
                }
                .into();
            }
        };

        if let Some(data) = layout.entry(id) {
            (id, data)
        } else {
            let Some(copy) = copy.as_ref() else {
                return ErrorTreeRefsNotCached.into();
            };

            let Some(data) = copy.entry(id) else {
                return ErrorTreeRefsFailed::new(
                    t!("tree.refs.err_unknown_uuid", uuid = target).trim(),
                )
                .into();
            };

            (id, data)
        }
    } else {
        let Ok(path) = LayoutPath::new(&target) else {
            return ErrorTreeSetRefsArgument.into();
        };
        let Some(copy) = copy.as_ref() else {
            return ErrorTreeRefsNotCached.into();
        };
        let Some(id) = copy.id_of(&path) else {
            return ErrorTreeRefsFailed::new(
                t!("tree.refs.err_unknown_path", path = target).trim(),
            )
            .into();
        };
        let Some(data) = copy.entry(id) else {
            return ErrorTreeRefsFailed::new(
                t!("tree.refs.err_unknown_path", path = target).trim(),
            )
            .into();
        };

        (id, data)
    };

    if data.kind() != EntryKind::Tree {
        return ErrorTreeRefsNotTree { target }.into();
    }

    let tree_ref = TreeRef {
        name,
        id,
        cached: data.version(),
    };
    if let Err(error) = tree_refs::write_ref(held.get_root(), &tree_ref) {
        return ErrorTreeRefsFailed::new(error.to_string()).into();
    }

    ResultTreeSetRefs {
        name: tree_ref.name.to_string(),
        uuid: id.to_string(),
        version: Key::new(tree_ref.cached).hex(),
    }
    .into()
}

/// The Vault's cached Layout, when the Layout tracks one and its copy is here.
fn cached(held: &librorolala::workspace::Workspace) -> Option<librorolala::layout::Layout> {
    let track = held.layout_track().ok().flatten()?;

    crate::layout::cached_vault_copy(held, &track).ok()
}

/// Result: a ref was created or moved.
#[derive(Grouped)]
pub struct ResultTreeSetRefs {
    /// The name it was written under.
    name: String,
    /// The `Uuid` it names.
    uuid: String,
    /// The version it was written at, as hex.
    version: String,
}

#[renderer(buffer)]
pub fn render_result_tree_set_refs(result: ResultTreeSetRefs) {
    r_println!(
        "{}",
        t!(
            "tree.refs.added",
            name = result.name,
            uuid = result.uuid,
            version = result.version
        )
        .trim()
    );
}

/// Error: `set-refs` needs one name and one target.
#[derive(Grouped)]
pub struct ErrorTreeSetRefsArgument;

impl Failure for ErrorTreeSetRefsArgument {
    fn name(&self) -> &'static str {
        "error_tree_refs_argument"
    }

    fn reason(&self) -> String {
        t!("tree.set_refs.err_argument").trim().to_string()
    }
}

failure!(ErrorTreeSetRefsArgument);

#[renderer(buffer)]
pub fn render_error_tree_refs_argument2(_: ErrorTreeSetRefsArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("tree.set_refs.err_argument").trim()));
    r_eprintln!(
        "{}",
        help_line!(t!("tree.set_refs.err_argument_help").trim())
    );
    ec.exit_code = EC_ERR_TREE_ARGUMENT;
}
