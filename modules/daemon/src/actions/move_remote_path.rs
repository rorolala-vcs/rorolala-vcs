//! `move-remote-path`: moving a path in the Vault's Layout.
//!
//! Locating a file and deprecating one are both a move of its path in the Vault's Layout: an entry an
//! older run submitted under `@/new/` is moved where it belongs, or an entry is moved under
//! `@/removed/` so it reads as deprecated. A move changes where an entry is rather than who holds it,
//! so any account the Vault lets write its Layout may make one; what the Vault answers says which
//! outcome happened, so the Workspace can change the copy it keeps to agree with it.

use log::info;
use rorolala_protocol::{Action, ActionContext, ActionError, Encodable as _, OnlyWorkspace};
use rorolala_utils_lazyffi::lazyffi;
use serde::Serialize;

use super::layout_remote::{PathMove, batched, codec_failed, local_layout, move_remote};
use super::sync_storage::{Side, carry_blob};

/// An Action that moves a path in the Vault's Layout.
///
/// # Input
///
/// The two paths, as the Vault's Layout writes them: what is at the first is to be at the second.
/// They belong to the caller, so they are read on the Workspace and cross to the Vault, which is
/// the side that has a Layout to move them in.
///
/// # Output
///
/// What became of it: the entry is now at the path it was moved to, nothing was at the path it came
/// from, something is already at the path it was going to, or a path is not one a remote Layout may
/// name. [`PathMoveOutcome`] is what a C caller reads.
pub struct ActionMoveRemotePath;

impl Action for ActionMoveRemotePath {
    /// Moving a path is id 13: what locates a file and what deprecates one.
    const ID: u16 = 13;

    /// Moving a remote path is the `move-remote-path` API's first action.
    const API: &'static str = "move-remote-path";

    /// The path to move from, and the path to move it to.
    ///
    /// - from: String
    /// - to: String
    type Input = (String, String);
    type Output = PathMoveOutcome;

    /// Asks the Vault to move the path, and answers with what it said.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::MissingValue`] if this side was handed neither a Workspace nor a
    /// Vault, [`ActionError::Codec`] if a path or an outcome will not cross,
    /// [`ActionError::Store`] if the Vault's Layout could not be written, and whatever the exchange
    /// fails with.
    async fn process(
        input: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        // The paths are the caller's, so they are read on the Workspace and cross to the Vault.
        let here = input.into_inner();
        let to_vault = here
            .as_ref()
            .map(rorolala_protocol::Encodable::encode)
            .transpose()
            .map_err(codec_failed)?;
        let arrived = carry_blob(&mut ctx, Side::Vault, to_vault.clone()).await?;
        let bytes = arrived.or(to_vault).unwrap_or_default();
        let (from, to) = <(String, String)>::decode(bytes).map_err(codec_failed)?;

        // Who asked makes no difference to a move, so no member is read on either side.
        let outcome = if ctx.is_vault() {
            Some(batched(&local_layout(&ctx)?, |batch| {
                move_remote(batch, &from, &to)
            })?)
        } else {
            None
        };

        let mine = outcome
            .as_ref()
            .map(rorolala_protocol::Encodable::encode)
            .transpose()
            .map_err(codec_failed)?;
        let arrived = carry_blob(&mut ctx, Side::Workspace, mine.clone()).await?;
        let bytes = arrived.or(mine).unwrap_or_default();

        let outcome = if ctx.is_vault() {
            // UNWRAP: the outcome above was made on exactly this side.
            outcome.unwrap()
        } else {
            PathMove::decode(bytes).map_err(codec_failed)?
        };

        if outcome == PathMove::Moved {
            info!(target: "rola::daemon", "Moved `{from}` to `{to}`.");
        }

        Ok(PathMoveOutcome::from(outcome))
    }
}

/// What became of a move, as a C caller reads it.
///
/// # FFI
///
/// A `RolaDaemonPathMoveOutcome *` the caller releases with `free_rola_daemon_path_move_outcome`. `kind` says which
/// outcome it was, and it carries nothing else.
#[lazyffi(export = RolaDaemonPathMoveOutcome)]
#[derive(Debug, Clone, Serialize)]
pub struct PathMoveOutcome {
    /// Which outcome the move reached.
    kind: PathMoveKind,
}

/// Which outcome a move reached.
#[lazyffi(export = RolaDaemonPathMoveKind)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PathMoveKind {
    /// The entry is now at the path it was moved to.
    Moved,
    /// The Vault's Layout names nothing at the path that was to move.
    Missing,
    /// The path it was to move to already names something.
    Taken,
    /// A path is not one a remote Layout may name.
    Malformed,
}

#[lazyffi(export = rola_daemon_)]
impl PathMoveOutcome {
    /// Which outcome the move reached.
    #[must_use]
    pub const fn kind(&self) -> PathMoveKind {
        self.kind
    }
}

impl From<PathMove> for PathMoveOutcome {
    fn from(outcome: PathMove) -> Self {
        let kind = match outcome {
            PathMove::Moved => PathMoveKind::Moved,
            PathMove::Missing => PathMoveKind::Missing,
            PathMove::Taken => PathMoveKind::Taken,
            PathMove::Malformed => PathMoveKind::Malformed,
        };

        Self { kind }
    }
}

impl PathMoveOutcome {
    /// The outcome as the action made it, for a caller inside Rust.
    #[must_use]
    pub const fn outcome(&self) -> PathMove {
        match self.kind {
            PathMoveKind::Moved => PathMove::Moved,
            PathMoveKind::Missing => PathMove::Missing,
            PathMoveKind::Taken => PathMove::Taken,
            PathMoveKind::Malformed => PathMove::Malformed,
        }
    }
}

#[cfg(test)]
mod tests {
    use rorolala_auth::Account;
    use rorolala_protocol::{Action as _, ActionContext, OnlyWorkspace};

    use super::{ActionMoveRemotePath, PathMove, PathMoveKind, PathMoveOutcome};

    #[test]
    fn every_move_outcome_crosses_and_comes_back() {
        for (outcome, kind) in [
            (PathMove::Moved, PathMoveKind::Moved),
            (PathMove::Missing, PathMoveKind::Missing),
            (PathMove::Taken, PathMoveKind::Taken),
            (PathMove::Malformed, PathMoveKind::Malformed),
        ] {
            let crossed = PathMoveOutcome::from(outcome.clone());

            assert_eq!(crossed.kind(), kind);
            assert_eq!(crossed.outcome(), outcome);
        }
    }

    #[tokio::test]
    async fn a_move_with_no_channel_is_refused() {
        let ctx = ActionContext::new_workspace_ctx(Account::default());
        let input = OnlyWorkspace::from(Some((String::new(), String::new())));

        assert!(ActionMoveRemotePath::process(input, ctx).await.is_err());
    }
}
