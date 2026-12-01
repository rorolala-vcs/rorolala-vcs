//! `sync-tree`: making the two stores hold the same trees, from their roots down.
//!
//! Where [`sync-all`](crate::sync_all) asks for every key either side holds, a tree is not a list of
//! keys: its root names the nodes of its directories, and each of those names the ones below it. So
//! this is told the roots, and the two ends walk them together: a node both sides hold under one key
//! is a subtree both already have, and only the nodes whose keys differ cross and are looked into.
//! What the trees then name, the description and every file's content, is carried afterwards.

use std::collections::BTreeSet;
use std::str::FromStr as _;

use rorolala_protocol::{Action, ActionContext, ActionError, Both, OnlyVault, OnlyWorkspace};
use rorolala_storage::{Key, StorageSet};
use rorolala_tree::{MAX_DEPTH, NodeEntry, TreeNode, TreeReader};
use rorolala_utils_lazyffi::lazyffi;
use serde::{Deserialize, Serialize};

use super::SyncDirection;
use super::sync_all::local_stores;
use super::sync_storage::{DEFAULT_WINDOW, Side, Unit, carry_blob, grant, split_ask, sync_units};

/// An Action that makes the two stores hold the same trees, from their roots down.
///
/// # Input
///
/// The roots, separated by whitespace, one a line as a listing prints them: each is the key of the
/// root node of a tree both stores are to hold. The ask for how much the sending side reads at once
/// lives in the request beside them, `c:<n>`, the same token [`sync-hashes`](crate::ActionSyncHashes)
/// reads. Both belong to the Workspace, so both cross to the Vault first, and both ends then hold the
/// same roots.
///
/// # Output
///
/// How many reads at once the Vault will serve, as decimal text: what the caller asked for, held to
/// what the Vault is set to serve.
pub struct ActionSyncTree;

/// The roots a tree sync is given, and the ask for how much is read at once.
///
/// # FFI
///
/// A `RolaDaemonSyncTreeRequest` the caller fills. `roots` and `ask` are borrowed for the call and
/// released by the caller; `roots` holds the root keys separated by whitespace, and an empty `ask`
/// leaves both ends on the default window.
#[lazyffi(export = RolaDaemonSyncTreeRequest, input)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncTreeRequest {
    /// The keys of the roots the trees are read from, separated by whitespace.
    pub roots: String,
    /// How much the sending side reads at once, `c:<n>`, or empty for the default.
    pub ask: String,
}

impl Action for ActionSyncTree {
    /// The tree sync is id 20, the next number after the actions that came before it.
    const ID: u16 = 20;

    /// A tree sync is the `sync-tree` API's first action.
    const API: &'static str = "sync-tree";

    type Input = SyncTreeRequest;
    type Output = String;

    /// Walks the roots with the Vault, then carries what the trees name.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::MissingValue`] if this side was handed neither a Workspace nor a Vault,
    /// and whatever the exchange fails with.
    async fn process(
        input: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        let local = local_stores(&ctx)?;

        // The roots and the ask are the caller's, so both cross to the Vault first: the two ends
        // walk the same trees only if they were told the same ones. `None` is the side that was
        // handed nothing, which is the side that reads.
        let request = input.into_inner();
        let to_vault = request
            .as_ref()
            .map(|request| request.roots.clone().into_bytes());
        let arrived = carry_blob(&mut ctx, Side::Vault, to_vault.clone()).await?;
        let roots = arrived
            .or(to_vault)
            .map_or_default(|bytes| String::from_utf8_lossy(&bytes).into_owned());

        let to_vault = request
            .as_ref()
            .map(|request| request.ask.clone().into_bytes());
        let arrived = carry_blob(&mut ctx, Side::Vault, to_vault.clone()).await?;
        let ask = arrived
            .or(to_vault)
            .map_or_default(|bytes| String::from_utf8_lossy(&bytes).into_owned());

        let (asked, _) = split_ask(&ask);
        let granted = grant(&mut ctx, asked).await?;
        let window = usize::try_from(granted).unwrap_or(DEFAULT_WINDOW);

        let roots: Vec<Key> = roots
            .split_whitespace()
            .filter_map(|token| Key::from_str(token).ok())
            .collect::<BTreeSet<Key>>()
            .into_iter()
            .collect();

        // Every root is walked by both ends, one node at a time: a key both sides hold is a subtree
        // both already have, so only what differs crosses.
        for root in &roots {
            sync_node(&mut ctx, &local, Some(*root), 0).await?;
        }

        // What the trees name is the second thing to move: the nodes say which contents the inside
        // is made of, and both ends read the same trees now, so they name the same units.
        let mut contents: BTreeSet<Key> = BTreeSet::new();
        for root in &roots {
            if let Ok(structure) = TreeReader::new(&local, *root).structure().await {
                contents.extend(structure.content_keys());
            }
        }

        let units: Vec<Unit> = contents.into_iter().map(Unit::whole).collect();
        let workspace = OnlyWorkspace::new(&ctx, || local.clone());
        let vault = OnlyVault::new(&ctx, || local.clone());

        sync_units(
            &mut ctx,
            workspace,
            vault,
            Both::new(units),
            window,
            SyncDirection::Both,
        )
        .await?;

        Ok(granted.to_string())
    }
}

