//! The `rola layout entries` command: what a Layout's entries hold.

use librorolala::storage::Key;
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    macros::{
        arg, buffer, chain, command, completion, empty_result, help, metadata, r_eprintln, r_print,
        r_println, render_each, renderer, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResVault, ResWorkspace};
use rorolala_utils_cli_theme::{Column, Role, Table, err_line, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{
    cached_layout_uuids, chosen_layout, filling_flag, flag_value, is_flag, layout_uuids, offer,
    strip_written, typing_flag, workspace_layout_names,
};
use crate::exit_codes::{EC_ERR_FORMAT, EC_HELP};
use crate::format::ResFormat;
use crate::hash::{UuidMiss, hash_head, resolve_uuid_among, uuid_head};
use crate::layout::{ARG_REMOTE, ErrorLayoutArgument, ErrorLayoutUuid, chosen, tracked_vault};
use crate::table;

/// The prefix a remote path carries when the file has been deprecated.
///
/// It is the same marker the Vault-side move works by: a file moved under `@/removed/` reads as
/// deprecated, and everything else reads as live. A local Layout names its own files and never
/// carries the marker, so what is read locally is never deprecated.
const REMOVED_PREFIX: &str = "@/removed/";

/// The Layout to work on; the one being worked in when none is named.
///
/// It names a Layout of the Workspace's. A Vault's own Layout is read with `--remote` instead,
/// which names no Layout at all.
const ARG_LAYOUT: PickerArg<'static, Option<String>> = arg![layout: Option<String>];

/// The `Uuid` to list alone; every entry when none is named.
const ARG_UUID: PickerArg<'static, Option<String>> = arg![uuid: Option<String>];

#[help(buffer)]
pub fn help_layout_entries(_: EntryLayoutEntries, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_entries.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutEntries)]
pub fn desc_layout_entries() -> Description {
    t!("cmd_layout_entries.description").to_string().into()
}

/// Completes what `rola layout entries` can be given next.
///
/// Both words answer flags: `--layout` names a Layout a run can work on, `--remote` reads the
/// Vault's own instead, and `--uuid` names an entry of whichever of the two the line already
/// asked for, or of the one being worked in when it asked for neither.
#[completion(EntryLayoutEntries)]
pub fn complete_layout_entries(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if filling_flag(&ctx, &ARG_LAYOUT) {
        return offer(&ctx, workspace_layout_names(workspace.get_ref()));
    }

    if filling_flag(&ctx, &ARG_UUID) {
        // `--remote` may be written before or after `--uuid`, so the line is read whole rather
        // than only for the word beside the one being filled.
        if ctx.all_words.iter().any(|word| is_flag(word, &ARG_REMOTE)) {
            let Ok(vault_name) = tracked_vault(workspace.get_ref(), remote.get_ref()) else {
                return suggest!();
            };

            return offer(
                &ctx,
                cached_layout_uuids(workspace.get_ref(), remote.get_ref(), &vault_name),
            );
        }

        let named = flag_value(&ctx, &ARG_LAYOUT);
        let Some(layout) = chosen_layout(workspace.get_ref(), vault.get_ref(), named.as_deref())
        else {
            return suggest!();
        };

        return offer(&ctx, layout_uuids(&layout));
    }

    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_LAYOUT: t!("cmd_layout_entries.complete.layout"),
                ARG_REMOTE: t!("cmd_layout.complete.remote"),
                ARG_UUID: t!("cmd_layout_entries.complete.uuid"),
            },
        );
    }

    suggest!()
}

/// Lists what a Layout's entries hold
///
/// Every entry is listed, one that is at no path is listed with an empty one, with the path it is
/// at, the `Uuid` it is known by, the version it is at, and the account that holds it, or a
/// placeholder when nobody does. `--uuid` lists one of them alone, which is how a file is asked
/// after: `deprecated` says whether the Vault has moved it under `@/removed/`.
///
/// `--remote` reads the Vault's own Layout instead of the one being worked in, and cannot be
/// written beside `--layout`: both name which Layout is read, so a run that wrote both is refused
/// rather than answered with either.
///
/// # Errors
///
/// Renders the run-not-in-a-place failure when the run is in neither a Workspace nor a Vault,
/// [`ErrorLayoutUuid`] when the `Uuid` given does not read, [`ErrorLayoutArgument`] when `--remote`
/// is written beside `--layout`, and the argument or not-there failures when the Layout named could
/// not be read.
#[command(node = "layout.entries", entry = EntryLayoutEntries)]
pub fn layout_entries(args: EntryLayoutEntries) -> Next {
    // UNWRAP: Picking flags cannot fail: a flag that is absent is `None`, not an error.
    let (layout, remote, uuid) = args
        .pick(ARG_LAYOUT)
        .pick(ARG_REMOTE)
        .pick(ARG_UUID)
        .unwrap();
    let remote = matches!(remote, Flag::Active);

    // Two answers to one question: `--layout` names a Layout and `--remote` names the Vault's own,
    // so a run that wrote both asked for two of them.
    if remote && layout.is_some() {
        return ErrorLayoutArgument.into();
    }

    StateLayoutEntries {
        layout,
        remote,
        vault: None,
        id: uuid,
    }
    .into()
}

/// The state a listing of the entries starts in.
#[derive(Grouped)]
pub struct StateLayoutEntries {
    /// The Layout to read, when one was named.
    layout: Option<String>,
    /// Whether the Vault's own Layout is read rather than the one being worked in.
    remote: bool,
    /// The Vault whose own Layout is read, when the caller has already worked out which.
    vault: Option<String>,
    /// The entry to read alone, when one was named.
    id: Option<String>,
}

