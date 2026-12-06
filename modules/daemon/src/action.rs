// The actions themselves, one file each. Which files there are is written down by
// `build.rs`, in the `actions` module beside them, so adding an action is adding a file and
// nothing else.
//
// The path is spelled out because a module keeps its children in a directory named after
// itself: `action.rs`'s own is `src/action/`, while the action files live in `src/actions/`.
#[path = "actions/mod.rs"]
mod actions;
pub use actions::*;

use log::info;
use rorolala_protocol::{Action, ActionContext, OnlyWorkspace, Socket, VaultAddress};
use rorolala_storage::StorageSet;
use rorolala_utils_configure::Configure as _;
use rorolala_utils_progress::Progress;
use rorolala_workspace::Config as WorkspaceConfig;

// `Account`, `ActionError` and `Workspace` are named by the entry points generated below,
// which bring them into scope; what `proc_action` needs of its own is here.
use rorolala_auth::{PublicKey, SecureStream, SigningKey};

// A generated entry point names the action's own output type, and one action answers with an index
// object rather than with a string: it is brought into scope here for the same reason the three
// above are, since the generated code writes the type out and imports nothing of its own. The
// negotiated table is named the same way, by the entry point of the action that settles it.
use rorolala_vcs::VCSIndexObject;

use rorolala_protocol::Chosen;

use crate::wire;

/// Runs the action `A` on `input`, taken from `workspace`, as `account`, against what `target`
/// names.
///
/// The input is what the caller asked for, so it belongs to the Workspace side and is
/// wrapped as the [`OnlyWorkspace`] the action takes; `workspace` is the copy the work is
/// being taken from, handed on so that an action can reach it; the account is the one the
/// caller named, so the action runs as that identity rather than as whatever was found first;
/// and `target` is where the Vault is, a daemon a host and a port reach, or a session an
/// `ssh` carries, written as [`VaultAddress::parse`] reads it.
///
/// The session is established before the action runs. The account's private key proves
/// which identity the action runs as, and a public key beside it, if there is one, is
/// the identity the peer must prove in turn. An account without one accepts the peer as
/// whoever it proves itself to be, which is what lets a Workspace that knows only its own
/// key still be challenged by a Vault.
///
/// `progress` is attached to the context the action is run with, so what the action says
/// about itself while it runs reaches whoever started it: see [`ActionContext::with_progress`].
///
/// # Errors
///
/// Returns [`ActionError::Addr`] if `target` does not read as an address,
/// [`ActionError::Auth`] if a key cannot be read or the peer cannot be proven, and
/// [`ActionError`] once the action can be carried out but the exchange fails.
pub async fn proc_action<A>(
    workspace: &Workspace,
    account: &Account,
    target: String,
    input: A::Input,
    progress: Progress,
) -> Result<A::Output, ActionError>
where
    A: Action,
{
    exchange::<A>(workspace, account, target, input, None, progress, A::ID).await
}

/// Runs the action `A` under the id both ends settled on, rather than under `A::ID`.
///
/// [`proc_action`] names the action by the id of the build it was compiled into, which is what a
/// caller does when it has no better information. One that has asked the peer what it can run has
/// better information: the id it holds is the one this action answers to on *that* peer, which a
/// newer build may have moved while keeping the behavior the same.
///
/// # Errors
///
/// Returns what [`proc_action`] does, and [`ActionError::UnknownAction`] if the id names no action
/// on the far side.
pub async fn proc_action_by<A>(
    workspace: &Workspace,
    account: &Account,
    target: String,
    input: A::Input,
    progress: Progress,
    id: u16,
) -> Result<A::Output, ActionError>
where
    A: Action,
{
    exchange::<A>(workspace, account, target, input, None, progress, id).await
}

/// Runs the action `A`, with the stores this side works on handed in.
///
/// It is [`proc_action`] for a caller whose stores are not the ones a Workspace or a Vault would
/// name by itself: a `git-rola` project reads them from `rola.toml`, and hands them here.
///
/// # Errors
///
/// Returns what [`proc_action`] does.
pub async fn proc_action_with_stores<A>(
    workspace: &Workspace,
    account: &Account,
    target: String,
    input: A::Input,
    stores: &StorageSet,
    progress: Progress,
) -> Result<A::Output, ActionError>
where
    A: Action,
{
    exchange::<A>(
        workspace,
        account,
        target,
        input,
        Some(stores),
        progress,
        A::ID,
    )
    .await
}

