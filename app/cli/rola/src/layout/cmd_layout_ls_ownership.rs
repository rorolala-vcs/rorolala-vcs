//! The `rola layout ls-ownership` command: who holds every entry, from the fetched copy.
//!
//! What [`read-ownership`](crate::layout::cmd_layout_read_ownership) answers about one entry, this
//! answers about all of them at once: every entry the copy names, with whoever holds it. Nothing is
//! reached for, so a run with no copy is told to fetch.

use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest, Wrap,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, empty_result, help, metadata, r_eprintln,
        r_println, render_each, renderer, routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResWorkspace};
use rorolala_utils_cli_theme::{Column, Role, Table, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{offer, positional, typing_flag, vault_names};
use crate::exit_codes::EC_HELP;
use crate::format::ResFormat;
use crate::hash::uuid_head;
use crate::layout::cached_vault_copy;
use crate::table;

#[help(buffer)]
pub fn help_layout_ls_ownership(_: EntryLayoutLsOwnership, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_ls_ownership.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutLsOwnership)]
pub fn desc_layout_ls_ownership() -> Description {
    t!("cmd_layout_ls_ownership.description").to_string().into()
}

/// Completes what `rola layout ls-ownership` can be given next.
///
/// The one word is the Vault whose copy is read, so the names the Workspace has bound are what is
/// offered; naming none reads the one it reaches for.
#[completion(EntryLayoutLsOwnership)]
pub fn complete_layout_ls_ownership(
    ctx: ShellContext,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if typing_flag(&ctx) || positional(&ctx, "ls-ownership") != 0 {
        return suggest!();
    }

    offer(&ctx, vault_names(remote.get_ref()))
}

/// Lists who holds each entry, from the Vault's fetched copy
///
/// `VAULT` names the Vault whose copy is read, as
/// [`rola layout fetch`](crate::layout::cmd_layout_fetch) reads it. Naming none reads the copy of
/// the one the Workspace reaches for by default.
///
/// Nothing is reached for: what is listed comes from the copy under `.rola/cache/readonly-layouts/`,
/// so it says what the Vault held when it was last fetched. One entry a line: its `Uuid`, and the
/// account that holds it, or that nobody does.
///
/// # Errors
///
/// Renders [`ErrorShouldInWorkspace`] when the run is not inside a Workspace,
/// [`ErrorRemoteVault`] when no copy could be named, [`ErrorLayoutNotCached`] when the Vault's
/// Layout was never fetched, and [`ErrorLayoutFailed`] when a copy that is there cannot be read.
///
/// [`ErrorShouldInWorkspace`]: crate::error::ErrorShouldInWorkspace
/// [`ErrorRemoteVault`]: crate::error::ErrorRemoteVault
/// [`ErrorLayoutNotCached`]: crate::layout::ErrorLayoutNotCached
/// [`ErrorLayoutFailed`]: crate::layout::ErrorLayoutFailed
#[command(node = "layout.ls-ownership", entry = EntryLayoutLsOwnership)]
pub fn layout_ls_ownership(args: EntryLayoutLsOwnership) -> Next {
    // UNWRAP: Picking cannot fail: a positional that is absent is `None`, and naming none is what
    // lets the Workspace's own choice be the one that is read.
    let (named, unmatched): (Option<String>, _) =
        args.pick(arg![Option<String>]).pick(&UNMATCHED).unwrap();

    if let Some(next) = crate::unmatched::refused(&unmatched, "layout ls-ownership") {
        return next;
    }

    StateLayoutLsOwnership::from(named).into()
}

/// The state of listing who holds each entry.
///
/// Which Vault's copy is read is the whole of what is said: naming none reads the one the
/// Workspace reaches for by default.
#[derive(Grouped, Wrap)]
pub struct StateLayoutLsOwnership {
    /// The Vault whose copy is read, or nothing when the Workspace's own choice is read.
    vault: Option<String>,
}

#[chain(routeify)]
pub fn handle_layout_ls_ownership(
    state: StateLayoutLsOwnership,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    format: &ResFormat,
) -> Next {
    workspace.get_ref().check()?;

    // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run did
    // not fail, so there is a Workspace here to hand on.
    let held = workspace.get_ref().as_ref().unwrap();

    let name = remote
        .get_ref()
        .name_or_default(state.vault.unwrap_or_default())?;

    // A copy that was never fetched is not a copy with nothing in it: a directory the Layout's own files are not in is
    // said as nothing fetched rather than as a Layout holding no entries.
    let layout = cached_vault_copy(held, &name)?;

    // What a Layout answers with is in no order a reader can rely on, so the entries are held in
    // the order a listing is read in: by the `Uuid` each is known by.
    let mut owners: Vec<OwnershipItem> = layout
        .entries()
        .into_iter()
        .map(|(id, data)| OwnershipItem {
            uuid: id.to_string(),
            owner: data.owner().map(str::to_owned),
        })
        .collect();
    owners.sort_by(|left, right| left.uuid.cmp(&right.uuid));

    if format.is_structured() {
        render_each!(&owners);

        return empty_result!();
    }

    ResultLayoutOwnerships { owners }.into()
}

/// One entry, as `ls-ownership` shows it.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct OwnershipItem {
    /// The `Uuid` the entry is known by.
    uuid: String,
    /// The account that holds it, or nothing when nobody does.
    owner: Option<String>,
}

/// Result: who holds each entry was listed.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutOwnerships {
    /// Each entry, in `Uuid` order.
    owners: Vec<OwnershipItem>,
}

#[renderer(buffer)]
pub fn render_result_layout_ownerships(result: ResultLayoutOwnerships) {
    if result.owners.is_empty() {
        return mingling::RenderResult::default();
    }

    let mut drawn = Table::new([
        Column::auto(t!("common.table.uuid")),
        Column::auto(t!("common.table.owner")),
    ]);

    for item in &result.owners {
        let owner = item
            .owner
            .as_deref()
            .map_or_else(table::dash, table::person);

        drawn.row([table::identity(&item.uuid), owner]);
    }

    r_println!("{}", drawn.render());
}

/// What one entry is said as, in the plain listing and in the stream's fallback.
fn ownership_line(item: &OwnershipItem) -> String {
    let uuid = Role::Identity.paint(uuid_head(item.uuid.as_str()));
    let said = item.owner.as_deref().map_or_else(
        || t!("cmd_layout_ls_ownership.result_unowned", uuid = uuid),
        |owner| {
            t!(
                "cmd_layout_ls_ownership.result_owner",
                uuid = uuid,
                owner = Role::Person.paint(owner)
            )
        },
    );

    said.trim().to_owned()
}

/// What one entry is drawn as.
#[renderer(buffer)]
pub fn render_ownership_item(item: OwnershipItem) {
    r_println!("{}", ownership_line(&item));
}
