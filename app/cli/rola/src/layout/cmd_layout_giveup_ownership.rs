//! The `rola layout giveup-ownership` command: letting go of an entry.
//!
//! The other half of [`req-ownership`](crate::layout::cmd_layout_req_ownership): an account that is
//! done with an entry asks the Vault to name nobody, which it does when this account holds it. What
//! the Workspace keeps as a copy is changed to match.

use librorolala::daemon::{GiveupOwnershipRequest, Ownership, action_giveup_ownership};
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
use rorolala_cli_setups::{ResCurrentRemoteVault, ResOffline, ResWorkspace};
use rorolala_utils_cli_theme::{Role, trd};
use rust_i18n::t;
use serde::Serialize;
use uuid::Uuid;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{
    cached_layout_uuids, offer, positional, positional_word, typing_flag, vault_names,
};
use crate::error::ErrorOffline;
use crate::exit_codes::EC_HELP;
use crate::hash::{resolve_uuid, uuid_head};
use crate::keys::account_named;
use crate::layout::{
    ErrorLayoutArgument, ErrorLayoutFailed, ErrorLayoutUuid, ErrorOwnershipHeld,
    ErrorOwnershipMissing, cached_copy, vault_and_uuids, write_cached_owners,
};

#[help(buffer)]
pub fn help_layout_giveup_ownership(_: EntryLayoutGiveupOwnership, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("cmd_layout_giveup_ownership.help"),
            "rola layout"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryLayoutGiveupOwnership)]
pub fn desc_layout_giveup_ownership() -> Description {
    t!("cmd_layout_giveup_ownership.description")
        .to_string()
        .into()
}

