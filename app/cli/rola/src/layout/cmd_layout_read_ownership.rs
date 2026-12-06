//! The `rola layout read-ownership` command: who holds one entry, from the fetched copy.
//!
//! Nothing is reached for here: what is read is the copy a
//! [`fetch`](crate::layout::cmd_layout_fetch) wrote, so a run with no copy, or one whose copy does
//! not name the entry, is told to fetch rather than left to reach a Vault that may be elsewhere.

use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResWorkspace};
use rorolala_utils_cli_theme::{Role, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{
    cached_layout_uuids, offer, positional, positional_word, typing_flag, vault_names,
};
use crate::exit_codes::EC_HELP;
use crate::hash::{resolve_uuid, uuid_head};
use crate::layout::{
    ErrorLayoutArgument, ErrorLayoutUuid, ErrorOwnershipUnknown, cached_vault_copy, vault_and_uuid,
};

#[help(buffer)]
pub fn help_layout_read_ownership(_: EntryLayoutReadOwnership, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_read_ownership.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutReadOwnership)]
pub fn desc_layout_read_ownership() -> Description {
    t!("cmd_layout_read_ownership.description")
        .to_string()
        .into()
}

/// Completes what `rola layout read-ownership` can be given next.
///
/// The Vault may be named first and the `Uuid` follows it, so the names are offered where the Vault
/// belongs and the entries the copy fetched under a name holds everywhere.
#[completion(EntryLayoutReadOwnership)]
pub fn complete_layout_read_ownership(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if typing_flag(&ctx) {
        return suggest!();
    }

    let named = positional_word(&ctx, "read-ownership", 0).unwrap_or_default();
    let mut names = if positional(&ctx, "read-ownership") == 0 {
        vault_names(remote.get_ref())
    } else {
        Vec::new()
    };
    names.extend(cached_layout_uuids(
        workspace.get_ref(),
        remote.get_ref(),
        &named,
    ));

    offer(&ctx, names)
}

/// Reads who holds an entry, from the Vault's fetched copy
///
/// `VAULT` names the Vault whose copy is read, as
/// [`rola layout fetch`](crate::layout::cmd_layout_fetch) reads it. Naming none reads the copy of
/// the one the Workspace reaches for by default. `UUID` is the `Uuid` of the entry to read.
///
/// Nothing is reached for: what is answered comes from the copy under
/// `.rola/cache/readonly-layouts/`, so it says what the Vault held when it was last fetched.
///
/// # Errors
///
/// Renders [`ErrorShouldInWorkspace`] when the run is not inside a Workspace,
/// [`ErrorRemoteVault`] when no copy could be named, [`ErrorLayoutArgument`] when the arguments
/// name no entry, [`ErrorLayoutNotCached`] when the Vault's Layout was never fetched,
/// [`ErrorOwnershipUnknown`] when the copy names no such entry, and [`ErrorLayoutFailed`] when a
/// copy that is there cannot be read.
///
/// [`ErrorShouldInWorkspace`]: crate::error::ErrorShouldInWorkspace
/// [`ErrorRemoteVault`]: crate::error::ErrorRemoteVault
/// [`ErrorLayoutNotCached`]: crate::layout::ErrorLayoutNotCached
/// [`ErrorLayoutFailed`]: crate::layout::ErrorLayoutFailed
#[command(node = "layout.read-ownership", entry = EntryLayoutReadOwnership)]
pub fn layout_read_ownership(args: EntryLayoutReadOwnership) -> Next {
    let words: Vec<String> = args.pick(arg![Vec<String>]).unwrap_or_default();

    let Some((vault, id)) = vault_and_uuid(&words) else {
        return ErrorLayoutArgument.into();
    };

    StateLayoutReadOwnership { vault, id }.into()
}

/// The state of reading who holds an entry.
#[derive(Grouped)]
pub struct StateLayoutReadOwnership {
    /// The Vault whose copy is read, or nothing when the Workspace's own choice is read.
    vault: Option<String>,
    /// The entry to read.
    id: String,
}

#[chain(routeify)]
pub fn handle_layout_read_ownership(
    state: StateLayoutReadOwnership,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Next {
    workspace.get_ref().check()?;

    // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run did
    // not fail, so there is a Workspace here to hand on.
    let held = workspace.get_ref().as_ref().unwrap();

    let name = remote
        .get_ref()
        .name_or_default(state.vault.unwrap_or_default())?;

    // A copy that was never fetched is not a copy with nothing in it: a directory the Layout's own files are not in is
    // said as nothing fetched rather than as a Layout naming no such entry.
    let layout = cached_vault_copy(held, &name)?;

    let id = match resolve_uuid(&state.id, || {
        layout.entries().into_iter().map(|(id, _)| id).collect()
    }) {
        Ok(id) => id,
        Err(miss) => {
            return ErrorLayoutUuid {
                uuid: state.id,
                miss,
            }
            .into();
        }
    };

    let uuid = id.to_string();

    match layout.entry(id) {
        None => ErrorOwnershipUnknown { uuid }.into(),
        Some(data) => ResultLayoutOwnership {
            owner: data.owner().map(str::to_owned),
            uuid,
        }
        .into(),
    }
}

/// Result: who holds one entry was read.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutOwnership {
    /// The entry that was read.
    uuid: String,
    /// The account that holds it, or nothing when nobody does.
    owner: Option<String>,
}

#[renderer(buffer)]
pub fn render_result_layout_ownership(result: ResultLayoutOwnership) {
    let uuid = Role::Identity.paint(uuid_head(&result.uuid));
    let said = result.owner.map_or_else(
        || {
            t!(
                "cmd_layout_read_ownership.result_unowned",
                uuid = uuid.as_str()
            )
        },
        |owner| {
            t!(
                "cmd_layout_read_ownership.result_owner",
                uuid = uuid.as_str(),
                owner = Role::Person.paint(&owner)
            )
        },
    );

    r_println!("{}", said.trim());
}
