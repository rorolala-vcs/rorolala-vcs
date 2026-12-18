//! `write-remote-entries`: writing many entries of the Vault's Layout in one exchange.
//!
//! A sync names every entry it is ahead on, and each would otherwise be its own exchange, a
//! connection and a handshake per file. The writes are made here in one go: the entries to create,
//! and the versions to set, are carried across together and answered together, one outcome per
//! write in the order they were asked for.

use std::str::FromStr as _;

use log::info;
use rorolala_layout::{EntryKind, Layout};
use rorolala_protocol::{Action, ActionContext, ActionError, OnlyWorkspace};
use rorolala_storage::{Blake3Hash, Key, StorageSet};
use rorolala_tree::{MAX_DEPTH, Positions, TreeReader, TreeStructure};
use rorolala_utils_lazyffi::lazyffi;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::layout_remote::{EntryWrite, batched, create_remote, remote_transact, set_remote};
use super::sync_index::local_index;

/// One entry a sync asks the Vault to create.
///
/// # FFI
///
/// A `RolaDaemonRemoteCreate *` array the caller fills. Every `const char *` is borrowed for the
/// call and released by the caller; `kind` is `tree` for a tree and anything else for a file.
#[lazyffi(export = RolaDaemonRemoteCreate, input)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoteCreate {
    /// The path to make the entry at.
    pub path: String,
    /// The `Uuid` the entry is known by.
    pub uuid: String,
    /// The version to hold it at.
    pub version: String,
    /// What it is, `tree` or anything else for a file.
    pub kind: String,
}

/// One version a sync asks the Vault to set.
///
/// # FFI
///
/// A `RolaDaemonRemoteSet *` array the caller fills. Every `const char *` is borrowed for the call
/// and released by the caller.
#[lazyffi(export = RolaDaemonRemoteSet, input)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoteSet {
    /// The `Uuid` of the entry to set.
    pub uuid: String,
    /// The version to set it at.
    pub version: String,
}

/// The writes a sync asks the Vault to make, as a C caller fills them.
///
/// `creates` and `sets` cross as slices: C passes the first record and a count, and each record is
/// read through its own input conversion.
pub type WriteRemoteEntriesRequest = (Vec<RemoteCreate>, Vec<RemoteSet>);

/// An Action that writes many entries of the Vault's Layout in one exchange.
///
/// # Input
///
/// The writes: the entries to create (each a path, a `Uuid`, a version and what it is) and the
/// versions to set, each a `Uuid` and a version.
///
/// # Output
///
/// What became of each: one outcome per write, in the order they were asked for, the creates first,
/// then the sets. Each outcome is what `create-remote-entry` or `set-remote-version` answers on its
/// own.
pub struct ActionWriteRemoteEntries;

impl Action for ActionWriteRemoteEntries {
    /// Writing many entries is id 16.
    const ID: u16 = 16;

    /// Writing remote entries is the `write-remote-entries` API's first action.
    const API: &'static str = "write-remote-entries";

    /// The entries to create, and the versions to set.
    ///
    /// - creates: `Vec<RemoteCreate>`
    /// - sets: `Vec<RemoteSet>`
    type Input = (Vec<RemoteCreate>, Vec<RemoteSet>);
    type Output = EntryWrites;

