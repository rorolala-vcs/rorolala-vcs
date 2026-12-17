//! The `rola tree ls-tree` command: the entries of one tree version, one a line.

// The handler's parameters are the resources the framework injects, so how many of them there are is
// what the command needs of the run rather than a signature this program shaped.
#![allow(clippy::too_many_arguments, clippy::trivially_copy_pass_by_ref)]

use librorolala::layout::{EntryKind as LayoutEntryKind, Layout, LayoutPath};
use librorolala::storage::{Key, StorageSet};
use librorolala::tree::{EntryKind, TreeEntry, TreeReader, TreeStructure, read_structure};
use librorolala::vcs::{VCSIndex, VCSIndexObject};
use librorolala::workspace::Workspace;
use librorolala::write::entry::{self, Position, Scope};
use mingling::{
    Grouped, LazyRes, Routable, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_print, r_println,
        renderer, routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResStorageSet, ResVCSIndex, ResVault, ResWorkspace};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{Role, err_line, help_line, trd};
use rorolala_utils_location::Locate as _;
use rorolala_utils_location::normalize;
use rust_i18n::t;

use crate::Next;
use crate::complete::{IndexObject, index_keys, strip_written, typing_flag};
use crate::exit_codes::{EC_ERR_TREE_FAILED, EC_HELP};
use crate::failure::failure;
use crate::format::ResFormat;
use crate::hash::hash_head;
use crate::hash::{looks_like_hash, resolve};
use crate::layout::chosen;
use crate::tree::cmd_tree::{ErrorTreeFailed, ErrorTreeHash, ErrorTreeShouldInWorkspace, locate};

/// What an entry is drawn as when the run names no template.

#[help(buffer)]
pub fn help_tree_ls_tree(_: EntryTreeLsTree, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("tree.ls_tree.help"), "rola tree")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryTreeLsTree)]
pub fn desc_tree_ls_tree() -> Description {
    t!("tree.ls_tree.description").to_string().into()
}

/// Completes what `rola tree ls-tree` can be given next.
#[completion(EntryTreeLsTree)]
pub fn complete_tree_ls_tree(ctx: ShellContext) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(&ctx, suggest!());
    }

    Suggest::file_comp()
}

/// Lists the entries one tree version holds
///
/// `TARGET` names the tree, a tree target position inside a tree, or a version hash. With no
/// target the tree the run is standing in is read at the version the Layout names. A directory is
/// answered as `040000 tree -`, a file as
/// `100644 blob <storage>` or `100755 blob <storage>`, a symbolic link as `120000 link <target>`,
/// and a position as `160000 entry <uuid>@<version>`, each followed by its path. Every entry is
/// listed, since a tree structure is already flat and the directory entries are part of what it
/// records.
///
/// `--json` answers with the same entries as data.
///
/// # Errors
///
/// Renders [`ErrorTreeNotATree`](crate::tree::cmd_tree::ErrorTreeNotATree) when the path is not
/// inside a tree, [`ErrorTreeShouldInWorkspace`] when the run is not inside a Workspace,
/// [`ErrorTreeHash`] when a hash names no one version or
/// variant, and [`ErrorTreeLsTreeFailed`] when the structure cannot be read.
#[command(node = "tree.ls-tree", entry = EntryTreeLsTree)]
pub fn tree_ls_tree(args: EntryTreeLsTree) -> Next {
    let picked = args.pick(arg![Option<String>]).pick(&UNMATCHED).to_result();
    let (target, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "tree ls-tree") {
        return next;
    }

    StateTreeLsTree { target }.into()
}

/// The state a listing of one tree version starts in.
#[derive(Grouped)]
pub struct StateTreeLsTree {
    /// The tree or version named, as it was written.
    target: Option<String>,
}

