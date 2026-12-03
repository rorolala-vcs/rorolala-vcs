//! The `rola vcs-index read-remote` command: read one index object from the other end.
//!
//! It is [`read`](crate::vcs_index::cmd_vcs_index_read) asked of the other end of an exchange:
//! where that reads the index the run is inside, this reaches the Vault and reads what *its* index
//! holds. A Creator or a Message is printed as its text. A Variant is printed the way `ls-variants`
//! prints it, and a Version the way `ls-versions` prints it, its number traced on the Vault, since
//! the chain is there and not here.

use librorolala::protocol::ActionError;
use librorolala::vcs::{UNKNOWN_VERSION, VCSIndexObject};
use mingling::{
    Grouped, LazyRes, ShellContext, Suggest,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResCurrentRemoteVault, ResOffline, ResVCSIndex, ResWorkspace};
use rorolala_utils_cli_theme::trd;
use rust_i18n::t;

use crate::Next;
use crate::account::ResCurrentAccount;
use crate::complete::{
    IndexObject, index_hashes, index_keys, offer, positional, typing_flag, vault_names,
};
use crate::error::ErrorOffline;
use crate::exit_codes::EC_HELP;
use crate::format::ResFormat;
use crate::hash::looks_like_hash;
use crate::keys::account_named;
use librorolala::vcs::view::view_of;

use crate::vcs_index::cmd_vcs_index_read::{DEFAULT_FORMAT, ResultVcsIndexRead};
use crate::vcs_index::{ErrorVcsIndexArgument, ErrorVcsIndexNotFound, hash_of, read_remote};

#[help(buffer)]
pub fn help_vcs_index_read_remote(_: EntryVcsIndexReadRemote, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("vcs_index_read_remote.help"),
            "rola vcs-index"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndexReadRemote)]
pub fn desc_vcs_index_read_remote() -> Description {
    t!("vcs_index_read_remote.description").to_string().into()
}

/// Completes what `rola vcs-index read-remote` can be given next.
///
/// The hash is one the other end's index holds, and what is here to read is this index, which a sync
/// keeps to the same hashes. The Vault follows it and is offered where it belongs.
#[completion(EntryVcsIndexReadRemote)]
pub fn complete_vcs_index_read_remote(
    ctx: ShellContext,
    index: &mut LazyRes<ResVCSIndex>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
) -> Suggest {
    if typing_flag(&ctx) {
        return suggest!();
    }

    match positional(&ctx, "read-remote") {
        0 => offer(
            &ctx,
            index_hashes(index.get_ref().as_ref(), IndexObject::Any),
        ),
        _ => offer(&ctx, vault_names(remote.get_ref())),
    }
}

/// Reads one index object from the index at the other end
///
/// `HASH` names the object, as [`read`](crate::vcs_index::cmd_vcs_index_read) reads it. `VAULT`
/// names the Vault to reach, as `rola vcs-index sync-all` reads it: a name the Workspace has bound,
/// or an ip and a port, with none naming the one the Workspace reaches for by default. A Creator or
/// a Message is printed as its text; a Variant the way `ls-variants` prints it, and a Version the
/// way `ls-versions` prints it.
///
/// Nothing is changed: the Vault is asked and answers, and no object moves.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexHash`](crate::vcs_index::ErrorVcsIndexHash) when the hash does not read, [`ErrorVcsIndexNotFound`] when no
/// object is held under it, and, as
/// [`vcs-index ls-remote-variants`](crate::vcs_index::cmd_vcs_index_ls_remote_variants), whatever
/// the exchange reports.
#[command(node = "vcs-index.read-remote", entry = EntryVcsIndexReadRemote)]
pub fn vcs_index_read_remote(
    args: EntryVcsIndexReadRemote,
    format: &mut ResFormat,
    offline: &ResOffline,
) -> Next {
    // The object read is the other end's, so an offline run has none of it to read.
    if **offline {
        return ErrorOffline.into();
    }

    // Picking cannot fail: no positions are `None`-able but the list itself, which is empty.
    let words: Vec<String> = args.pick(arg![Vec<String>]).unwrap_or_default();
    let (vault, words) = with_vault(words);

    let Some(hash) = words.into_iter().next() else {
        return ErrorVcsIndexArgument {
            argument: "HASH".to_owned(),
        }
        .into();
    };

    format.default_template(DEFAULT_FORMAT);
    StateVcsIndexReadRemote { hash, vault }.into()
}

/// The hash and the Vault to reach, from the words a run gave.
///
/// A hash reads as one and a Vault does not, so the last word is the Vault when it is not a hash,
/// the same reading [`storage sync-hashes`](crate::storage::cmd_storage_sync_hashes) gives its
/// trailing Vault, so the two are named the same way. A head of a hash counts as a hash here, so a
/// Vault named in hex is the one name this cannot tell apart.
fn with_vault(mut words: Vec<String>) -> (Option<String>, Vec<String>) {
    let vault = words.last().filter(|word| !looks_like_hash(word)).cloned();

    if vault.is_some() {
        words.pop();
    }

    (vault, words)
}

/// The state a remote read starts in: the hash it names, and the Vault to reach.
#[derive(Grouped)]
pub struct StateVcsIndexReadRemote {
    /// The hash of the object to read.
    hash: String,
    /// The Vault to reach, or nothing when the Workspace's own choice is reached for.
    vault: Option<String>,
}

#[chain(routeify)]
pub fn handle_vcs_index_read_remote(
    state: StateVcsIndexReadRemote,
    workspace: &mut LazyRes<ResWorkspace>,
    index: &mut LazyRes<ResVCSIndex>,
    remote: &mut LazyRes<ResCurrentRemoteVault>,
    current: &mut LazyRes<ResCurrentAccount>,
    format: &mut ResFormat,
) -> Next {
    // The hash is resolved here, against the index this side holds, which a sync keeps to the
    // hashes the Vault has, so that what crosses is a whole hash whichever way it was written.
    // A whole hash needs no index and is taken as it is, which is how a run reaches an object the
    // index here does not hold yet.
    let key = match hash_of(&state.hash, || {
        index_keys(index.get_ref().as_ref(), IndexObject::Any)
    }) {
        Ok(key) => key,
        Err(error) => return error.into(),
    };
    let hash = key.hex();

    workspace.get_ref().check()?;

    // UNWRAP: `check` above is exactly what a run without a Workspace fails with, and this run did
    // not fail, so there is a Workspace here to hand on.
    let held = workspace.get_ref().as_ref().unwrap();

    let target = remote
        .get_ref()
        .vault_or_default(state.vault.unwrap_or_default())?;

    let name = current.get_ref().must_bind()?;
    let account = account_named(&name, Some(held), None)?;

    let remote_read = read_remote(held, &account, &target.to_string(), &hash);

    // The same answer the local read gives when nothing is stored under a hash: the read was
    // finished and had nothing to hand back.
    if matches!(&remote_read, Err(ActionError::MissingObject)) {
        return ErrorVcsIndexNotFound { hash }.into();
    }

    let object = remote_read?;

    // The number was traced on the Vault and carried in the Version; a Version that came back
    // without one never had a chain to trace.
    let number = match &object {
        VCSIndexObject::Version(version) if version.version_num() != UNKNOWN_VERSION => {
            Some(version.version_num())
        }
        _ => None,
    };

    let view = view_of(object, number);
    format.set(
        "object",
        vec![serde_json::to_value(&view).unwrap_or_default()],
    );

    ResultVcsIndexRead { object: view }.into()
}