    /// Asks the Vault to make the writes, and answers with what it said.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::MissingValue`] if this side was handed neither a Workspace nor a
    /// Vault, or the Vault holds no member to act as, [`ActionError::Codec`] if an input or an
    /// outcome will not cross, [`ActionError::Store`] if the Vault's Layout could not be written, and
    /// whatever the exchange fails with.
    async fn process(
        input: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        let said = input.as_ref().clone().unwrap_or_default();
        let outcomes = remote_transact(
            &mut ctx,
            input,
            async |ctx, layout, (creates, sets), me, admin| {
                // Each tree version is checked before the batch: a version that pins a position
                // the Vault cannot ground, or one another account holds, is answered as a refusal
                // and not written, and every other write in the batch goes on as it would have.
                let mut refusals = Vec::with_capacity(creates.len() + sets.len());
                for create in &creates {
                    let refusal = if create.kind == "tree" {
                        match (
                            Uuid::parse_str(create.uuid.trim()),
                            Key::from_str(create.version.trim()),
                        ) {
                            (Ok(id), Ok(version)) => {
                                validate_tree_version(ctx, layout, id, version.digest(), me, admin)
                                    .await?
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    refusals.push(refusal);
                }
                for set in &sets {
                    let refusal = match (
                        Uuid::parse_str(set.uuid.trim()),
                        Key::from_str(set.version.trim()),
                    ) {
                        (Ok(id), Ok(version))
                            if layout
                                .entry(id)
                                .is_some_and(|data| data.kind() == EntryKind::Tree) =>
                        {
                            validate_tree_version(ctx, layout, id, version.digest(), me, admin)
                                .await?
                        }
                        _ => None,
                    };
                    refusals.push(refusal);
                }

                // The writes are one batch: what a sync is ahead on is written with one flush per shard
                // rather than one per entry, and each write is checked against the writes before it, so
                // the answers are the ones one exchange per entry would give.
                batched(layout, |batch| {
                    let mut outcomes = Vec::with_capacity(creates.len() + sets.len());
                    let mut checked = refusals.into_iter();
                    for create in &creates {
                        if let Some(refused) = checked.next().flatten() {
                            outcomes.push(refused);

                            continue;
                        }
                        let outcome = create_remote(
                            batch,
                            &create.path,
                            &create.uuid,
                            &create.version,
                            &create.kind,
                            me,
                        )?;

                        if outcome == EntryWrite::Written {
                            info!(target: "rola::daemon", "Created `{}`.", create.path);
                        }

                        outcomes.push(outcome);
                    }
                    for set in &sets {
                        if let Some(refused) = checked.next().flatten() {
                            outcomes.push(refused);

                            continue;
                        }
                        let outcome = set_remote(batch, &set.uuid, &set.version, me, admin)?;

                        if outcome == EntryWrite::Written {
                            info!(
                                target: "rola::daemon",
                                "Move entries version to `{}`.",
                                set.version
                            );
                        }

                        outcomes.push(outcome);
                    }

                    Ok(outcomes)
                })
            },
        )
        .await?;

        if ctx.is_workspace() {
            log_writes(&said, &outcomes);
        }

        Ok(EntryWrites::from(outcomes))
    }
}

/// Says what became of a batch of writes, on the side the action runs on.
fn log_writes(writes: &(Vec<RemoteCreate>, Vec<RemoteSet>), outcomes: &[EntryWrite]) {
    let (creates, sets) = writes;

    for (create, outcome) in creates.iter().zip(outcomes) {
        if *outcome == EntryWrite::Written {
            info!(target: "rola::daemon", "Created `{}`.", create.path);
        }
    }

    for (set, outcome) in sets.iter().zip(&outcomes[creates.len()..]) {
        if *outcome == EntryWrite::Written {
            info!(
                target: "rola::daemon",
                "Move entries version to `{}`.",
                set.version
            );
        }
    }
}

/// Checks that the tree version `version` may be written to the entry `id` of `layout`.
///
/// A tree version names positions whose versions and content must be in the Vault's own index and
/// store: writing a pin whose chain cannot be read leaves the Vault naming a version nobody can
/// reach. A changed position another account holds is refused unless the caller administrates the
/// Vault.
///
/// # Errors
///
/// Returns [`ActionError::MissingValue`] when this side has no Vault, [`ActionError::Store`] when
/// the Vault's store or index cannot be read.
// Not a mutable use, but `ActionContext` is not `Sync`: the `&mut` keeps the future this returns
// `Send`, which the action's future needs as it is awaited inside the exchange.
#[allow(
    clippy::needless_pass_by_ref_mut,
    reason = "ActionContext is not Sync, so only a mutable borrow keeps the future Send"
)]
pub(super) async fn validate_tree_version(
    ctx: &mut ActionContext<'_>,
    layout: &Layout,
    id: Uuid,
    version: &Blake3Hash,
    me: &str,
    admin: bool,
) -> Result<Option<EntryWrite>, ActionError> {
    let store = ctx
        .current_vault()
        .into_inner()
        .ok_or(ActionError::MissingValue)?
        .storage_set()
        .map_err(|error| ActionError::Store(error.to_string()))?;
    let index = local_index(ctx)?;

    if rorolala_tree::grounded(&index, &store, version)
        .await
        .map_err(ActionError::Store)?
        .is_some()
    {
        return Ok(Some(EntryWrite::Ungrounded));
    }
    let Ok(new_structure) = rorolala_tree::read_structure(&index, &store, version).await else {
        return Ok(Some(EntryWrite::Ungrounded));
    };
    let new_positions = rorolala_tree::pinned_positions(&store, &new_structure).await;

    let old_structure = match layout.entry(id).map(|data| data.version()) {
        Some(old_version) => rorolala_tree::read_structure(&index, &store, &old_version)
            .await
            .ok(),
        None => None,
    };
    let old_positions = match &old_structure {
        Some(structure) => rorolala_tree::pinned_positions(&store, structure).await,
        None => Positions::empty(),
    };

    let mut paths = position_paths(&store, &new_structure).await;
    if let Some(structure) = &old_structure {
        paths.extend(position_paths(&store, structure).await);
    }
    paths.sort_unstable();
    paths.dedup();

    for path in paths {
        let Some(record) = new_positions.record(&path) else {
            // A removed position leaves the entry itself in the Layout, so its holder does not
            // change and there is nobody to refuse.
            continue;
        };
        let old = old_positions.record(&path);
        if old == Some(record) {
            continue;
        }
        if admin {
            continue;
        }

        let allowed = layout.entry(record.id()).map_or_else(
            || {
                let old_owner = old
                    .filter(|old| old.id() == record.id())
                    .and_then(rorolala_tree::EntryRecord::owner);
                let new_owner = record.owner();

                old_owner.is_none_or(|owner| owner == me)
                    && new_owner.is_none_or(|owner| owner == me)
            },
            |data| data.owner() == Some(me),
        );
        if !allowed {
            return Ok(Some(EntryWrite::Refused));
        }
    }

    Ok(None)
}

/// The paths of every position `structure` holds, positions inside pinned trees at their full
/// paths.
///
/// Only the paths are walked here: the records themselves come from
/// [`pinned_positions`](rorolala_tree::pinned_positions), which reads the same pinned trees and
/// guards against a projection reached twice.
async fn position_paths(store: &StorageSet, structure: &TreeStructure) -> Vec<String> {
    let mut paths = Vec::new();
    let mut stack = vec![(String::new(), structure.clone(), Vec::<Key>::new())];

    while let Some((prefix, current, ancestors)) = stack.pop() {
        for entry in current.entries() {
            let Some(record) = entry.record() else {
                continue;
            };
            let path = if prefix.is_empty() {
                entry.path().to_owned()
            } else {
                format!("{prefix}/{}", entry.path())
            };
            paths.push(path.clone());

            if record.is_tree() {
                let projection = *record.projection();
                if ancestors.contains(&projection) || ancestors.len() >= MAX_DEPTH {
                    continue;
                }
                if let Ok(inner) = TreeReader::new(store, projection).structure().await {
                    let mut next = ancestors.clone();
                    next.push(projection);
                    stack.push((path, inner, next));
                }
            }
        }
    }

    paths
}

/// What became of a batch of writes, as a C caller reads them.
///
/// # FFI
///
/// A `RolaDaemonEntryWrites *` the caller releases with `free_rola_daemon_entry_writes`. Its
/// `_count` and `_at` answer with the outcomes, one per write, in the order they were asked for.
/// Each is a `RolaDaemonEntryWriteOutcome *` the caller releases with `free_rola_daemon_entry_write_outcome`.
#[lazyffi(export = RolaDaemonEntryWrites)]
#[derive(Debug, Clone, Default, Serialize)]
pub struct EntryWrites {
    /// Each outcome, in the order the writes were asked for.
    outcomes: Vec<EntryWriteOutcome>,
}

#[lazyffi(export = rola_daemon_)]
impl EntryWrites {
    /// How many outcomes the batch answered.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.outcomes.len()
    }

