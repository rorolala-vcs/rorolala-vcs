//! The `rola vcs-index sync-all` command: make the Workspace's index and the Vault's hold the same.
//!
//! It is [`vault handshake`](crate::vault::cmd_vault_handshake)'s reach, a Vault the Workspace has
//! bound, or an address, with the indexes at both ends being what is spoken about: each side says
//! what it holds, and what only one of them holds crosses, so one run leaves both holding every
//! index object either had. Because that is a change to both indexes, it is asked for first.

// `#[chain]` copies the attributes of the function it is given onto the struct it generates,
// so a lint allowed on the handler below is reported as defined twice. The allow lives here,
// where it covers the one signature that needs it.
//
// The handler's parameters are the resources the framework injects, so how many of them there are
// is what the command needs of the run rather than a signature this program shaped.
#![allow(clippy::trivially_copy_pass_by_ref, clippy::too_many_arguments)]

use librorolala::daemon::{SyncDirection, SyncIndexAllRequest, action_sync_index_all_async};
use librorolala::protocol::ActionError;
use mingling::{
    Grouped, LazyRes, ShellContext, Suggest,
    confirm::YesConfirm,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::{ResConfirm, ResExitCode},
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResOffline, ResProgressSetting, ResWorkspace};
use rorolala_utils_cli_theme::{help_line, trd};
use rust_i18n::t;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{strip_written, typing_flag};
use crate::error::{ErrorOffline, ErrorSyncDirection};
use crate::exit_codes::{EC_CANCELLED, EC_HELP};
use crate::keys::account_named;
use crate::progress::Reporting;
use crate::rebuild::ResRebuildInverseIndex;
use crate::vcs_index::rebuild_inverse_index_here;

#[help(buffer)]
pub fn help_vcs_index_sync_all(_: EntryVcsIndexSyncAll, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("vcs_index_sync_all.help"),
            "rola vcs-index"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndexSyncAll)]
pub fn desc_vcs_index_sync_all() -> Description {
    t!("vcs_index_sync_all.cmd_vcs_index_sync_all_description")
        .to_string()
        .into()
}

/// Send only what this Workspace's index holds.
const ARG_UP_ONLY: PickerArg<'static, Flag> = arg![up_only: Flag];

/// Bring only what the Vault's index holds.
const ARG_DOWN_ONLY: PickerArg<'static, Flag> = arg![down_only: Flag];

/// Makes the indexes at both ends hold the same objects.
///
/// `VAULT` names the Vault to reach, as [`vault handshake`](crate::vault::cmd_vault_handshake) reads
/// it: a name the Workspace has bound, or an ip and a port, with none naming the one the Workspace
/// reaches for by default. The exchange runs as the account the work acts as, the same one every
/// other command acts as.
///
/// What crosses is what only one end holds, in whichever direction that is: a full sync is not an
/// upload or a download, and one run leaves each index holding every object either of them had.
/// `--up-only` keeps the run to what the Workspace's index holds, and `--down-only` to what the
/// Vault's holds; naming neither syncs both ways, and naming both is refused.
///
/// The run changes both indexes, so it asks before it starts, and a run that is told no does nothing
/// and says so. `--confirm` answers that question in advance, which is what a run without a person
/// at the terminal should pass.
///
/// The run says what it is doing while it does it, down the channel `progress` names the end of:
/// each index is a bar that fills as its keys cross, and the key being carried is named beside it.
///
/// # Errors
///
/// Every way this can fail is one the part that knows reports for itself, and `routeify` carries it
/// out: the run is not where the exchange is spoken from ([`ErrorShouldInWorkspace`]), the Workspace
/// has no Vault to hand it ([`ErrorRemoteVault`]), the run acts as no account or as one no scope
/// holds ([`ErrorNoAccount`], [`ErrorAccountUnknown`]), or the exchange itself failed
/// ([`ActionError`]).
///
/// [`ErrorNoAccount`]: crate::account::ErrorNoAccount
/// [`ErrorAccountUnknown`]: crate::keys::ErrorAccountUnknown
/// [`ErrorShouldInWorkspace`]: crate::error::ErrorShouldInWorkspace
/// [`ErrorRemoteVault`]: crate::error::ErrorRemoteVault
/// [`ActionError`]: librorolala::protocol::ActionError
// `ResConfirm` is a value small enough to copy, but it is the resource the protocol's injection
// hands in and not something this command owns: taking a copy would read a state of its own, so it
// is taken by reference, which is what the injection gives it. `ResProgressSetting` is read from
// where it is handed in for the same reason, and taking a copy of it here would be no more the
// answer the run gave.
#[command(node = "vcs-index.sync-all")]
pub fn vcs_index_sync_all(args: EntryVcsIndexSyncAll) -> Next {
    // UNWRAP: Picking cannot fail: a flag is a flag and a positional that is absent is `None`, and
    // naming none is what lets the Workspace's own choice be the one that is reached for.
    let (up_only, down_only, named, unmatched): (Flag, Flag, Option<String>, _) = args
        .pick(ARG_UP_ONLY)
        .pick(ARG_DOWN_ONLY)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .unwrap();

    if let Some(next) = crate::unmatched::refused(&unmatched, "vcs-index sync-all") {
        return next;
    }

    let up = matches!(up_only, Flag::Active);
    let down = matches!(down_only, Flag::Active);

    if up && down {
        return ErrorSyncDirection.into();
    }

    let direction = match (up, down) {
        (true, _) => SyncDirection::Up,
        (_, true) => SyncDirection::Down,
        _ => SyncDirection::Both,
    };

    StateVcsIndexSyncAll {
        vault: named,
        direction,
    }
    .into()
}