/// Completes what `rola layout giveup-ownership` can be given next.
///
/// The Vault may be named first and the `Uuid`s follow it, so the names are offered where the Vault
/// belongs and the entries the copy fetched under a name holds are offered throughout: a run that
/// named no Vault is reaching for the one the Workspace does.
#[completion(EntryLayoutGiveupOwnership)]
pub fn complete_layout_giveup_ownership(
    ctx: ShellContext,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if typing_flag(&ctx) {
        return suggest!();
    }

    let named = positional_word(&ctx, "giveup-ownership", 0).unwrap_or_default();
    let mut names = if positional(&ctx, "giveup-ownership") == 0 {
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

/// Asks the Vault to name nobody as an entry's holder
///
/// `VAULT` names the Vault to reach, as [`rola layout req-ownership`](crate::layout::cmd_layout_req_ownership)
/// reads it. Naming none reaches for the one the Workspace reaches for by default. Each `UUID` is
/// the `Uuid` of an entry to let go of, and they are let go of in the order they are named.
///
/// An entry this account holds is named as nobody's. One another account holds is left alone, and
/// the run is told who holds it, where that happens nothing after it is let go of, so a run that
/// names several stops at the first one it cannot let go of. One nobody holds is already what was
/// asked for. The copy fetched here, when there is one, is changed to agree with the Vault; a run
/// that never fetched is not refused for it.
///
/// # Errors
///
/// Every way this can fail is one the part that knows reports for itself, and `routeify` carries
/// it out: the run is not where the exchange is spoken from ([`ErrorShouldInWorkspace`]), the
/// Workspace has no Vault to hand it ([`ErrorRemoteVault`]), the run acts as no account or as one
/// no scope holds ([`ErrorNoAccount`], [`ErrorAccountUnknown`]), the arguments name no entry
/// ([`ErrorLayoutArgument`]), the Vault holds no such entry ([`ErrorOwnershipMissing`]), another
/// account holds it ([`ErrorOwnershipHeld`]), or the exchange itself failed ([`ActionError`]).
///
/// [`ErrorShouldInWorkspace`]: crate::error::ErrorShouldInWorkspace
/// [`ErrorRemoteVault`]: crate::error::ErrorRemoteVault
/// [`ErrorNoAccount`]: crate::account::ErrorNoAccount
/// [`ErrorAccountUnknown`]: crate::keys::ErrorAccountUnknown
/// [`ActionError`]: librorolala::protocol::ActionError
#[command(node = "layout.giveup-ownership", entry = EntryLayoutGiveupOwnership)]
pub fn layout_giveup_ownership(args: EntryLayoutGiveupOwnership, offline: &ResOffline) -> Next {
    // What is let go of is written in the Vault's own Layout, so an offline run has no part of
    // this to do.
    if **offline {
        return ErrorOffline.into();
    }

    let words: Vec<String> = args.pick(arg![Vec<String>]).unwrap_or_default();

    let Some((vault, ids)) = vault_and_uuids(&words) else {
        return ErrorLayoutArgument.into();
    };

    StateLayoutGiveupOwnership { vault, ids }.into()
}

/// The state of letting go of entries.
#[derive(Grouped)]
pub struct StateLayoutGiveupOwnership {
    /// The Vault to reach, or nothing when the Workspace's own choice is reached for.
    vault: Option<String>,
    /// The entries to let go of, in the order they were named.
    ids: Vec<String>,
}

#[chain(routeify)]
pub fn handle_layout_giveup_ownership(
    state: StateLayoutGiveupOwnership,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    current: &mut LazyRes<ResCurrentAccount>,
) -> Next {
    workspace.get_ref().check()?;

    // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run did
    // not fail, so there is a Workspace here to hand on.
    let held = workspace.get_ref().as_ref().unwrap();

    let name = remote
        .get_ref()
        .name_or_default(state.vault.unwrap_or_default())?;
    let target = remote.get_ref().vault_or_default(name.clone())?;

    let account_name = current.get_ref().must_bind()?;
    let account = account_named(&account_name, Some(held), None)?;

    let copy = match cached_copy(held, &name) {
        Ok(copy) => copy,
        Err(error) => return ErrorLayoutFailed::new(error.to_string()).into(),
    };
    let candidates: Vec<Uuid> = copy.as_ref().map_or_else(Vec::new, |layout| {
        layout.entries().into_iter().map(|(id, _)| id).collect()
    });
    let mut ids: Vec<Uuid> = Vec::with_capacity(state.ids.len());

    for word in &state.ids {
        match resolve_uuid(word, || candidates.clone()) {
            Ok(id) => ids.push(id),
            Err(miss) => {
                return ErrorLayoutUuid {
                    uuid: word.clone(),
                    miss,
                }
                .into();
            }
        }
    }

    let count = ids.len();
    let named: Vec<String> = ids.iter().map(ToString::to_string).collect();

    // The `Uuid`s are let go of in one batch rather than one connection apiece: the action answers
    // with one outcome per entry, in the order they were named, and the bar is unnamed because this
    // door is not watched. What a run was told is read here, where the words it is said in are.
    let answer = action_giveup_ownership(
        held,
        &account,
        target.to_string(),
        &GiveupOwnershipRequest::new(String::new(), named),
    )?;
    let outcomes: Vec<Ownership> = answer.outcomes();

    let mut entries = Vec::with_capacity(count);
    let mut changes = Vec::with_capacity(count);

    for (id, outcome) in ids.into_iter().zip(outcomes) {
        let uuid = id.to_string();

        match outcome {
            Ownership::Owner(_) => {
                changes.push((id, None));
                entries.push(uuid);
            }
            // What the Vault agreed to before this is already made, and the copy follows it.
            Ownership::Missing => {
                if let Err(error) = write_cached_owners(copy.as_ref(), &changes) {
                    return ErrorLayoutFailed::new(error.to_string()).into();
                }

                return ErrorOwnershipMissing { uuid }.into();
            }
            Ownership::HeldBy(owner) => {
                if let Err(error) = write_cached_owners(copy.as_ref(), &changes) {
                    return ErrorLayoutFailed::new(error.to_string()).into();
                }

                return ErrorOwnershipHeld { uuid, owner }.into();
            }
        }
    }

    if let Err(error) = write_cached_owners(copy.as_ref(), &changes) {
        return ErrorLayoutFailed::new(error.to_string()).into();
    }

    ResultLayoutGivenUp { entries }.into()
}

/// Result: the entries a run asked to let go of were named as nobody's.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultLayoutGivenUp {
    /// Each entry that was let go of, in the order the `Uuid`s were named.
    entries: Vec<String>,
}

#[renderer(buffer)]
pub fn render_result_layout_given_up(result: ResultLayoutGivenUp) {
    for uuid in &result.entries {
        r_println!(
            "{}",
            t!(
                "cmd_layout_giveup_ownership.result_given_up",
                uuid = Role::Identity.paint(uuid_head(uuid))
            )
            .trim()
        );
    }
}
