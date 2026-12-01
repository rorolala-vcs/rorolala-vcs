use rorolala_protocol::{
    Action, ActionContext, ActionError, Chosen, OnlyWorkspace, Supported, select,
};

use crate::APIS;

/// The first action two ends run: what each of them can run, and what both settle on.
///
/// Every other action is chosen before it is asked for, and this is what the choice is made
/// from. Each side answers with the table its own build was laid out by, the Workspace's goes
/// to the Vault and the Vault's comes back, and [`select`] is run over the same pair on both
/// sides, so the two agree on the answer without a second exchange to agree on the first.
///
/// It is an action like any other rather than a step of the session's own: a build that does
/// not know it is a build from before there was a choice to make, and one that does knows it by
/// the id this declares, which has never moved.
pub struct ActionCapabilities;

impl Action for ActionCapabilities {
    /// The first id after the actions this build was already serving, so adding it moved none of
    /// them.
    const ID: u16 = 21;

    /// The negotiation is an API of its own, not a version of anything.
    const API: &'static str = "capabilities";

    type Input = ();
    type Output = Chosen;

    async fn process(
        _input: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        // The Workspace speaks first, as it does everywhere: what it can run crosses to the
        // Vault, and both sides hold it from then on.
        let workspace = ctx.only_workspace(|| Supported::from_rows(APIS));
        let workspace = ctx.sync(workspace).await?.into_inner();

        // The Vault answers with its own, which is the table a caller cannot know on its own.
        let vault = ctx.only_vault(|| Supported::from_rows(APIS));
        let vault = ctx.sync(vault).await?.into_inner();

        // Both sides run this over the same pair and reach the same table, which is what lets
        // the Workspace name an action id the Vault answers to without saying which it chose.
        select(&workspace, &vault)
    }
}

#[cfg(test)]
mod tests {
    use rorolala_auth::{Account, KeyAlgorithm, Member, SecureStream, SigningKey};
    use rorolala_protocol::{
        Action as _, ActionContext, OnlyWorkspace, PROTOCOL_VERSION, Socket, Supported,
    };
    use tokio::io::duplex;

    use super::ActionCapabilities;
    use crate::APIS;

    /// A signing key from a fixed seed, so a test names the same identity twice.
    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(KeyAlgorithm::Ed25519, [seed; 32]).expect("a seed names a key")
    }

    /// A Workspace context and a Vault context, handshaken over an in-memory socket.
    async fn contexts() -> (ActionContext<'static>, ActionContext<'static>) {
        let workspace_key = key(1);
        let vault_key = key(2);
        let expected = vault_key.public_key();

        let (workspace_socket, vault_socket) = duplex(8 * 1024);
        let workspace_socket: Box<dyn Socket> = Box::new(workspace_socket);
        let vault_socket: Box<dyn Socket> = Box::new(vault_socket);

        let (workspace, vault) = tokio::join!(
            SecureStream::connect(workspace_socket, &workspace_key, &expected),
            SecureStream::accept(vault_socket, &vault_key),
        );

        (
            ActionContext::new_workspace_ctx(Account::default()).with_channel(workspace.unwrap()),
            ActionContext::new_vault_ctx(Member::default()).with_channel(vault.unwrap()),
        )
    }

    /// Both ends settle on the same table, and it names every API this build serves.
    #[tokio::test]
    async fn the_negotiation_settles_on_the_same_table_for_both_ends() {
        let (workspace_ctx, vault_ctx) = contexts().await;

        let (workspace, vault) = tokio::join!(
            ActionCapabilities::process(OnlyWorkspace::empty(), workspace_ctx),
            ActionCapabilities::process(OnlyWorkspace::empty(), vault_ctx),
        );

        let chosen = workspace.expect("the Workspace settles the table");
        assert_eq!(chosen, vault.expect("the Vault settles the same table"));
        assert_eq!(chosen.protocol, PROTOCOL_VERSION);
        for (api, version, _) in APIS {
            assert_eq!(chosen.apis[*api], *version, "`{api}` is left out");
        }
    }

    /// The table this action hands out is the one the action declarations lay the registry out by.
    #[test]
    fn the_supported_table_is_built_from_the_actions_this_build_serves() {
        let table = Supported::from_rows(APIS);

        let mut declared: Vec<&str> = APIS.iter().map(|(api, _, _)| *api).collect();
        declared.sort_unstable();
        declared.dedup();

        let served: Vec<&str> = table.apis.keys().map(String::as_str).collect();
        assert_eq!(served, declared);
        assert_eq!(table.apis["capabilities"], vec![1]);
    }
}