/// The state of making the two indexes hold the same objects.
///
/// Which Vault is reached and which way objects may cross is the whole of what is said: naming no
/// Vault reaches for the one the Workspace reaches for by default, and naming no direction syncs
/// both ways.
#[derive(Grouped)]
pub struct StateVcsIndexSyncAll {
    /// The Vault to reach, or nothing when the Workspace's own choice is reached for.
    vault: Option<String>,
    /// Which halves may cross.
    direction: SyncDirection,
}

#[chain(routeify)]
pub fn handle_vcs_index_sync_all(
    state: StateVcsIndexSyncAll,
    workspace: &mut LazyRes<ResWorkspace>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    current: &mut LazyRes<ResCurrentAccount>,
    confirm: &ResConfirm,
    progress: &ResProgressSetting,
    rebuild: &ResRebuildInverseIndex,
    offline: &ResOffline,
) -> Next {
    // The two indexes are made to agree by speaking to the Vault, which is the whole of this
    // command and the one thing an offline run may not do.
    if **offline {
        return ErrorOffline.into();
    }

    // Everything below works through the Workspace, so it is asked once, here, and taken for granted
    // after: `?` is `routeify`'s, and a run that is inside no Workspace leaves through it. `held` is
    // the copy the exchange is spoken from, and the same one the action is handed.
    workspace.get_ref().check()?;

    // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run did
    // not fail, so there is a Workspace here to hand on.
    let held = workspace.get_ref().as_ref().unwrap();

    // `?` here is `routeify`'s: a run with nothing to reach for leaves through it.
    let target = remote
        .get_ref()
        .vault_or_default(state.vault.unwrap_or_default())?;

    let name = current.get_ref().must_bind()?;
    let account = account_named(&name, Some(held), None)?;

    // Both indexes are changed by this, so it is asked for rather than assumed. A one-way run
    // changes one of them, and the question says which. A run that is told no has nothing to report
    // and nothing to undo, and says so where nothing was done.
    let question = match state.direction {
        SyncDirection::Up => t!("vcs_index_sync_all.confirm_up"),
        SyncDirection::Down => t!("vcs_index_sync_all.confirm_down"),
        SyncDirection::Both => t!("vcs_index_sync_all.confirm"),
    };

    if !confirm.ask::<YesConfirm>(&question) {
        return ResultVcsIndexSyncDeclined.into();
    }

    // What to sync is not named here: a full sync is everything either end holds, and the two ends
    // work that out between them. What the input carries is the direction, and the action hands it
    // to the Vault before the two lists cross.
    //
    // The exchange is asynchronous and a command is not, so the two meet here: a runtime of this
    // run's own is what waits for it, and the run's progress is said to a reader on a thread of its
    // own, so that watching the exchange never slows it down. The reader is ended before anything
    // else is said, so the lines it left on the terminal are gone by the time there are results to
    // read.
    let reporting = Reporting::start(*progress);
    let runtime = tokio::runtime::Runtime::new().map_err(|error| ActionError::Io(error.into()))?;
    let outcome = runtime.block_on(action_sync_index_all_async(
        held,
        &account,
        target.to_string(),
        SyncIndexAllRequest {
            direction: state.direction,
        },
        reporting.progress(),
    ));
    reporting.finish();
    outcome?;

    // The sync brought the index objects the other end had, so the records describe an index that
    // is now short of them. A run that asked for them kept in step rebuilds them here, over the
    // Workspace's index, which is the one that grew.
    if **rebuild && let Err(error) = rebuild_inverse_index_here() {
        return error.into();
    }

    ResultVcsIndexSynced {
        direction: state.direction,
    }
    .into()
}

/// Completes what `rola vcs-index sync-all` can be given next.
///
/// The Vault is reached the way [`vault handshake`](crate::vault::cmd_vault_handshake) reaches it,
/// so what can be offered is the same: the names the Workspace has bound.
#[completion(EntryVcsIndexSyncAll)]
pub fn complete_vcs_index_sync_all(
    ctx: ShellContext,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_UP_ONLY: t!("vcs_index_sync_all.complete.up_only"),
                ARG_DOWN_ONLY: t!("vcs_index_sync_all.complete.down_only"),
            },
        );
    }

    let Ok(names) = remote.get_ref().names() else {
        return suggest!();
    };

    let mut names: Vec<String> = names.into_iter().map(str::to_string).collect();
    names.sort();
    names.retain(|name| name.starts_with(&ctx.current_word));

    suggest! { names }
}

/// Result: the indexes were made to hold the same objects, or one side of them was brought level.
#[derive(Grouped)]
pub struct ResultVcsIndexSynced {
    /// Which halves the run carried.
    direction: SyncDirection,
}

#[renderer(buffer)]
pub fn render_result_vcs_index_synced(result: ResultVcsIndexSynced) {
    let said = match result.direction {
        SyncDirection::Up => t!("vcs_index_sync_all.result_synced_up"),
        SyncDirection::Down => t!("vcs_index_sync_all.result_synced_down"),
        SyncDirection::Both => t!("vcs_index_sync_all.result_synced"),
    };

    r_println!("{}", said.trim());
}

/// Result: the run was asked to confirm itself and was not confirmed.
#[derive(Grouped)]
pub struct ResultVcsIndexSyncDeclined;

#[renderer(buffer)]
pub fn render_result_vcs_index_sync_declined(_: ResultVcsIndexSyncDeclined, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        help_line!(t!("vcs_index_sync_all.result_declined").trim())
    );
    ec.exit_code = EC_CANCELLED;
}