#[chain(routeify)]
pub fn handle_tree_ls_tree(
    state: StateTreeLsTree,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    storage: &mut LazyRes<ResStorageSet>,
    index: &mut LazyRes<ResVCSIndex>,
    format: &mut ResFormat,
) -> Next {
    let StateTreeLsTree { target } = state;

    let layout = match chosen(workspace.get_ref(), vault.get_ref(), None, None) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    let Some(held) = workspace.get_ref().as_ref() else {
        return ErrorTreeShouldInWorkspace.into();
    };

    let Some(store) = storage.get_ref().storage() else {
        return ErrorTreeFailed::new(t!("tree.err_no_store").trim().to_string()).into();
    };
    let Some(index) = index.get_ref().as_ref() else {
        return ErrorTreeFailed::new(t!("tree.err_no_index").trim().to_string()).into();
    };

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return ErrorTreeFailed::new(error.to_string()).into(),
    };

    let structure =
        match resolve_structure(held, &layout, store, index, target.as_deref(), &runtime) {
            Ok(structure) => structure,
            Err(next) => return next,
        };

    format.set("entries", row_values(&structure));

    ResultTreeLsTree { structure }.into()
}

/// The structure a listing names: a version or variant hash, or a tree's recorded version.
pub fn resolve_structure(
    held: &Workspace,
    layout: &Layout,
    store: &StorageSet,
    index: &VCSIndex,
    target: Option<&str>,
    runtime: &tokio::runtime::Runtime,
) -> Result<TreeStructure, Next> {
    if let Some(text) = target
        && looks_like_hash(text)
    {
        // A whole hash is taken as it is, and a head is resolved among what the index holds: what a
        // target may name is read here rather than guessed at from its length.
        let key = match resolve(text, || index_keys(Some(index), IndexObject::Any)) {
            Ok(key) => key,
            Err(miss) => {
                return Err(ErrorTreeHash {
                    hash: text.to_owned(),
                    miss,
                }
                .into());
            }
        };

        return structure_of(index, store, &key, runtime);
    }

    // A tree target path names the tree the position pins, so it is read before the nearest tree
    // that holds it. Another path keeps the nearest tree's recorded structure.
    if let Some(text) = target
        && let Ok(cwd) = std::env::current_dir()
    {
        let disk = normalize(&crate::tree::cmd_tree::resolve(&cwd, text));
        let root = normalize(held.get_root());
        if let Ok(relative) = disk.strip_prefix(&root)
            && let Ok(path) = LayoutPath::from_relative(relative)
        {
            let scope = Scope {
                workspace: held,
                layout,
                index,
                store,
                runtime,
            };
            if let Ok(Some(located)) = entry::locate(&scope, &path)
                && matches!(located.position, Position::Entry { .. })
                && located.data.kind() == LayoutEntryKind::Tree
            {
                let key = entry::projection_of(&scope, located.data.version())
                    .map_err(|error| ErrorTreeFailed::new(error.to_string()).to_chain())?;

                return match runtime.block_on(TreeReader::new(store, key).structure()) {
                    Ok(structure) => Ok(structure),
                    Err(error) => Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
                };
            }
        }
    }

    let tree = locate(held, target)?;

    match runtime.block_on(tree.recorded_structure(layout, index, store)) {
        Ok(structure) => Ok(structure),
        Err(error) => Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
    }
}

/// The structure the version or variant hash names.
///
/// A variant names its structure through the content it holds, and a version names it through the
/// variant it stands on, so either hash reads the same structure.
fn structure_of(
    index: &VCSIndex,
    store: &StorageSet,
    key: &Key,
    runtime: &tokio::runtime::Runtime,
) -> Result<TreeStructure, Next> {
    if let Ok(VCSIndexObject::Variant(variant)) = runtime.block_on(index.read(*key)) {
        let root = Key::new(*variant.storage_hash());

        return match runtime.block_on(TreeReader::new(store, root).structure()) {
            Ok(structure) => Ok(structure),
            Err(error) => Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
        };
    }

    match runtime.block_on(read_structure(index, store, key.digest())) {
        Ok(structure) => Ok(structure),
        Err(error) => Err(ErrorTreeFailed::new(error.to_string()).to_chain()),
    }
}