    /// The outcome at `index`, or null past the end.
    #[must_use]
    pub fn at(&self, index: usize) -> Option<EntryWriteOutcome> {
        self.outcomes.get(index).cloned()
    }
}

impl From<Vec<EntryWrite>> for EntryWrites {
    fn from(outcomes: Vec<EntryWrite>) -> Self {
        Self {
            outcomes: outcomes.into_iter().map(EntryWriteOutcome::from).collect(),
        }
    }
}

/// One outcome of a write, as a C caller reads it.
///
/// # FFI
///
/// A `RolaDaemonEntryWriteOutcome *` the caller releases with `free_rola_daemon_entry_write_outcome`. `kind` says
/// which outcome it was, and it carries nothing else.
#[lazyffi(export = RolaDaemonEntryWriteOutcome)]
#[derive(Debug, Clone, Serialize)]
pub struct EntryWriteOutcome {
    /// Which outcome the write reached.
    kind: EntryWriteKind,
}

/// Which outcome a write reached.
#[lazyffi(export = RolaDaemonEntryWriteKind)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EntryWriteKind {
    /// The Vault's Layout now holds what was asked for.
    Written,
    /// The Vault already holds an entry by that `Uuid`.
    Exists,
    /// The Vault already names something at that path.
    Taken,
    /// The Vault holds no entry by that `Uuid`.
    Missing,
    /// The account does not hold the entry and does not administrate the Vault.
    Refused,
    /// A position the tree version pins is missing from the Vault's index or store.
    Ungrounded,
    /// A path, a `Uuid`, or a version is not one this can read.
    Malformed,
}