/// Runs the action `A` on `input`, taken from `workspace`, as `account`, against what `target`
/// names.
///
/// The input is what the caller asked for, so it belongs to the Workspace side and is
/// wrapped as the [`OnlyWorkspace`] the action takes; `workspace` is the copy the work is
/// being taken from, handed on so that an action can reach it; the account is the one the
/// caller named, so the action runs as that identity rather than as whatever was found first;
/// and `target` is where the Vault is, a daemon a host and a port reach, or a session an
/// `ssh` carries, written as [`VaultAddress::parse`] reads it.
///
/// `stores` is what the caller works on, when it knows better than the Workspace: it is attached
/// to the context before the action runs, and a run that passes none has the stores worked out
/// from the Workspace or the Vault the action runs on.
///
/// `id` is the slot the action is asked for by, which is [`A::ID`] unless the caller has settled
/// it with the peer first, see [`proc_action_by`].
///
/// # Errors
///
/// Returns [`ActionError::Addr`] if `target` does not read as an address,
/// [`ActionError::Auth`] if a key cannot be read or the peer cannot be proven, and
/// [`ActionError`] once the action can be carried out but the exchange fails.
async fn exchange<A>(
    workspace: &Workspace,
    account: &Account,
    target: String,
    input: A::Input,
    stores: Option<&StorageSet>,
    progress: Progress,
    id: u16,
) -> Result<A::Output, ActionError>
where
    A: Action,
{
    // Read before anything else: a target that cannot be an address is the caller's to fix,
    // and says so here rather than at the first write. An address written without a port
    // means the one a Vault listens on by default, and its host may be a name, which is left
    // to the connection to resolve.
    let address = VaultAddress::parse(&target).map_err(ActionError::Addr)?;

    info!(target: "rola::network", "action {} to {}", A::ID, target);

    let identity = account.get_key()?;
    let expected = account.peer_key()?;

    // What reaches the address is the transport's to know: a daemon is a connection to make and
    // a Vault behind SSH is a program to start. What comes back is the stream either of them
    // leaves behind, and, for a program, the watch that says what it ended with.
    let crate::transport::Dialed { socket, exit } = crate::transport::dial(&address)
        .await
        .map_err(|error| ActionError::Transport(error.to_string()))?;

    let session = Session::<A> {
        workspace,
        account,
        address: &address,
        identity: &identity,
        expected: &expected,
        socket,
        input,
        stores,
        progress,
        id,
    };

    match session.run().await {
        Ok(output) => {
            info!(target: "rola::network", "action {} to {} finished", A::ID, target);

            Ok(output)
        }
        // Why a session ended is not always in what the exchange saw: the far side closing its
        // stream is all this side can see, so the program that carried it is asked what it ended
        // with, and what it says is what a caller is told.
        Err(error) => Err(crate::transport::explain(error, exit.as_ref()).await),
    }
}

/// One action's session, from the stream it runs over to the value it produces.
///
/// It is a value rather than a list of arguments because a session is what these are: the work
/// the action is taken from, the identity it acts as, where the connection goes, and the stream
/// it goes over. Nothing in it outlives the session, so it is made, run, and gone.
struct Session<'a, A>
where
    A: Action,
{
    /// The copy of the work the action is taken from.
    workspace: &'a Workspace,
    /// The identity the action runs as.
    account: &'a Account,
    /// Where the session goes, which is what it names the Vault as.
    address: &'a VaultAddress,
    /// The key that proves the identity, already read.
    identity: &'a SigningKey,
    /// The key the peer must prove, where the account names one.
    expected: &'a Option<PublicKey>,
    /// The stream the exchange runs over.
    socket: Box<dyn Socket>,
    /// What the caller asked for.
    input: A::Input,
    /// The stores the caller works on, when it knows them itself.
    stores: Option<&'a StorageSet>,
    /// What the action says about itself while it runs.
    progress: Progress,
    /// The slot the action is asked for by, which is `A::ID` unless the caller settled it first.
    id: u16,
}