/// Walks the tree at one position with the peer, sending the node this side holds and taking theirs.
///
/// The two ends send what they hold where this position is and read what the other holds, so a
/// position only one side has a node for is written by the side that had none. What both hold under
/// one key is skipped whole, and what differs is walked name by name.
async fn sync_node(
    ctx: &mut ActionContext<'_>,
    local: &StorageSet,
    mine: Option<Key>,
    depth: usize,
) -> Result<(), ActionError> {
    if depth > MAX_DEPTH {
        return Err(ActionError::Store(
            "a tree deeper than this build reads".to_owned(),
        ));
    }

    let mine_bytes = match mine {
        Some(key) => match local.read_tree(&key).await {
            Ok(bytes) => Some(bytes),
            // A root the caller named is not a node every side holds: the side without it is the
            // side that takes it from the other, not a side that failed.
            Err(rorolala_storage::Error::NotFound(_)) => None,
            Err(error) => return Err(store_failed(&error)),
        },
        None => None,
    };

    // A blob crosses one way at a time, so each direction is one call and the node a side holds is
    // what that side hands over. A side that holds nothing here still sends one byte saying so, and
    // the other writes what it was given under the key the node hashes to.
    let marker = marked(mine_bytes.clone());
    let to_vault = ctx.is_workspace().then(|| marker.clone());
    let from_workspace = carry_blob(ctx, Side::Vault, to_vault).await?;
    let to_workspace = ctx.is_vault().then_some(marker);
    let from_vault = carry_blob(ctx, Side::Workspace, to_workspace).await?;
    let peer_bytes = unmarked(&from_workspace.or(from_vault).unwrap_or_default())?;

    let mine = match mine_bytes {
        Some(bytes) => Some(decode(&bytes)?),
        None => None,
    };
    let peer = match peer_bytes {
        Some(bytes) => {
            let node = decode(&bytes)?;
            let key = node.key();

            // A node is content-addressed, so what arrived is the very node the other side named:
            // one this side already holds is not written again.
            if !local
                .holds_tree(&key)
                .await
                .map_err(|error| store_failed(&error))?
            {
                local
                    .write_tree(&bytes)
                    .await
                    .map_err(|error| store_failed(&error))?;
            }

            Some(node)
        }
        None => None,
    };

    let mut names: Vec<&str> = mine
        .iter()
        .flat_map(|node| node.entries().iter().map(NodeEntry::name))
        .chain(
            peer.iter()
                .flat_map(|node| node.entries().iter().map(NodeEntry::name)),
        )
        .collect();
    names.sort_unstable();
    names.dedup();

    for name in names {
        let mine_child = mine
            .as_ref()
            .and_then(|node| node.entry(name))
            .and_then(NodeEntry::node)
            .copied();
        let peer_child = peer
            .as_ref()
            .and_then(|node| node.entry(name))
            .and_then(NodeEntry::node)
            .copied();

        // One key names one node, so a directory both sides hold under it is a subtree both have.
        if mine_child == peer_child {
            continue;
        }

        Box::pin(sync_node(ctx, local, mine_child, depth + 1)).await?;
    }

    Ok(())
}

/// The node `bytes` hold.
fn decode(bytes: &[u8]) -> Result<TreeNode, ActionError> {
    TreeNode::decode(bytes).map_err(|error| ActionError::Store(error.to_string()))
}