#[lazyffi(export = rola_daemon_)]
impl EntryWriteOutcome {
    /// Which outcome the write reached.
    #[must_use]
    pub const fn kind(&self) -> EntryWriteKind {
        self.kind
    }
}

impl From<EntryWrite> for EntryWriteOutcome {
    fn from(outcome: EntryWrite) -> Self {
        let kind = match outcome {
            EntryWrite::Written => EntryWriteKind::Written,
            EntryWrite::Exists => EntryWriteKind::Exists,
            EntryWrite::Taken => EntryWriteKind::Taken,
            EntryWrite::Missing => EntryWriteKind::Missing,
            EntryWrite::Refused => EntryWriteKind::Refused,
            EntryWrite::Ungrounded => EntryWriteKind::Ungrounded,
            EntryWrite::Malformed => EntryWriteKind::Malformed,
        };

        Self { kind }
    }
}

impl EntryWrites {
    /// The outcomes as the action made them, for a caller inside Rust.
    #[must_use]
    pub fn outcomes(&self) -> Vec<EntryWrite> {
        self.outcomes
            .iter()
            .map(EntryWriteOutcome::outcome)
            .collect()
    }
}

impl EntryWriteOutcome {
    /// The outcome as the action made it, for a caller inside Rust.
    #[must_use]
    pub const fn outcome(&self) -> EntryWrite {
        match self.kind {
            EntryWriteKind::Written => EntryWrite::Written,
            EntryWriteKind::Exists => EntryWrite::Exists,
            EntryWriteKind::Taken => EntryWrite::Taken,
            EntryWriteKind::Missing => EntryWrite::Missing,
            EntryWriteKind::Refused => EntryWrite::Refused,
            EntryWriteKind::Ungrounded => EntryWrite::Ungrounded,
            EntryWriteKind::Malformed => EntryWrite::Malformed,
        }
    }
}

#[cfg(test)]
mod exchange_tests {
    use std::str::FromStr as _;

    use rorolala_layout::MutableData;
    use rorolala_protocol::{Action as _, ActionContext, OnlyWorkspace};
    use rorolala_storage::{Codec, Key, StorageSet};
    use rorolala_tree::{EntryRecord, TreeEntry, TreeNodes, TreeStructure};
    use rorolala_utils_constants::VAULT_INDEX_DIR;
    use rorolala_utils_location::Locate as _;
    use rorolala_vault::Vault;
    use rorolala_vcs::{VCSIndex, Variant, Version};
    use uuid::Uuid;

    use crate::test_support::{member, run, scratch, session};

    use super::{ActionWriteRemoteEntries, EntryWriteKind, RemoteCreate, RemoteSet};