impl<A> Session<'_, A>
where
    A: Action,
{
    /// Runs the session: proves both ends, names the action, and leaves the action to run.
    ///
    /// The account's private key proves which identity the action runs as, and a public key
    /// beside it, if there is one, is the identity the peer must prove in turn. An account
    /// without one accepts the peer as whoever it proves itself to be, which is what lets a
    /// Workspace that knows only its own key still be challenged by a Vault.
    async fn run(self) -> Result<A::Output, ActionError> {
        let Self {
            workspace,
            account,
            address,
            identity,
            expected,
            socket,
            input,
            stores,
            progress,
            id,
        } = self;

        // Prove who the action runs as, and hold the peer to an identity where the account says
        // which one that must be.
        let mut channel = match expected {
            Some(expected) => SecureStream::connect(socket, identity, expected).await?,
            None => SecureStream::connect_unpinned(socket, identity).await?,
        };

        // Name the action, the account we act as, and the Vault under the daemon we are reaching
        // for, and wait for the peer to say it read the same request. An id the peer does not
        // answer for never starts an action. The sub-vault is written as it was parsed rather than
        // as it was typed, so `rola://host:port/` and `rola://host:port` reach the same Vault,
        // and an SSH session names no sub-vault at all.
        wire::write_request(
            &mut channel,
            &wire::Request {
                id,
                account: account.name(),
                sub: address.sub().to_string(),
            },
        )
        .await?;

        if wire::read_confirmation(&mut channel).await? != wire::confirmation(id) {
            return Err(ActionError::UnknownAction(id));
        }

        let input = OnlyWorkspace::from(Some(input));
        let mut ctx = ActionContext::new_workspace_ctx(account.clone())
            .with_current_workspace(workspace)
            .with_channel(channel)
            .with_progress(progress);

        if let Some(stores) = stores {
            ctx = ctx.with_local_stores(stores);
        }

        // What the Workspace works from is read here rather than handed in: the copy the work is
        // being taken from is the one that says it. A Workspace whose configuration will not read
        // hands the action nothing instead of stopping it, since an action that needs a
        // configuration reads it for itself and says so.
        let workspace_config = WorkspaceConfig::read_from(&workspace.config_path()).ok();

        if let Some(workspace_config) = &workspace_config {
            ctx = ctx.with_current_workspace_config(workspace_config);
        }

        A::process(input, ctx).await
    }
}

// The entry points for every action under `src/actions`, and the registry they are
// reached through, both generated by `build.rs` from the `impl Action` blocks themselves.
include!("action_func.rs");
include!("registry.rs");