/// Result: one tree version was listed.
#[derive(Grouped, StructuralData, serde::Serialize)]
pub struct ResultTreeLsTree {
    /// The structure the listing is of.
    structure: TreeStructure,
}

#[renderer(buffer)]
pub fn render_result_tree_ls_tree(
    result: ResultTreeLsTree,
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
                r_eprintln!("{}", err_line!(error.to_string()));
                ec.exit_code = EC_ERR_TREE_FAILED;
            }
        }
    } else {
        for line in rows(&result.structure) {
            r_println!("{line}");
        }
    }
}

/// The entries as the data a template is drawn from: one row each with its mode, type and where it
/// holds content.
fn row_values(structure: &TreeStructure) -> Vec<serde_json::Value> {
    structure
        .entries()
        .iter()
        .map(|entry| {
            let (mode, kind, storage) = match entry.kind() {
                EntryKind::Directory => ("040000", "tree", "-".to_owned()),
                EntryKind::File => {
                    let mode = if entry.mode() == Some(librorolala::tree::FileMode::Executable) {
                        "100755"
                    } else {
                        "100644"
                    };
                    (
                        mode,
                        "blob",
                        entry
                            .storage()
                            .map_or_else(String::new, librorolala::storage::Key::hex),
                    )
                }
                EntryKind::Symlink => (
                    "120000",
                    "link",
                    entry.target().unwrap_or_default().to_owned(),
                ),
                EntryKind::Entry => ("160000", "entry", entry_point(entry)),
            };

            serde_json::json!({
                "mode": mode,
                "type": kind,
                "storage": storage,
                "path": entry.path(),
            })
        })
        .collect()
}

/// One line per entry, as `tree ls-tree` draws them.
#[must_use]
pub fn rows(structure: &TreeStructure) -> Vec<String> {
    structure
        .entries()
        .iter()
        .map(|entry| match entry.kind() {
            EntryKind::File => {
                let mode = if entry.mode() == Some(librorolala::tree::FileMode::Executable) {
                    "100755"
                } else {
                    "100644"
                };
                let storage = entry.storage().map_or_else(String::new, |key| {
                    Role::Content.paint(hash_head(&key.hex()))
                });

                format!("{mode} blob {storage}\t{}", entry.path())
            }
            EntryKind::Directory => format!("040000 tree -\t{}", entry.path()),
            EntryKind::Symlink => format!(
                "120000 link {}\t{}",
                entry.target().unwrap_or_default(),
                entry.path()
            ),
            EntryKind::Entry => format!("160000 entry {}\t{}", entry_point(entry), entry.path()),
        })
        .collect()
}

/// The identity and version a position pins, as `ls-tree` names them: `<uuid>@<version>`.
fn entry_point(entry: &TreeEntry) -> String {
    let Some(record) = entry.record() else {
        return String::new();
    };

    format!(
        "{}@{}",
        record.id(),
        librorolala::storage::Key::new(record.version()).hex()
    )
}

/// Error: a tree's entries could not be listed.
#[derive(Grouped)]
pub struct ErrorTreeLsTreeFailed {
    /// What happened.
    cause: String,
}

impl Failure for ErrorTreeLsTreeFailed {
    fn name(&self) -> &'static str {
        "error_tree_ls_tree_failed"
    }

    fn reason(&self) -> String {
        t!("tree.ls_tree.err_failed", cause = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorTreeLsTreeFailed);

#[renderer(buffer)]
pub fn render_error_tree_ls_tree_failed(error: ErrorTreeLsTreeFailed, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("tree.ls_tree.err_failed_help").trim()));
    ec.exit_code = EC_ERR_TREE_FAILED;
}