    /// A create and a set cross as one batch and answer one outcome per write, in order.
    #[test]
    fn a_batch_of_writes_is_made_on_the_vault_in_the_order_it_was_asked() {
        let dir = scratch("write-remote-entries");
        let vault_root = dir.join("vault");
        Vault::create(&vault_root).unwrap();
        let vault = Vault::locate(&vault_root).unwrap();
        let id = Uuid::from_u128(4);
        let created = "11".repeat(32);
        let set = "22".repeat(32);

        let input = (
            vec![RemoteCreate {
                path: "art/hero.psd".to_owned(),
                uuid: id.to_string(),
                version: created,
                kind: "file".to_owned(),
            }],
            vec![RemoteSet {
                uuid: id.to_string(),
                version: set,
            }],
        );
        let (client, server) = session();
        let workspace_ctx = ActionContext::new_workspace_ctx(rorolala_auth::Account::default())
            .with_channel(client);
        let vault_ctx = ActionContext::new_vault_ctx(member(
            &vault_root.join(rorolala_vault::KEYS_DIR),
            "alice",
        ))
        .with_current_vault(&vault)
        .with_channel(server);

        let (here, there) = run(async {
            tokio::join!(
                ActionWriteRemoteEntries::process(
                    OnlyWorkspace::from(Some(input.clone())),
                    workspace_ctx
                ),
                ActionWriteRemoteEntries::process(
                    OnlyWorkspace::<(Vec<RemoteCreate>, Vec<RemoteSet>)>::from(None),
                    vault_ctx
                ),
            )
        });

        let here = here.unwrap();
        let there = there.unwrap();

        assert_eq!(here.count(), 2);
        assert_eq!(there.count(), 2);
        assert_eq!(here.at(0).unwrap().kind(), EntryWriteKind::Written);
        assert_eq!(here.at(1).unwrap().kind(), EntryWriteKind::Written);
        assert_eq!(there.at(1).unwrap().kind(), EntryWriteKind::Written);

        let _ = std::fs::remove_dir_all(dir);
    }

    /// Writes `variant` and the version made of it down, answering the version's hex and value.
    fn record(index: &VCSIndex, variant: &Variant) -> (String, Version) {
        let version = variant.new_version();

        index
            .write_variant(variant)
            .expect("the variant is written");
        let hex = index
            .write_version(&version)
            .expect("the version is written");

        (hex, version)
    }

    fn digest(hex: &str) -> [u8; 32] {
        *Key::from_str(hex)
            .expect("a version reads as a key")
            .digest()
    }

    /// A position record owned by `owner`, pinning the version `hex` and projecting to `projection`.
    fn pin(id: u128, owner: Option<&str>, hex: &str, projection: Key) -> EntryRecord {
        let data = MutableData::new(owner.map(str::to_owned), digest(hex), String::new());

        EntryRecord::of(Uuid::from_u128(id), &data, projection).expect("a position record")
    }

    /// Writes `structure` as a tree version into `index` and `set`, answering the version's hex.
    fn write_tree(index: &VCSIndex, set: &StorageSet, structure: &TreeStructure) -> String {
        let nodes = TreeNodes::from_structure(structure).expect("the nodes");
        for (_, bytes) in nodes.encoded() {
            run(set.write_tree(&bytes)).expect("a node");
        }

        let (hex, _) = record(
            index,
            &Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
        );

        hex
    }

    /// A vault with its index rooted, its own store open, and the layout read.
    struct TreeFixture {
        dir: std::path::PathBuf,
        vault: Vault,
        index: VCSIndex,
        store: StorageSet,
    }

    impl TreeFixture {
        fn new(label: &str) -> Self {
            let dir = scratch(label);
            let vault_root = dir.join("vault");
            Vault::create(&vault_root).unwrap();
            let vault = Vault::locate(&vault_root).unwrap();
            let store = StorageSet::sole(vault.get_or_create_rola_storage());
            let index = VCSIndex::create(vault.get_root().join(VAULT_INDEX_DIR));
            run(index.write(Version::root())).unwrap();

            Self {
                dir,
                vault,
                index,
                store,
            }
        }

        /// Runs a create of a tree at `pos-tree` held by the Vault member `member` and answers the
        /// outcome both sides saw.
        fn create_tree(&self, member_name: &str, tree_id: u128, version: String) -> EntryWriteKind {
            let input = (
                vec![RemoteCreate {
                    path: "pos-tree".to_owned(),
                    uuid: Uuid::from_u128(tree_id).to_string(),
                    version,
                    kind: "tree".to_owned(),
                }],
                Vec::new(),
            );
            let (client, server) = session();
            let workspace_ctx = ActionContext::new_workspace_ctx(rorolala_auth::Account::default())
                .with_channel(client);
            let vault_ctx = ActionContext::new_vault_ctx(member(
                &self.vault.get_root().join(rorolala_vault::KEYS_DIR),
                member_name,
            ))
            .with_current_vault(&self.vault)
            .with_channel(server);

            let (here, there) = run(async {
                tokio::join!(
                    ActionWriteRemoteEntries::process(
                        OnlyWorkspace::from(Some(input.clone())),
                        workspace_ctx
                    ),
                    ActionWriteRemoteEntries::process(
                        OnlyWorkspace::<(Vec<RemoteCreate>, Vec<RemoteSet>)>::from(None),
                        vault_ctx
                    ),
                )
            });
            let here = here.unwrap();
            let there = there.unwrap();
            let kind = here.at(0).unwrap().kind();
            assert_eq!(there.at(0).unwrap().kind(), kind);

            kind
        }
    }