/// Runs [`ActionSyncHashes`], with the stores this side works on handed in.
///
/// It is the entry `git-rola` uses: a project's stores are read from `rola.toml` rather than
/// worked out from the borrowed Workspace the action runs on.
///
/// # Errors
///
/// Returns what [`action_sync_hashes_async`] does.
pub async fn action_sync_hashes_with_stores_async(
    workspace: &Workspace,
    account: &Account,
    target: String,
    input: String,
    stores: &StorageSet,
    progress: Progress,
) -> Result<String, ActionError> {
    let request = SyncHashesRequest { units: input };

    proc_action_with_stores::<ActionSyncHashes>(
        workspace, account, target, request, stores, progress,
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ed25519_dalek::SigningKey as Ed25519SigningKey;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;
    use ed25519_dalek::pkcs8::{EncodePrivateKey as _, EncodePublicKey as _};
    use rorolala_auth::{
        Account, KeyAlgorithm, KeyLocateRule, SecureStream, SigningKey, find_account,
    };
    use rorolala_protocol::{Action as _, ActionContext, ActionError, Socket};
    use rorolala_utils_progress::Progress;
    use rorolala_workspace::Workspace;
    use tokio::net::TcpListener;

    use super::{
        ActionHandshake, BringRemoteIndexRequest, FetchIgnoreRulesRequest, FetchLayoutRequest,
        GiveupOwnershipRequest, ListRemoteIndexRequest, ListRemoteRequest, ReadRemoteIndexRequest,
        RemoveRemotePathRequest, RequestOwnershipRequest, SyncAllRequest, SyncHashesRequest,
        SyncIndexAllRequest, action_bring_remote_index, action_create_remote_entry,
        action_fetch_ignore_rules, action_fetch_layout, action_giveup_ownership, action_handshake,
        action_list_remote, action_list_remote_index, action_move_remote_path,
        action_read_remote_index, action_remove_remote_path, action_request_ownership,
        action_set_remote_version, action_sync_all, action_sync_hashes, action_sync_index_all,
        action_write_remote_entries, build_action_registry, do_action_with, proc_action,
    };
    use crate::wire;

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-daemon-action-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// An identity from a fixed seed, so a test names the same key twice.
    fn signing(seed: u8) -> SigningKey {
        SigningKey::from_bytes(KeyAlgorithm::Ed25519, [seed; 32]).unwrap()
    }

    /// Writes the private key of `identity` as the account `name`, where a search finds it.
    fn enroll(keys: &Path, name: &str, identity: &Ed25519SigningKey) {
        let pem = identity.to_pkcs8_pem(LineEnding::LF).unwrap();
        fs::write(keys.join(format!("{name}.pem")), pem.as_str()).unwrap();
    }

    /// Writes the public key of `identity` as the member `name`, where a search finds it.
    fn publish(keys: &Path, name: &str, identity: &Ed25519SigningKey) {
        let pem = identity
            .verifying_key()
            .to_public_key_pem(LineEnding::LF)
            .unwrap();
        fs::write(keys.join(format!("{name}.pub")), pem).unwrap();
    }

    /// A rule that looks only at the caller's own keys, so a test sees only what it made.
    fn local_only() -> KeyLocateRule {
        KeyLocateRule {
            find_global: false,
            find_local: true,
            find_user: false,
            find_env: false,
        }
    }

    /// An id no action claims is refused rather than mistaken for a position.
    ///
    /// Ids name actions: they are the one thing a caller outside Rust holds onto, so a
    /// list that skipped some would still reach the ones it has, and an id that names
    /// nothing is an error. `u16::MAX` is the id no action is ever given.
    #[tokio::test]
    async fn an_id_no_action_names_is_an_error() {
        let registry = build_action_registry();
        let ctx = ActionContext::new_workspace_ctx(Account::default());

        let error = do_action_with(&registry, u16::MAX, ctx)
            .await
            .expect_err("an id no action names is refused");

        assert!(matches!(error, ActionError::UnknownAction(id) if id == u16::MAX));
    }

    /// A target that would not read as an address is refused before a key is read.
    #[tokio::test]
    async fn a_target_that_is_not_an_address_is_refused() {
        // The account holds no key, so if the address were checked later this would fail
        // with an auth error instead of the address one.
        let error = proc_action::<ActionHandshake>(
            &Workspace::default(),
            &Account::default(),
            "rola://".to_string(),
            "world".to_string(),
            Progress::silent(),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, ActionError::Addr(_)));
    }

    /// An account whose private key cannot be read fails before anything is sent.
    #[tokio::test]
    async fn an_account_whose_key_cannot_be_read_is_refused() {
        // `Account::default()` names a key file that is not there, and the address is one
        // that would parse, so reading the key is what fails.
        let error = proc_action::<ActionHandshake>(
            &Workspace::default(),
            &Account::default(),
            "127.0.0.1:1".to_string(),
            "world".to_string(),
            Progress::silent(),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, ActionError::Auth(_)));
    }

    /// An account whose peer key cannot be read fails before anything is sent.
    #[tokio::test]
    async fn an_account_whose_peer_key_cannot_be_read_is_refused() {
        let keys = scratch("peer-key");
        let client = Ed25519SigningKey::from_bytes(&[2; 32]);
        // A public key beside the private one names a peer, so the account holds its
        // peer to it, until the file is gone.
        enroll(&keys, "client", &client);
        publish(&keys, "client", &Ed25519SigningKey::from_bytes(&[3; 32]));

        let account = find_account("client", std::slice::from_ref(&keys), &local_only()).unwrap();
        fs::remove_file(keys.join("client.pub")).unwrap();

        let error = proc_action::<ActionHandshake>(
            &Workspace::default(),
            &account,
            "127.0.0.1:1".to_string(),
            "world".to_string(),
            Progress::silent(),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, ActionError::Auth(_)));
    }

    /// A peer that confirms some other action never starts the one that was asked for.
    #[tokio::test]
    async fn a_confirmation_that_does_not_match_the_action_is_refused() {
        let keys = scratch("mismatch");
        let client = Ed25519SigningKey::from_bytes(&[4; 32]);
        enroll(&keys, "client", &client);

        let server = signing(5);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();

        // A peer that reads the request and answers with the confirmation of another
        // action, which is what a caller must not take for a go-ahead.
        let serving = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let socket: Box<dyn Socket> = Box::new(stream);
            let mut channel = SecureStream::accept(socket, &server).await.unwrap();
            let request = wire::read_request(&mut channel).await.unwrap();
            wire::write_confirmation(&mut channel, request.id + 1)
                .await
                .unwrap();
        });

        let account = find_account("client", std::slice::from_ref(&keys), &local_only()).unwrap();

        let error = proc_action::<ActionHandshake>(
            &Workspace::default(),
            &account,
            address.to_string(),
            "world".to_string(),
            Progress::silent(),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, ActionError::UnknownAction(id) if id == ActionHandshake::ID));
        serving.await.unwrap();
    }

    /// Every entry point that reads from a Vault refuses a target that is not an address.
    ///
    /// The address is read before a key or a connection, so a malformed one is answered the
    /// same way whichever action was asked for, and nothing else is touched.
    #[test]
    fn read_entry_points_refuse_a_target_that_is_not_an_address() {
        let workspace = Workspace::default();
        let account = Account::default();
        let target = "rola://".to_owned();

        refused(action_handshake(
            &workspace,
            &account,
            target.clone(),
            "world".to_owned(),
        ));
        refused(action_sync_index_all(
            &workspace,
            &account,
            target.clone(),
            &SyncIndexAllRequest::default(),
        ));
        refused(action_list_remote(
            &workspace,
            &account,
            target.clone(),
            &ListRemoteRequest::default(),
        ));
        refused(action_sync_hashes(
            &workspace,
            &account,
            target.clone(),
            &SyncHashesRequest::default(),
        ));
        refused(action_list_remote_index(
            &workspace,
            &account,
            target.clone(),
            &ListRemoteIndexRequest::default(),
        ));
        refused(action_read_remote_index(
            &workspace,
            &account,
            target.clone(),
            &ReadRemoteIndexRequest::default(),
        ));
        refused(action_fetch_layout(
            &workspace,
            &account,
            target.clone(),
            &FetchLayoutRequest::default(),
        ));
        refused(action_fetch_ignore_rules(
            &workspace,
            &account,
            target,
            &FetchIgnoreRulesRequest::default(),
        ));
    }

    /// Every entry point that writes to a Vault refuses a target that is not an address.
    #[test]
    fn write_entry_points_refuse_a_target_that_is_not_an_address() {
        let workspace = Workspace::default();
        let account = Account::default();
        let target = "rola://".to_owned();

        refused(action_sync_all(
            &workspace,
            &account,
            target.clone(),
            &SyncAllRequest::default(),
        ));
        refused(action_request_ownership(
            &workspace,
            &account,
            target.clone(),
            &RequestOwnershipRequest::default(),
        ));
        refused(action_giveup_ownership(
            &workspace,
            &account,
            target.clone(),
            &GiveupOwnershipRequest::default(),
        ));
        refused(action_move_remote_path(
            &workspace,
            &account,
            target.clone(),
            String::new(),
            String::new(),
        ));
        refused(action_create_remote_entry(
            &workspace,
            &account,
            target.clone(),
            String::new(),
            String::new(),
            String::new(),
        ));
        refused(action_set_remote_version(
            &workspace,
            &account,
            target.clone(),
            String::new(),
            String::new(),
        ));
        refused(action_write_remote_entries(
            &workspace,
            &account,
            target.clone(),
            &[],
            &[],
        ));
        refused(action_bring_remote_index(
            &workspace,
            &account,
            target.clone(),
            &BringRemoteIndexRequest::default(),
        ));
        refused(action_remove_remote_path(
            &workspace,
            &account,
            target,
            &RemoveRemotePathRequest::default(),
        ));
    }

    /// Asserts that an entry point answered a malformed address rather than anything else.
    fn refused<T>(result: Result<T, ActionError>) {
        let Err(error) = result else {
            panic!("an entry point given no address must not run");
        };

        assert!(matches!(error, ActionError::Addr(_)));
    }
}