/// What a store failure means to this action.
fn store_failed(error: &rorolala_storage::Error) -> ActionError {
    ActionError::Store(error.to_string())
}

/// A node as it crosses, with one byte in front saying whether there is one.
fn marked(node: Option<Vec<u8>>) -> Vec<u8> {
    node.map_or_else(
        || vec![0],
        |bytes| {
            let mut marked = Vec::with_capacity(bytes.len() + 1);
            marked.push(1);
            marked.extend_from_slice(&bytes);

            marked
        },
    )
}

/// The node a marked run of bytes holds, or none when it says the side held nothing.
fn unmarked(bytes: &[u8]) -> Result<Option<Vec<u8>>, ActionError> {
    match bytes.split_first() {
        Some((0, _)) => Ok(None),
        Some((1, node)) => Ok(Some(node.to_vec())),
        _ => Err(ActionError::Store(
            "what a tree sync sent is not a marked node".to_owned(),
        )),
    }
}

#[cfg(test)]
mod exchange_tests {
    use rorolala_auth::{Account, Member};
    use rorolala_protocol::{Action as _, ActionContext, OnlyWorkspace};
    use rorolala_storage::{RorolalaStorage, StorageSet, store_file};
    use rorolala_tree::{FileMode, TreeEntry, TreeNodes, TreeReader, TreeStructure};
    use rorolala_utils_location::Locate as _;
    use rorolala_vault::Vault;
    use rorolala_workspace::Workspace;

    use crate::test_support::{run, scratch, session};

    use super::{ActionSyncTree, SyncTreeRequest};

    /// A tree crosses one node at a time, and what its files hold crosses with it.
    #[test]
    fn a_tree_crosses_node_by_node_and_brings_its_content() {
        let dir = scratch("sync-tree");
        let workspace_root = dir.join("workspace");
        Workspace::create(&workspace_root).unwrap();
        let workspace = Workspace::locate(&workspace_root).unwrap();
        let vault_root = dir.join("vault");
        Vault::create(&vault_root).unwrap();
        let vault = Vault::locate(&vault_root).unwrap();

        let workspace_store = RorolalaStorage::create(dir.join("workspace-store"));
        let workspace_set = StorageSet::sole(workspace_store.clone());
        let vault_store = RorolalaStorage::create(dir.join("vault-store"));
        let vault_set = StorageSet::sole(vault_store);

        let file = dir.join("hero.psd");
        std::fs::write(&file, b"the hero").unwrap();
        let content = run(store_file(&workspace_store, &file)).unwrap();
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, content),
                TreeEntry::directory("sub"),
                TreeEntry::file("sub/b.psd", FileMode::Executable, content),
            ],
        )
        .unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();
        for (_, bytes) in nodes.encoded() {
            run(workspace_store.write_tree(&bytes)).unwrap();
        }
        let root = nodes.root();

        let (client, server) = session();
        let workspace_ctx = ActionContext::new_workspace_ctx(Account::default())
            .with_current_workspace(&workspace)
            .with_local_stores(&workspace_set)
            .with_channel(client);
        let vault_ctx = ActionContext::new_vault_ctx(Member::default())
            .with_current_vault(&vault)
            .with_local_stores(&vault_set)
            .with_channel(server);

        let request = SyncTreeRequest {
            roots: root.hex(),
            ask: String::new(),
        };
        let (here, there) = run(async {
            tokio::join!(
                ActionSyncTree::process(OnlyWorkspace::from(Some(request)), workspace_ctx),
                ActionSyncTree::process(OnlyWorkspace::<SyncTreeRequest>::from(None), vault_ctx),
            )
        });

        assert!(here.is_ok(), "{here:?}");
        assert!(there.is_ok(), "{there:?}");

        // Every node of the tree is on the Vault now, and so is the content they name.
        for (key, _) in nodes.encoded() {
            assert!(run(vault_set.holds_tree(&key)).unwrap(), "a node crossed");
        }
        assert!(
            run(vault_set.contains_keys(&[content])).unwrap().held(0),
            "the content the tree names crossed"
        );
        assert_eq!(
            run(TreeReader::new(&vault_set, root).structure()).unwrap(),
            structure
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