    impl Drop for TreeFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A tree version pinning a position whose content the Vault's store lacks is ungrounded, and
    /// the Vault's Layout is left unchanged.
    #[test]
    fn a_tree_version_pinning_missing_content_is_ungrounded_and_writes_nothing() {
        let fixture = TreeFixture::new("write-remote-entries-ungrounded");
        let absent = Key::new([77_u8; 32]);
        let (position_hex, _) = record(
            &fixture.index,
            &Version::root().new_variant(*absent.digest(), [0; 32], [0; 32]),
        );
        let structure = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(1, None, &position_hex, absent),
            )],
        )
        .unwrap();
        let tree_hex = write_tree(&fixture.index, &fixture.store, &structure);
        let tree_id = Uuid::from_u128(10);

        let kind = fixture.create_tree("alice", 10, tree_hex);

        assert_eq!(kind, EntryWriteKind::Ungrounded);
        let layout = fixture.vault.layout().unwrap();
        assert!(
            layout.entry(tree_id).is_none(),
            "the Layout is left as it was"
        );
    }

    /// A tree version pinning a position recorded as another account's is refused when the Vault's
    /// Layout does not name that position.
    #[test]
    fn a_tree_version_pinning_another_accounts_position_is_refused() {
        let fixture = TreeFixture::new("write-remote-entries-refused");
        let content = run(fixture.store.write_object(b"theirs", Codec::Raw)).unwrap();
        let (position_hex, _) = record(
            &fixture.index,
            &Version::root().new_variant(*content.digest(), [0; 32], [0; 32]),
        );
        let structure = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(1, Some("bob"), &position_hex, content),
            )],
        )
        .unwrap();
        let tree_hex = write_tree(&fixture.index, &fixture.store, &structure);

        let kind = fixture.create_tree("alice", 11, tree_hex);

        assert_eq!(kind, EntryWriteKind::Refused);
        let layout = fixture.vault.layout().unwrap();
        assert!(layout.entry(Uuid::from_u128(11)).is_none());
    }

    /// A tree version whose positions are all grounded and this account's is written.
    #[test]
    fn a_grounded_tree_held_by_this_account_is_written() {
        let fixture = TreeFixture::new("write-remote-entries-written");
        let content = run(fixture.store.write_object(b"mine", Codec::Raw)).unwrap();
        let (position_hex, _) = record(
            &fixture.index,
            &Version::root().new_variant(*content.digest(), [0; 32], [0; 32]),
        );
        let structure = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(1, Some("alice"), &position_hex, content),
            )],
        )
        .unwrap();
        let tree_hex = write_tree(&fixture.index, &fixture.store, &structure);

        let kind = fixture.create_tree("alice", 12, tree_hex);

        assert_eq!(kind, EntryWriteKind::Written);
        let layout = fixture.vault.layout().unwrap();
        assert!(layout.entry(Uuid::from_u128(12)).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::{EntryWrite, EntryWriteKind, EntryWriteOutcome, EntryWrites};

    #[test]
    fn every_write_outcome_crosses_and_comes_back() {
        for (outcome, kind) in [
            (EntryWrite::Written, EntryWriteKind::Written),
            (EntryWrite::Exists, EntryWriteKind::Exists),
            (EntryWrite::Taken, EntryWriteKind::Taken),
            (EntryWrite::Missing, EntryWriteKind::Missing),
            (EntryWrite::Refused, EntryWriteKind::Refused),
            (EntryWrite::Ungrounded, EntryWriteKind::Ungrounded),
            (EntryWrite::Malformed, EntryWriteKind::Malformed),
        ] {
            let crossed = EntryWriteOutcome::from(outcome);

            assert_eq!(crossed.kind(), kind);
            assert_eq!(crossed.outcome(), outcome);
        }
    }

    #[test]
    fn a_batch_answers_its_outcomes_in_order() {
        let writes = EntryWrites::from(vec![EntryWrite::Written, EntryWrite::Taken]);

        assert_eq!(writes.count(), 2);
        assert!(writes.at(0).is_some());
        assert!(writes.at(2).is_none());
        assert_eq!(
            writes.outcomes(),
            vec![EntryWrite::Written, EntryWrite::Taken]
        );
    }
}
