//! `remote-presence`: which of the target keys the store on the other end holds.
//!
//! The checking half of a bring, where [`sync_hashes`](crate::sync_hashes) is the carrying half: a
//! Workspace names the keys it is missing, the Vault answers one byte per key saying whether it
//! holds it, and nothing else crosses. It answers about a small set of keys rather than listing the
//! whole store, which is what lets a fetch ask only about what it needs and pass over the Vaults
//! that hold none of it.
//!
//! The action is internal to the daemon's own exchanges: it carries no C ABI entry point and no C
//! request structure, since no caller outside the daemon asks for presence directly.

use std::str::FromStr as _;

use rorolala_protocol::{Action, ActionContext, ActionError, OnlyVault, OnlyWorkspace};
use rorolala_storage::{Key, Presence};

use super::sync_all::local_stores;

/// An Action that answers which of the named keys the store on the other end holds.
///
/// # Input
///
/// The target keys, one per entry, as the hex a listing prints. They belong to the Workspace and
/// cross to the Vault, which is the side with a store of its own to answer about.
///
/// # Output
///
/// One byte per target key, in the order the keys were given: `1` where the Vault holds it and `0`
/// where it does not. A word that names no key is answered with `0` rather than dropped, so a
/// position here and a target there always name the same key.
pub struct ActionRemotePresence;

impl Action for ActionRemotePresence {
    /// The presence check is id 22: the first action after the published set.
    const ID: u16 = 22;

    /// A presence answer is the `remote-presence` API's first action.
    const API: &'static str = "remote-presence";

    /// The action is reached by other daemon exchanges and Rust callers, not through the C ABI.
    const EXPORT: bool = false;

    type Input = Vec<String>;
    type Output = Vec<u8>;

    /// Asks the other end which target keys its store holds, and answers with the bitmap it sent.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::MissingValue`] if this side was handed neither a Workspace nor a
    /// Vault, [`ActionError::Store`] if the other end's store would not answer, and whatever the
    /// exchange fails with.
    async fn process(
        keys: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        // The targets belong to the Workspace, so they cross to the Vault first, which is the side
        // with a store of its own to answer about.
        let wanted = ctx.transfer(keys).await?;
        let targets = wanted.into_inner().unwrap_or_default();

        // A word that names no key is one the Vault cannot hold, and it keeps its place in the
        // answer as missing rather than shortening the bitmap the caller reads by position.
        let parsed: Vec<Option<Key>> = targets
            .iter()
            .map(|word| Key::from_str(word.trim()).ok())
            .collect();

        let held = if ctx.is_vault() {
            let present: Vec<Key> = parsed.iter().flatten().copied().collect();
            let local = local_stores(&ctx)?;
            let presence = local
                .contains_keys(&present)
                .await
                .map_err(|error| ActionError::Store(error.to_string()))?;
            let mut flags = Presence::all_missing(parsed.len());
            let mut at = 0;
            for (index, key) in parsed.iter().enumerate() {
                if key.is_some() {
                    flags.set_held(index, presence.held(at));
                    at += 1;
                }
            }

            Some(Vec::from(flags))
        } else {
            None
        };

        // What the Vault holds crosses back, and the Workspace is where the answer is read: the
        // same call reads both ways, so the side that sent it keeps its own.
        let answer: OnlyVault<Vec<u8>> = OnlyVault::from(held);
        let bytes = ctx.sync(answer).await?.into_inner();

        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use rorolala_auth::Account;
    use rorolala_protocol::{Action as _, ActionContext, OnlyWorkspace};

    use super::ActionRemotePresence;

    /// A presence query with no channel is refused rather than answered from an empty side.
    #[tokio::test]
    async fn a_presence_query_with_no_channel_is_refused() {
        let ctx = ActionContext::new_workspace_ctx(Account::default());
        let input = OnlyWorkspace::from(Some(vec!["not a key".to_owned()]));

        assert!(ActionRemotePresence::process(input, ctx).await.is_err());
    }
}

#[cfg(test)]
mod exchange_tests {
    use rorolala_auth::{Account, Member};
    use rorolala_protocol::{Action as _, ActionContext, OnlyWorkspace};
    use rorolala_storage::{Key, RorolalaStorage, StorageSet};

    use crate::test_support::{run, scratch, session};

    use super::ActionRemotePresence;

    /// The answer is one byte per target key, in the order asked, and nothing about the keys the
    /// caller did not name: a key the store holds outside the target list never widens the bitmap.
    #[test]
    fn the_answer_is_a_bitmap_for_the_target_keys_only() {
        let dir = scratch("remote-presence");
        let store = RorolalaStorage::create(dir.join("store"));
        let set = StorageSet::sole(store.clone());

        let one = run(store.write_object(b"one", rorolala_storage::Codec::Raw)).unwrap();
        let two = run(store.write_object(b"two", rorolala_storage::Codec::Raw)).unwrap();
        let three = run(store.write_object(b"three", rorolala_storage::Codec::Raw)).unwrap();
        let absent = Key::new([9; 32]);

        let targets = vec![
            one.hex(),
            absent.hex(),
            three.hex(),
            "not a key".to_owned(),
            two.hex(),
        ];
        let (client, server) = session();
        let workspace_ctx =
            ActionContext::new_workspace_ctx(Account::default()).with_channel(client);
        let vault_ctx = ActionContext::new_vault_ctx(Member::default())
            .with_local_stores(&set)
            .with_channel(server);

        let (here, there) = run(async {
            tokio::join!(
                ActionRemotePresence::process(OnlyWorkspace::from(Some(targets)), workspace_ctx),
                ActionRemotePresence::process(OnlyWorkspace::<Vec<String>>::from(None), vault_ctx),
            )
        });

        let here = here.unwrap();
        let there = there.unwrap();

        assert_eq!(here, vec![1, 0, 1, 0, 1]);
        assert_eq!(there, here);

        let _ = std::fs::remove_dir_all(dir);
    }
}