impl StateLayoutEntries {
    /// The state that lists every entry of the Layout `layout` names.
    ///
    /// Naming none reads the one being worked in, which is what the state a run starts in means
    /// anyway; it is public so that a command which lists in another shape, `rola entries`, says
    /// which Layout is read without keeping a second reading of its own.
    #[must_use]
    pub fn every(layout: Option<String>) -> Self {
        Self {
            layout,
            remote: false,
            vault: None,
            id: None,
        }
    }

    /// The state that lists every entry of the Vault `vault`'s own Layout.
    ///
    /// It is what a caller that has already resolved the Vault says, so that the reading of which
    /// Vault a Layout tracks is not made twice.
    #[must_use]
    pub fn every_remote(vault: String) -> Self {
        Self {
            layout: None,
            remote: true,
            vault: Some(vault),
            id: None,
        }
    }
}

#[chain]
pub fn handle_layout_entries(
    state: StateLayoutEntries,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    format: &mut ResFormat,
) -> Next {
    let StateLayoutEntries {
        layout,
        remote: asked,
        vault: resolved,
        id,
    } = state;

    let remote = if asked {
        let vault = match resolved {
            Some(vault) => vault,
            None => match tracked_vault(workspace.get_ref(), remote.get_ref()) {
                Ok(vault) => vault,
                Err(next) => return next,
            },
        };

        Some(vault)
    } else {
        None
    };

    let layout = match chosen(
        workspace.get_ref(),
        vault.get_ref(),
        layout.as_deref(),
        remote.as_deref(),
    ) {
        Ok(layout) => layout,
        Err(next) => return next,
    };

    let id = match id {
        Some(word) => match resolve_uuid_among(
            &word,
            &layout
                .entries()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
        ) {
            Ok(id) => Some(id.to_string()),
            Err(UuidMiss::Unknown) => None,
            Err(miss) => return ErrorLayoutUuid { uuid: word, miss }.into(),
        },
        None => None,
    };

    let mut entries: Vec<EntryItem> = layout
        .entries()
        .into_iter()
        .map(|(entry, data)| {
            let path = layout.path_of(entry);
            let deprecated = path
                .as_ref()
                .is_some_and(|path| path.as_str().starts_with(REMOVED_PREFIX));

            EntryItem {
                path: path.map_or_else(
                    || ".".to_owned(),
                    |path| {
                        if path.is_root() {
                            ".".to_owned()
                        } else {
                            path.as_str().to_owned()
                        }
                    },
                ),
                uuid: entry.to_string(),
                version: Key::new(data.version()).hex(),
                owner: data.owner().unwrap_or_default().to_owned(),
                description: data.description().to_owned(),
                deprecated,
            }
        })
        .collect();

    // Asking after one entry keeps only it, and one the Layout does not name leaves the listing
    // empty rather than being an error: what a caller asked is what the Layout holds, and it holds
    // no such entry.
    if let Some(id) = id {
        entries.retain(|entry| entry.uuid == id);
    }

    entries.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.uuid.cmp(&right.uuid))
    });

    if format.is_structured() {
        render_each!(&entries);

        return empty_result!();
    }

    format.set(
        "entries",
        entries
            .iter()
            .map(|entry| serde_json::json!(entry))
            .collect(),
    );

    ResultLayoutEntries { entries }.into()
}

/// One entry, as `layout entries` shows it.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct EntryItem {
    /// The path it is at, empty when it is at none.
    path: String,
    /// The `Uuid` it is known by.
    uuid: String,
    /// The version it is at, as hex.
    version: String,
    /// The account that holds it, empty when none does, which the table draws as a placeholder.
    owner: String,
    /// What it says about itself.
    description: String,
    /// Whether the Vault has deprecated it, by moving it under `@/removed/`.
    deprecated: bool,
}

/// What one entry is drawn as, in the plain listing and in the stream's fallback.
#[renderer(buffer)]
pub fn render_entry_item(item: EntryItem) {
    let owner = if item.owner.is_empty() {
        Role::Muted.paint("-")
    } else {
        Role::Person.paint(&item.owner)
    };

    r_println!(
        "{}  {}  {}  {}",
        item.path,
        Role::Identity.paint(uuid_head(&item.uuid)),
        Role::Revision.paint(hash_head(&item.version)),
        owner
    );
}

/// Result: a Layout's entries were listed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutEntries {
    /// Each entry, in path order.
    entries: Vec<EntryItem>,
}

#[renderer(buffer)]
pub fn render_result_layout_entries(
    result: ResultLayoutEntries,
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
    } else if result.entries.is_empty() {
        return mingling::RenderResult::default();
    } else {
        let mut drawn = Table::new([
            Column::auto(t!("common.table.path")),
            Column::auto(t!("common.table.uuid")),
            Column::auto(t!("common.table.version")),
            Column::auto(t!("common.table.owner")),
        ]);

        for entry in &result.entries {
            // An entry nobody holds is drawn as the same placeholder as every other table, rather
            // than as an empty cell a reader would take for a value the table failed to work out.
            let owner = if entry.owner.is_empty() {
                table::dash()
            } else {
                table::person(&entry.owner)
            };

            drawn.row([
                table::path(&entry.path),
                table::identity(&entry.uuid),
                table::revision(&entry.version),
                owner,
            ]);
        }

        r_println!("{}", drawn.render());
    }
}
