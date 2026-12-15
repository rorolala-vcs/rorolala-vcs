//! `sync-index-all`: making the index on each side hold the same objects as the other.
//!
//! The index is synced the way a store is, and for the same reason: each side says what it holds,
//! and what only one of them holds crosses, so one run leaves both holding everything either had.
//! What each side says first is a summary of its key sets, so two indexes that already hold the
//! same keys exchange no key at all, and two that differ name only the sets each side lacks before
//! any object moves.
//! What differs is what a key is made of. An index object is one object and is never cut, so there
//! is none of the manifest-and-chunks a store's content may need, a key crosses as its bytes, and
//! the other side accepts them under the key they hash to.

use std::collections::BTreeSet;

use rorolala_errors::BincodeError;
use rorolala_protocol::{Action, ActionContext, ActionError, OnlyWorkspace};
use rorolala_storage::{Blake3Hash, Key, TransferableBackend as _};
use rorolala_utils_constants::{VAULT_INDEX_DIR, WORKSPACE_INDEX_DIR};
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::Locate;
use rorolala_utils_progress::Task;
use rorolala_vcs::{VCSIndex, VCSIndexError, VCSIndexSummary, key_set_digest};
use serde::{Deserialize, Serialize};

use super::SyncDirection;
use super::sync_storage::{
    Lead, Outgoing, Packet, Side, Taken, carry_blob, carry_blob_moving, carry_frame, carry_value,
    direction, flush, opposite, packet_unread, push, reach_the_other_end, read_taken, say_taken,
    sending,
};

/// An Action that makes the Workspace's index and the Vault's hold the same objects.
///
/// The two ends keep an index of their own, and this asks for a full sync between them: each side
/// first names its key sets by digest, and only the keys in sets the other side does not name can
/// cross. Nothing is uploaded or downloaded, an object moves in whichever direction it is only on
/// one side of.
///
/// A side that has no index is given one, since an index that is not there holds nothing and a full
/// sync of two indexes is what was asked for.
///
/// # Input
///
/// The input carries the direction the run may carry. It belongs to the Workspace, so it crosses to
/// the Vault before either side says what it holds, and both ends filter the same halves. Nothing
/// else in it is read.
///
/// # Output
///
/// Nothing: what a full sync comes to is the same on both sides, and a caller that wants to say
/// what happened says it in its own words.
pub struct ActionSyncIndexAll;

/// The direction a full index sync is handed.
///
/// # FFI
///
/// A `RolaDaemonSyncIndexAllRequest` the caller fills. `direction` names which halves may cross.
#[lazyffi(export = RolaDaemonSyncIndexAllRequest, input)]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncIndexAllRequest {
    /// Which halves may cross.
    pub direction: SyncDirection,
}

impl Action for ActionSyncIndexAll {
    /// The index sync is id 2: what a peer asks for after the store's.
    const ID: u16 = 2;

    /// An index sync is the `sync-index-all` API's first action.
    const API: &'static str = "sync-index-all";

    type Input = SyncIndexAllRequest;
    type Output = ();

    /// Works out what a full sync of the indexes is, and has the two carry it out.
    ///
    /// # Errors
    ///
    /// Returns [`ActionError::MissingValue`] if this side was handed neither a Workspace nor a
    /// Vault to work on, and whatever the exchange fails with, see `sync_index`.
    async fn process(
        input: OnlyWorkspace<Self::Input>,
        mut ctx: ActionContext<'_>,
    ) -> Result<Self::Output, ActionError> {
        // The direction belongs to the caller, so it crosses to the Vault first: both ends must
        // filter the same halves, or one side would wait for a direction the other never sends.
        let here = input
            .into_inner()
            .map_or_default(|request| request.direction);
        let arrived = carry_value(&mut ctx, Side::Vault, here).await?;
        let direction = arrived.unwrap_or(here);

        // The index this side has: the Workspace's on the Workspace, the Vault's on the Vault.
        let local = local_index(&ctx)?;

        sync_index(&mut ctx, &local, direction).await
    }
}

/// The index this side works on, made if it is not there yet.
///
/// Which index that is follows from where this runs: an action taken from a Workspace works on the
/// Workspace's index, and one served by a Vault works on the Vault's, each is kept beside the store
/// of the same root, at the path the layout names. A side that has neither is not a side an action
/// can run on.
pub(crate) fn local_index(ctx: &ActionContext<'_>) -> Result<VCSIndex, ActionError> {
    if let Some(workspace) = ctx.current_workspace().into_inner() {
        return Ok(VCSIndex::create(
            workspace.get_root().join(WORKSPACE_INDEX_DIR),
        ));
    }

    if let Some(vault) = ctx.current_vault().into_inner() {
        return Ok(VCSIndex::create(vault.get_root().join(VAULT_INDEX_DIR)));
    }

    Err(ActionError::MissingValue)
}

/// Makes two indexes hold the keys the direction carries.
///
/// The two ends first exchange summaries of their key sets. Summaries that name the same keys end
/// the exchange there: there is nothing to carry, however either index keeps its keys. Otherwise
/// each side reads only the sets its own summary says the other does not name, offers those keys,
/// and both ends work the two directions from the same offers and the sets both summaries name:
/// a key in a set both name is already held on both sides, so it never crosses.
///
/// What crosses once the directions are known is carried the way a store sync carries it: a packet
/// of objects at a time, the Workspace's first, with an object written as one pack on the side
/// taking it rather than a file apiece.
///
/// # Errors
///
/// Returns [`ActionError::NoChannel`] if there is nothing to exchange over,
/// [`ActionError::MissingValue`] if the context did not say which index this side has or the answers
/// did not come back, [`ActionError::MissingObject`] if a key to carry went missing between the
/// summaries and the carrying, [`ActionError::Codec`] if a summary, key list or packet from the
/// peer does not read, [`ActionError::NotConfirmed`] if the side taking a direction could not keep
/// what it took, [`ActionError::LocalFile`] if the index could not be read or written, and
/// [`ActionError::Store`] for what an index failed with otherwise.
async fn sync_index(
    ctx: &mut ActionContext<'_>,
    local: &VCSIndex,
    direction: SyncDirection,
) -> Result<(), ActionError> {
    // Each side describes what it holds, set by set, before naming any key.
    let mine = local.summary().await.map_err(index_failed)?;
    let (workspace_summary, vault_summary) = exchange_bytes(ctx, mine.encode()).await?;
    let workspace_summary = summary_from_bytes(&workspace_summary)?;
    let vault_summary = summary_from_bytes(&vault_summary)?;
    let peer = if ctx.is_workspace() {
        &vault_summary
    } else {
        &workspace_summary
    };

    // Both ends already hold the same keys, whichever sets keep them: nothing can cross.
    if mine.matches(peer) {
        return reach_the_other_end(ctx).await;
    }

    // Only a set the other summary does not name can hold a key it lacks. A set both summaries
    // name holds the same keys on both ends, so it is the shared part both directions subtract.
    let offered = local
        .keys_of_sets(&mine.surplus_packs(peer), mine.surplus_loose(peer))
        .await
        .map_err(index_failed)?;
    let shared_keys = local
        .keys_of_sets(&mine.matched_packs(peer), mine.matched_loose(peer))
        .await
        .map_err(index_failed)?;
    let shared_digest = key_set_digest(&shared_keys);
    let shared: BTreeSet<Key> = shared_keys.into_iter().collect();

    // The offers cross as key digests alone, with the shared digest this side read: an object is
    // read when it is carried, and the two ends can tell that they worked out their directions from
    // the same shared keys.
    let (workspace_offer, vault_offer) =
        exchange_bytes(ctx, offer_bytes(&shared_digest, &offered)).await?;
    let (workspace_offered, vault_offered) =
        offers_from_bytes(&shared_digest, &workspace_offer, &vault_offer)?;

    // Both ends read the same offers and the same shared keys, so both reach the same directions
    // without asking about each key's presence again.
    let (up_keys, down_keys) = directions(&workspace_offered, &vault_offered, &shared);
    let up: Vec<&Key> = if direction.moves_up() {
        up_keys.iter().collect()
    } else {
        Vec::new()
    };
    let down: Vec<&Key> = if direction.moves_down() {
        down_keys.iter().collect()
    } else {
        Vec::new()
    };

    let progress = ctx.progress();
    let mut everything = progress.begin(
        "",
        Some(u64::try_from(up.len() + down.len()).unwrap_or(u64::MAX)),
    );

    // The Workspace's keys go first, then the Vault's. The order is the same on both ends, and it is
    // what keeps the two in step: a key crosses in one direction only, and both know which.
    if !up.is_empty() {
        carry_keys(ctx, local, &up, Side::Vault, &mut everything, 0).await?;
    }

    if !down.is_empty() {
        let done = u64::try_from(up.len()).unwrap_or(u64::MAX);
        carry_keys(ctx, local, &down, Side::Workspace, &mut everything, done).await?;
    }

    // As a store sync does: the Workspace waits for the Vault to say it got here, so a run that
    // returns has the Vault's side of the carrying done rather than only sent.
    reach_the_other_end(ctx).await?;

    Ok(())
}

/// Exchanges one run of bytes each way, answering what the Workspace sent and what the Vault sent.
///
/// Both ends call this at the same place: the Workspace sends its bytes to the Vault and the Vault
/// sends its own to the Workspace, so either end gets both answers back and reads them the same
/// way rather than deciding which is its own from where it runs.
async fn exchange_bytes(
    ctx: &mut ActionContext<'_>,
    mine: Vec<u8>,
) -> Result<(Vec<u8>, Vec<u8>), ActionError> {
    let on_workspace = ctx.is_workspace();
    let to_vault = on_workspace.then(|| mine.clone());
    let workspace = carry_blob(ctx, Side::Vault, to_vault.clone())
        .await?
        .or(to_vault)
        .unwrap_or_default();
    let to_workspace = (!on_workspace).then_some(mine);
    let vault = carry_blob(ctx, Side::Workspace, to_workspace.clone())
        .await?
        .or(to_workspace)
        .unwrap_or_default();

    Ok((workspace, vault))
}

/// The keys each direction carries, read from what each side offered and what both sides share.
///
/// What the Workspace holds is the shared sets with its offers, and what the Vault holds is the
/// shared sets with its own; a key only the first holds goes up, and one only the second holds goes
/// down. Reading both from the same three sets is what lets each end work out the same lists without
/// being told what the other will send.
fn directions(
    workspace_offered: &BTreeSet<Key>,
    vault_offered: &BTreeSet<Key>,
    shared: &BTreeSet<Key>,
) -> (Vec<Key>, Vec<Key>) {
    let workspace_all: BTreeSet<Key> = shared.union(workspace_offered).copied().collect();
    let vault_all: BTreeSet<Key> = shared.union(vault_offered).copied().collect();
    let up = workspace_all.difference(&vault_all).copied().collect();
    let down = vault_all.difference(&workspace_all).copied().collect();

    (up, down)
}

/// A key list as the digests it crosses as.
fn keys_to_bytes(keys: &[Key]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(keys.len() * size_of::<Blake3Hash>());
    for key in keys {
        bytes.extend_from_slice(key.digest());
    }

    bytes
}

/// One side's offer: the digest of the shared key set it read, then the keys it offers.
///
/// The shared digest crosses with the offer because the two directions are worked out from the
/// shared keys each side read on its own. Two reads that drifted apart would make the ends carry
/// different directions and wait on each other's packets, while comparing the digests turns that
/// into a clean stop before anything moves.
fn offer_bytes(shared: &Blake3Hash, keys: &[Key]) -> Vec<u8> {
    let mut bytes =
        Vec::with_capacity(size_of::<Blake3Hash>() + keys.len() * size_of::<Blake3Hash>());
    bytes.extend_from_slice(shared);
    bytes.extend_from_slice(&keys_to_bytes(keys));

    bytes
}

/// Reads one offer and the shared key digest it carries.
///
/// # Errors
///
/// Returns [`ActionError::Codec`] when the bytes are not a shared digest followed by whole key
/// digests.
fn offer_from_bytes(bytes: &[u8]) -> Result<(Blake3Hash, Vec<Key>), ActionError> {
    let (shared, keys) = bytes
        .split_at_checked(size_of::<Blake3Hash>())
        .ok_or_else(|| {
            ActionError::Codec(BincodeError::new(
                "an index offer crossed without its shared digest".to_owned(),
            ))
        })?;
    let shared: Blake3Hash = shared.try_into().map_err(|_| {
        ActionError::Codec(BincodeError::new(
            "an index offer crossed without its shared digest".to_owned(),
        ))
    })?;

    Ok((shared, keys_from_bytes(keys)?))
}

/// Reads the two offers crossed here and checks both sides read the same shared key set.
///
/// # Errors
///
/// Returns [`ActionError::Codec`] when an offer does not read, and [`ActionError::Store`] when the
/// two ends' shared digests disagree, which stops the run before any key is carried.
fn offers_from_bytes(
    local_shared: &Blake3Hash,
    workspace: &[u8],
    vault: &[u8],
) -> Result<(BTreeSet<Key>, BTreeSet<Key>), ActionError> {
    let (workspace_shared, workspace_keys) = offer_from_bytes(workspace)?;
    let (vault_shared, vault_keys) = offer_from_bytes(vault)?;

    if workspace_shared != *local_shared || vault_shared != *local_shared {
        return Err(ActionError::Store(
            "the two sides no longer hold the same shared index keys".to_owned(),
        ));
    }

    Ok((
        workspace_keys.into_iter().collect(),
        vault_keys.into_iter().collect(),
    ))
}

/// A key list read from the digests it crossed as.
///
/// # Errors
///
/// Returns [`ActionError::Codec`] when the bytes are not whole key digests.
fn keys_from_bytes(bytes: &[u8]) -> Result<Vec<Key>, ActionError> {
    let (digests, rest) = bytes.as_chunks::<{ size_of::<Blake3Hash>() }>();
    if !rest.is_empty() {
        return Err(ActionError::Codec(BincodeError::new(
            "a key list crossed without whole key digests".to_owned(),
        )));
    }

    Ok(digests.iter().map(|digest| Key::new(*digest)).collect())
}

/// A peer's summary read from the bytes it crossed as.
///
/// # Errors
///
/// Returns [`ActionError::Codec`] when the bytes are not a summary this build writes.
fn summary_from_bytes(bytes: &[u8]) -> Result<VCSIndexSummary, ActionError> {
    VCSIndexSummary::decode(bytes).map_err(|_| {
        ActionError::Codec(BincodeError::new(
            "an index summary does not read".to_owned(),
        ))
    })
}

/// Carries one direction of keys, a packet of objects at a time, and hears what became of it.
///
/// Both ends reach what the side taking it says, whatever came of the carrying: a side that returned
/// early would leave the other waiting for a value that is never coming, which is a hang rather than
/// a failure anybody is told about.
async fn carry_keys(
    ctx: &mut ActionContext<'_>,
    local: &VCSIndex,
    keys: &[&Key],
    to: Side,
    everything: &mut Task,
    base: u64,
) -> Result<(), ActionError> {
    let sender = sending(ctx, to);

    // Both ends reach the status, whatever came of the carrying: a side that returned early would
    // leave the other waiting for a value that is never coming.
    let (carried, taken) = if sender {
        (
            send_keys(ctx, local, keys, to, everything, base).await,
            None,
        )
    } else {
        match take_keys(ctx, local, keys, to, everything, base).await {
            Ok(taken) => (Ok(()), Some(taken)),
            Err(error) => (Err(error), Some(Taken::Failed)),
        }
    };

    // Said before anything is returned: the other side is waiting for it.
    let confirmed = match taken {
        Some(taken) => say_taken(ctx, opposite(to), taken).await,
        None => read_taken(ctx, opposite(to)).await,
    };

    carried?;
    confirmed
}

/// Sends `keys` to `to`, a packet of objects at a time.
///
/// An object is read as its packet is built, so a sync of many never holds all of them at once, and
/// a packet is sent as soon as it is full rather than after the whole direction has been read. What
/// one object is bigger than a packet can hold is carried as a blob after the packet that names it,
/// the same way a store's content is.
async fn send_keys(
    ctx: &mut ActionContext<'_>,
    local: &VCSIndex,
    keys: &[&Key],
    to: Side,
    everything: &mut Task,
    base: u64,
) -> Result<(), ActionError> {
    let mut task = everything.spawn(direction(to), "", None);
    let mut outgoing = Outgoing::default();
    let mut failure = None;

    for (at, key) in keys.iter().enumerate() {
        outgoing.completed = u32::try_from(at).unwrap_or(u32::MAX);

        // What is being carried is named as it is carried, so a reader watching one object move
        // knows which one is in hand.
        let working = task.doing(key.hex());
        let read = local.content(key).await;
        drop(working);

        // What this side held a moment ago is not there now, which is the same answer as the check
        // having found neither side holding it.
        let content = match read {
            Ok(Some(content)) => content,
            Ok(None) => {
                failure = Some(ActionError::MissingObject);
                break;
            }
            Err(error) => {
                failure = Some(index_failed(error));
                break;
            }
        };

        if let Err(error) = push(
            ctx,
            &mut outgoing,
            &mut task,
            to,
            key,
            Lead::of(false, false),
            content,
        )
        .await
        {
            failure = Some(error);
            break;
        }

        outgoing.completed = u32::try_from(at.saturating_add(1)).unwrap_or(u32::MAX);
        everything.advance(base.saturating_add(u64::from(outgoing.completed)));
    }

    if failure.is_none()
        && !outgoing.carried.is_empty()
        && let Err(error) = flush(ctx, &mut outgoing, &mut task).await
    {
        failure = Some(error);
    }

    // A direction ends where its sender says it does. An empty packet is the one thing the two ends
    // cannot mistake for entries, so it is what says there is no more. It is sent even when
    // carrying failed: the taker is reading for that end, and a sender that stops without saying it
    // leaves the taker waiting for a value that never comes, so the taker never reaches its answer
    // and this side never reads the failure.
    let last = Outgoing::last_header(outgoing.completed);
    let ended = ctx.write_frame(&[last.as_slice()]).await;

    failure.or_else(|| ended.err()).map_or(Ok(()), Err)
}

/// Takes the packets of one direction and writes what they hold into `local` as one pack.
///
/// Nothing is written loose: an index object is small and the run of them is many, so the entries of
/// a whole direction become one pack with one index rather than a file apiece. That is also what
/// makes a direction one commit, a reader finds the objects of a sync when the pack naming them is
/// there, and not one at a time as they arrive.
///
/// What it answers is what the sender is told: which of the keys it now holds, read from what the
/// batch accepted rather than by asking the index again.
async fn take_keys(
    ctx: &mut ActionContext<'_>,
    local: &VCSIndex,
    keys: &[&Key],
    to: Side,
    everything: &mut Task,
    base: u64,
) -> Result<Taken, ActionError> {
    let mut task = everything.spawn(direction(to), "", None);
    let mut batch = local.batch();
    // What this side wrote, which is what it answers for: a batch writes what it is handed, so an
    // object it accepted is an object the index holds once the batch is published.
    let mut accepted: BTreeSet<Key> = BTreeSet::new();
    let mut failure = None;

    loop {
        // What this side holds is never looked at: the side taking a packet runs nothing of the
        // other side's, so it passes no bytes of its own.
        let bytes = carry_frame(ctx, to, None)
            .await?
            .ok_or(ActionError::MissingValue)?;
        let Some(packet) = Packet::decode(&bytes) else {
            // A packet that does not read is not the end of the direction: the loop goes on to the
            // one that is, so the side sending them is never left with nobody reading.
            failure.get_or_insert_with(packet_unread);

            continue;
        };
        let last = packet.carried.is_empty();

        // One name for a whole packet: what a reader is shown is the work in hand, and a packet is
        // what is in hand, naming every object of it would be the chatter this shape is rid of.
        let named = packet
            .carried
            .first()
            .map_or_default(|entry| entry.key.hex());
        let working = task.doing(named);

        for entry in &packet.carried {
            // An entry too big to be in the packet has its bytes after it, as the blob it has
            // always been, so it is read either way: a side that stopped reading here would leave
            // the other writing into a channel nobody drains.
            let followed;
            let bytes: &[u8] = if entry.lead.large() {
                followed = carry_blob_moving(ctx, to, None, Some(&mut task))
                    .await?
                    .ok_or(ActionError::MissingValue)?;

                &followed
            } else {
                entry.bytes
            };

            if failure.is_some() {
                continue;
            }

            // An index object is one object and is never cut, so a packet that says what it carries
            // is a manifest is not one this sync sent.
            if entry.lead.manifest() {
                failure = Some(ActionError::Codec(BincodeError::new(
                    "an index sync carries objects, not manifests".to_owned(),
                )));

                continue;
            }

            match batch.accept(&entry.key, bytes) {
                Ok(()) => {
                    accepted.insert(entry.key);
                }
                Err(error) => failure = Some(index_failed(error)),
            }
        }

        drop(working);

        task.advance_by(packet.bytes());
        everything.advance(base.saturating_add(u64::from(packet.finished)));

        if last {
            break;
        }
    }

    // The batch becomes an index's here, and a direction is not done until it has: a reader that
    // arrives before this finds the index it found before the sync started rather than one whose
    // objects are part of the way through being written. What failed is not published.
    if failure.is_none()
        && let Err(error) = batch.publish().await
    {
        failure = Some(index_failed(error));
    }

    if let Some(error) = failure {
        return Err(error);
    }

    // What this side holds is read from what it has just written rather than by asking the index
    // again: an object the batch accepted is an object the pack now names.
    let missing: Vec<Key> = keys
        .iter()
        .map(|key| **key)
        .filter(|key| !accepted.contains(key))
        .collect();

    Ok(Taken::Held(missing))
}

/// What an index failure means to an action.
fn index_failed(error: VCSIndexError) -> ActionError {
    match error {
        // An index that could not be read or written is a file, not a channel: what a caller does
        // about it is give access to a place, and the two are told apart because they are acted on
        // differently.
        VCSIndexError::Io(source) => ActionError::LocalFile(source.into()),
        // What this side held a moment ago is not there now, which is the same answer as the check
        // having found neither side holding it.
        VCSIndexError::NotFound(_) => ActionError::MissingObject,
        error => ActionError::Store(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io;

    use rorolala_protocol::ActionError;
    use rorolala_storage::Key;
    use rorolala_vcs::VCSIndexError;

    use super::{
        directions, index_failed, keys_from_bytes, keys_to_bytes, offer_bytes, offers_from_bytes,
        summary_from_bytes,
    };

    /// An index failure is reported as the kind a caller acts on.
    #[test]
    fn an_index_failure_is_reported_as_the_kind_it_is() {
        let file = index_failed(VCSIndexError::Io(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied",
        )));
        assert!(matches!(file, ActionError::LocalFile(_)));

        let missing = index_failed(VCSIndexError::NotFound(Key::new([7; 32])));
        assert!(matches!(missing, ActionError::MissingObject));

        let store = index_failed(VCSIndexError::Malformed);
        assert!(matches!(store, ActionError::Store(_)));
    }

    /// Both directions are read from the same offers and the sets both ends already hold: a key one
    /// side offers and the other shares, or offers too, does not cross again.
    #[test]
    fn both_directions_are_read_from_the_offers_and_the_shared_keys() {
        let keys = |seeds: &[u8]| -> BTreeSet<Key> {
            seeds.iter().map(|seed| Key::new([*seed; 32])).collect()
        };

        // Neither side shares a key here, so what each offers is what the other lacks.
        let (up, down) = directions(&keys(&[1, 2]), &keys(&[3, 4]), &keys(&[]));
        assert_eq!(up, vec![Key::new([1; 32]), Key::new([2; 32])]);
        assert_eq!(down, vec![Key::new([3; 32]), Key::new([4; 32])]);

        // A shared key is held on both sides, and one side offering it again carries nothing: only
        // the key neither side shares nor the other offers crosses.
        let (up, down) = directions(&keys(&[1, 2]), &keys(&[1, 3]), &keys(&[1]));
        assert_eq!(up, vec![Key::new([2; 32])]);
        assert_eq!(down, vec![Key::new([3; 32])]);

        // Two sides offering the same key have already reached agreement on it.
        let (up, down) = directions(&keys(&[5, 6]), &keys(&[5, 6]), &keys(&[]));
        assert_eq!(up, Vec::<Key>::new());
        assert_eq!(down, Vec::<Key>::new());
    }

    /// A key list crosses as the digests of its keys, and a run that is not whole digests is refused
    /// rather than read short.
    #[test]
    fn a_key_list_crosses_as_whole_digests() {
        let keys = [Key::new([1; 32]), Key::new([2; 32])];
        let bytes = keys_to_bytes(&keys);
        assert_eq!(bytes.len(), keys.len() * 32);
        assert_eq!(keys_from_bytes(&bytes).unwrap(), keys);
        assert_eq!(keys_from_bytes(&[]).unwrap(), Vec::new());

        let short = keys_from_bytes(&bytes[..bytes.len().saturating_sub(1)]).unwrap_err();
        assert!(matches!(short, ActionError::Codec(_)));
    }

    /// Bytes that are not a summary this build writes are a codec failure, not a summary of nothing.
    #[test]
    fn a_summary_that_does_not_read_is_a_codec_failure() {
        let error = summary_from_bytes(b"not a summary").unwrap_err();
        assert!(matches!(error, ActionError::Codec(_)));

        let empty = summary_from_bytes(&[]).unwrap_err();
        assert!(matches!(empty, ActionError::Codec(_)));
    }

    /// Both ends compare the shared key digest each read before any key is carried: a drift becomes
    /// a clean error instead of two ends carrying different directions.
    #[test]
    fn offers_that_name_different_shared_keys_are_refused() {
        let shared = [1_u8; 32];
        let other = [2_u8; 32];
        let workspace_key = Key::new([3_u8; 32]);
        let vault_key = Key::new([4_u8; 32]);

        let (workspace, vault) = offers_from_bytes(
            &shared,
            &offer_bytes(&shared, &[workspace_key]),
            &offer_bytes(&shared, &[vault_key]),
        )
        .unwrap();
        assert_eq!(workspace, BTreeSet::from([workspace_key]));
        assert_eq!(vault, BTreeSet::from([vault_key]));

        let peer_mismatch = offers_from_bytes(
            &shared,
            &offer_bytes(&shared, &[workspace_key]),
            &offer_bytes(&other, &[vault_key]),
        )
        .unwrap_err();
        assert!(matches!(peer_mismatch, ActionError::Store(_)));

        let local_mismatch = offers_from_bytes(
            &shared,
            &offer_bytes(&other, &[]),
            &offer_bytes(&shared, &[]),
        )
        .unwrap_err();
        assert!(matches!(local_mismatch, ActionError::Store(_)));

        // An offer shorter than its shared digest, or with a partial key after it, does not read.
        let short =
            offers_from_bytes(&shared, &[0_u8; 31], &offer_bytes(&shared, &[])).unwrap_err();
        assert!(matches!(short, ActionError::Codec(_)));
        let partial = offer_bytes(&shared, &[workspace_key]);
        let partial = &partial[..partial.len().saturating_sub(1)];
        let broken = offers_from_bytes(&shared, partial, &offer_bytes(&shared, &[])).unwrap_err();
        assert!(matches!(broken, ActionError::Codec(_)));
    }
}

#[cfg(test)]
mod exchange_tests {
    use std::future::Future;
    use std::io;
    use std::path::PathBuf;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll};
    use std::time::Duration;

    use rorolala_auth::{Account, KeyAlgorithm, Member, SecureStream, SigningKey};
    use rorolala_protocol::{
        Action as _, ActionContext, ActionError, Channel, OnlyWorkspace, Socket,
    };
    use rorolala_storage::Key;
    use rorolala_utils_constants::{VAULT_INDEX_DIR, WORKSPACE_INDEX_DIR};
    use rorolala_utils_location::Locate as _;
    use rorolala_vault::Vault;
    use rorolala_vcs::{VCSIndex, VCSIndexObject, Version};
    use rorolala_workspace::Workspace;
    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    use super::{ActionSyncIndexAll, Side, SyncIndexAllRequest, Taken, send_keys, take_keys};
    use crate::SyncDirection;

    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rola-sync-index-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&dir);

        dir
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// A socket that counts the bytes written through it, so a test can tell how much crossed.
    struct Counting<S> {
        inner: S,
        written: Arc<AtomicUsize>,
    }

    impl<S: AsyncRead + Unpin> AsyncRead for Counting<S> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_read(cx, buf)
        }
    }

    impl<S: AsyncWrite + Unpin> AsyncWrite for Counting<S> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            match Pin::new(&mut self.inner).poll_write(cx, buf) {
                Poll::Ready(Ok(count)) => {
                    self.written.fetch_add(count, Ordering::Relaxed);
                    Poll::Ready(Ok(count))
                }
                other => other,
            }
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.inner).poll_shutdown(cx)
        }
    }

    /// A client and a server session, with the bytes each end wrote counted from the moment the
    /// handshake is done: what a test measures is what the action exchanged, not what connecting cost.
    fn counted_session() -> (Channel, Channel, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let client_written = Arc::new(AtomicUsize::new(0));
        let server_written = Arc::new(AtomicUsize::new(0));
        let client_counter = Arc::clone(&client_written);
        let server_counter = Arc::clone(&server_written);

        let (client, server) = run(async move {
            let server = SigningKey::from_bytes(KeyAlgorithm::Ed25519, [1; 32]).expect("a key");
            let expected = server.public_key();
            let client = SigningKey::from_bytes(KeyAlgorithm::Ed25519, [2; 32]).expect("a key");
            let (client_io, server_io) = tokio::io::duplex(64 * 1024);
            let client_io: Box<dyn Socket> = Box::new(Counting {
                inner: client_io,
                written: client_counter,
            });
            let server_io: Box<dyn Socket> = Box::new(Counting {
                inner: server_io,
                written: server_counter,
            });

            let (client, server) = tokio::join!(
                SecureStream::connect(client_io, &client, &expected),
                SecureStream::accept(server_io, &server),
            );

            (
                client.expect("the client handshakes"),
                server.expect("the server handshakes"),
            )
        });

        client_written.store(0, Ordering::Relaxed);
        server_written.store(0, Ordering::Relaxed);

        (client, server, client_written, server_written)
    }

    fn session() -> (Channel, Channel) {
        let (client, server, _, _) = counted_session();

        (client, server)
    }

    /// A Workspace and a Vault with their indexes, each in a scratch directory of its own.
    struct Pair {
        workspace_root: PathBuf,
        vault_root: PathBuf,
        workspace: Workspace,
        vault: Vault,
        workspace_index: VCSIndex,
        vault_index: VCSIndex,
    }

    impl Pair {
        fn new(label: &str) -> Self {
            let workspace_root = scratch(&format!("{label}-workspace"));
            Workspace::create(&workspace_root).unwrap();
            let workspace = Workspace::locate(&workspace_root).unwrap();
            let workspace_index = VCSIndex::create(workspace_root.join(WORKSPACE_INDEX_DIR));

            let vault_root = scratch(&format!("{label}-vault"));
            Vault::create(&vault_root).unwrap();
            let vault = Vault::locate(&vault_root).unwrap();
            let vault_index = VCSIndex::create(vault_root.join(VAULT_INDEX_DIR));

            Self {
                workspace_root,
                vault_root,
                workspace,
                vault,
                workspace_index,
                vault_index,
            }
        }

        /// Runs one sync between the two indexes, answering what each side said and how many bytes
        /// the two sides wrote while the action ran.
        fn sync(&self, direction: SyncDirection) -> (usize, usize) {
            let (client, server, client_written, server_written) = counted_session();
            let workspace_ctx = ActionContext::new_workspace_ctx(Account::default())
                .with_current_workspace(&self.workspace)
                .with_channel(client);
            let vault_ctx = ActionContext::new_vault_ctx(Member::default())
                .with_current_vault(&self.vault)
                .with_channel(server);
            let asked = SyncIndexAllRequest { direction };

            let (here, there) = run(async {
                tokio::join!(
                    ActionSyncIndexAll::process(OnlyWorkspace::from(Some(asked)), workspace_ctx),
                    ActionSyncIndexAll::process(
                        OnlyWorkspace::<SyncIndexAllRequest>::from(None),
                        vault_ctx
                    ),
                )
            });
            here.expect("the Workspace side answers");
            there.expect("the Vault side answers");

            (
                client_written.load(Ordering::Relaxed),
                server_written.load(Ordering::Relaxed),
            )
        }
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.workspace_root);
            let _ = std::fs::remove_dir_all(&self.vault_root);
        }
    }

    /// Writes `seeds` as version objects loose into `index`.
    fn loose(index: &VCSIndex, seeds: impl IntoIterator<Item = u8>) {
        for seed in seeds {
            run(
                index.write(VCSIndexObject::Version(Version::new_bare_version(
                    [seed; 32], 0,
                ))),
            )
            .expect("a loose version");
        }
    }

    /// Writes `seeds` as one pack into `index` and answers the keys it took.
    fn pack(index: &VCSIndex, seeds: impl IntoIterator<Item = u8>) -> Vec<rorolala_storage::Key> {
        let mut batch = index.batch();
        let keys: Vec<_> = seeds
            .into_iter()
            .map(|seed| batch.add(&Version::new_bare_version([seed; 32], 0)))
            .collect();
        run(batch.publish()).expect("the batch publishes");

        keys
    }

    #[test]
    fn an_index_sync_carries_what_the_vault_holds_to_the_workspace() {
        let workspace_root = scratch("workspace");
        Workspace::create(&workspace_root).unwrap();
        let workspace = Workspace::locate(&workspace_root).unwrap();
        let workspace_index = VCSIndex::create(workspace_root.join(WORKSPACE_INDEX_DIR));

        let vault_root = scratch("vault");
        Vault::create(&vault_root).unwrap();
        let vault = Vault::locate(&vault_root).unwrap();
        let vault_index = VCSIndex::create(vault_root.join(VAULT_INDEX_DIR));
        let written = run(vault_index.write(VCSIndexObject::Version(Version::root()))).unwrap();

        let (client, server) = session();
        let workspace_ctx = ActionContext::new_workspace_ctx(Account::default())
            .with_current_workspace(&workspace)
            .with_channel(client);
        let vault_ctx = ActionContext::new_vault_ctx(Member::default())
            .with_current_vault(&vault)
            .with_channel(server);

        let (here, there) = run(async {
            tokio::join!(
                ActionSyncIndexAll::process(
                    OnlyWorkspace::from(Some(SyncIndexAllRequest::default())),
                    workspace_ctx
                ),
                ActionSyncIndexAll::process(
                    OnlyWorkspace::<SyncIndexAllRequest>::from(None),
                    vault_ctx
                ),
            )
        });

        here.expect("the Workspace side answers");
        there.expect("the Vault side answers");

        let held = run(workspace_index.object_keys()).unwrap();
        assert!(held.contains(&written));

        let _ = std::fs::remove_dir_all(&workspace_root);
        let _ = std::fs::remove_dir_all(&vault_root);
    }

    /// A run told `Down` takes what the Vault's index holds and leaves the Workspace's alone.
    #[test]
    fn a_down_only_index_sync_leaves_the_workspace_holding_its_own() {
        let workspace_root = scratch("down-workspace");
        Workspace::create(&workspace_root).unwrap();
        let workspace = Workspace::locate(&workspace_root).unwrap();
        let workspace_index = VCSIndex::create(workspace_root.join(WORKSPACE_INDEX_DIR));

        let vault_root = scratch("down-vault");
        Vault::create(&vault_root).unwrap();
        let vault = Vault::locate(&vault_root).unwrap();
        let vault_index = VCSIndex::create(vault_root.join(VAULT_INDEX_DIR));

        let here_only =
            run(workspace_index.write(VCSIndexObject::Version(Version::root()))).unwrap();
        let there_only = run(vault_index.write(VCSIndexObject::Version(
            Version::new_bare_version([0x33; 32], 0),
        )))
        .unwrap();

        let (client, server) = session();
        let workspace_ctx = ActionContext::new_workspace_ctx(Account::default())
            .with_current_workspace(&workspace)
            .with_channel(client);
        let vault_ctx = ActionContext::new_vault_ctx(Member::default())
            .with_current_vault(&vault)
            .with_channel(server);

        let asked = SyncIndexAllRequest {
            direction: SyncDirection::Down,
        };
        let (here, there) = run(async {
            tokio::join!(
                ActionSyncIndexAll::process(OnlyWorkspace::from(Some(asked)), workspace_ctx),
                ActionSyncIndexAll::process(
                    OnlyWorkspace::<SyncIndexAllRequest>::from(None),
                    vault_ctx
                ),
            )
        });

        here.expect("the Workspace side answers");
        there.expect("the Vault side answers");

        let held = run(workspace_index.object_keys()).unwrap();
        assert!(
            held.contains(&here_only),
            "the Workspace kept its own object"
        );
        assert!(held.contains(&there_only), "the Vault's object came down");

        let held = run(vault_index.object_keys()).unwrap();
        assert!(
            !held.contains(&here_only),
            "the Workspace's object did not go up"
        );
        assert!(held.contains(&there_only), "the Vault kept its own object");

        let _ = std::fs::remove_dir_all(&workspace_root);
        let _ = std::fs::remove_dir_all(&vault_root);
    }

    /// Two indexes that hold the same keys transfer no key, even when one keeps them loose and the
    /// other packed: the summaries match, so the exchange ends before any key is named.
    #[test]
    fn two_indexes_holding_the_same_keys_transfer_no_key() {
        let pair = Pair::new("same-keys");
        let seeds: Vec<u8> = (0..200).collect();
        loose(&pair.workspace_index, seeds.iter().copied());
        pack(&pair.vault_index, seeds.iter().copied());

        let workspace_summary = run(pair.workspace_index.summary()).unwrap();
        let vault_summary = run(pair.vault_index.summary()).unwrap();
        assert!(
            workspace_summary.matches(&vault_summary),
            "the same keys are the same set however they are kept"
        );

        let (client_written, server_written) = pair.sync(SyncDirection::Both);

        // Summaries are tens of bytes; a key table for 200 keys is 6,400 bytes each way. Writing
        // under a couple of thousand bytes drops both key tables from the exchange.
        assert!(
            client_written + server_written < 2048,
            "the sync wrote {} bytes",
            client_written + server_written
        );

        let workspace_keys = run(pair.workspace_index.object_keys()).unwrap();
        let vault_keys = run(pair.vault_index.object_keys()).unwrap();
        assert_eq!(workspace_keys, vault_keys);
        assert_eq!(workspace_keys.len(), 200);

        // Neither side rewrote its packs: the Workspace is still loose and the Vault still packed.
        assert_eq!(
            run(pair.workspace_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            0
        );
        assert_eq!(
            run(pair.vault_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            1
        );
    }

    /// A pack only the Workspace holds carries that pack's keys and no others: the shared pack's
    /// keys are named by both summaries and are never offered.
    #[test]
    fn a_pack_only_the_workspace_holds_carries_only_its_own_keys() {
        let pair = Pair::new("workspace-pack");
        let common: Vec<u8> = (0..128).collect();
        pack(&pair.workspace_index, common.iter().copied());
        pack(&pair.vault_index, common.iter().copied());
        let fresh_keys = pack(&pair.workspace_index, 200..203);

        let _ = pair.sync(SyncDirection::Both);

        // The Vault took one new pack holding exactly the three new keys. If the shared pack's keys
        // had been carried too, the new pack would hold them again.
        assert_eq!(
            run(pair.vault_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            2
        );
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[0], false)).unwrap(),
            run(pair.workspace_index.keys_of_sets(&[0], false)).unwrap(),
            "the shared pack is the same set on both sides"
        );
        let mut expected = fresh_keys;
        expected.sort_unstable();
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[1], false)).unwrap(),
            expected,
            "only the new pack's keys crossed"
        );

        // Nothing came down, so the Workspace holds the two packs it wrote.
        assert_eq!(
            run(pair.workspace_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            2
        );
        assert_eq!(run(pair.workspace_index.object_keys()).unwrap().len(), 131);
        assert_eq!(run(pair.vault_index.object_keys()).unwrap().len(), 131);
    }

    /// A run told `Down` takes the pack only the Vault holds and leaves the Workspace's own new pack
    /// where it is: only the differing sets are offered, and only the direction named carries.
    #[test]
    fn a_down_only_sync_takes_the_vaults_new_pack_and_leaves_the_workspaces() {
        let pair = Pair::new("vault-pack-down");
        let common: Vec<u8> = (0..64).collect();
        pack(&pair.workspace_index, common.iter().copied());
        pack(&pair.vault_index, common.iter().copied());
        let workspace_only = pack(&pair.workspace_index, 100..102);
        let vault_only = pack(&pair.vault_index, 200..203);

        let _ = pair.sync(SyncDirection::Down);

        // The Vault kept its own two packs and did not take the Workspace's new pack.
        assert_eq!(
            run(pair.vault_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            2
        );
        let vault_keys = run(pair.vault_index.object_keys()).unwrap();
        for key in &workspace_only {
            assert!(
                !vault_keys.contains(key),
                "the Workspace's new pack did not go up"
            );
        }
        let mut expected = vault_only.clone();
        expected.sort_unstable();
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[1], false)).unwrap(),
            expected
        );

        // The Workspace received the Vault's new pack as a pack of its own and kept the one it made.
        assert_eq!(
            run(pair.workspace_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            3
        );
        let mut expected = vault_only;
        expected.sort_unstable();
        assert_eq!(
            run(pair.workspace_index.keys_of_sets(&[2], false)).unwrap(),
            expected,
            "the Vault's new pack came down as its own pack"
        );
        let mut expected = workspace_only;
        expected.sort_unstable();
        assert_eq!(
            run(pair.workspace_index.keys_of_sets(&[1], false)).unwrap(),
            expected
        );
    }

    /// A full sync carries each side's new pack to the other and nothing else: two packs of the
    /// same number are still two different sets when they hold different keys.
    #[test]
    fn a_full_sync_carries_each_sides_new_pack_to_the_other() {
        let pair = Pair::new("both-packs");
        let common: Vec<u8> = (0..64).collect();
        pack(&pair.workspace_index, common.iter().copied());
        pack(&pair.vault_index, common.iter().copied());
        let workspace_only = pack(&pair.workspace_index, 100..102);
        let vault_only = pack(&pair.vault_index, 200..203);

        let _ = pair.sync(SyncDirection::Both);

        let mut expected = workspace_only;
        expected.sort_unstable();
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[2], false)).unwrap(),
            expected,
            "the Vault took the Workspace's new pack as its own"
        );
        let mut expected = vault_only;
        expected.sort_unstable();
        assert_eq!(
            run(pair.workspace_index.keys_of_sets(&[2], false)).unwrap(),
            expected,
            "the Workspace took the Vault's new pack as its own"
        );
        assert_eq!(run(pair.workspace_index.object_keys()).unwrap().len(), 69);
        assert_eq!(run(pair.vault_index.object_keys()).unwrap().len(), 69);
    }

    /// A key set both sides hold is matched by its digest wherever each side keeps it: a shared set
    /// under another pack number is not offered again, and only the set the other side does not name
    /// crosses.
    #[test]
    fn a_shared_set_under_another_pack_number_is_not_offered_again() {
        let pair = Pair::new("other-pack-number");
        let common: Vec<u8> = (0..64).collect();
        pack(&pair.workspace_index, common.iter().copied());
        let vault_only = pack(&pair.vault_index, 200..203);
        // The Vault keeps the shared set in pack 1, not in pack 0 where the Workspace keeps it.
        pack(&pair.vault_index, common.iter().copied());

        let _ = pair.sync(SyncDirection::Both);

        // The Vault's two packs are as they were: the shared set was not sent up again.
        assert_eq!(
            run(pair.vault_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            2
        );
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[1], false))
                .unwrap()
                .len(),
            64
        );
        let mut expected = vault_only;
        expected.sort_unstable();
        assert_eq!(
            run(pair.vault_index.keys_of_sets(&[0], false)).unwrap(),
            expected
        );

        // The Workspace holds the shared set and received only the Vault's own pack.
        assert_eq!(
            run(pair.workspace_index.summary())
                .unwrap()
                .pack_digests()
                .len(),
            2
        );
        assert_eq!(
            run(pair.workspace_index.keys_of_sets(&[1], false)).unwrap(),
            expected
        );
        assert_eq!(run(pair.workspace_index.object_keys()).unwrap().len(), 67);
    }

    /// A key that goes missing after it was offered still ends the direction with the terminal
    /// packet: the sender reports the missing object and the taker finishes instead of waiting for
    /// a packet that never comes.
    #[test]
    fn a_missing_key_ends_the_direction_rather_than_blocking_the_taker() {
        let pair = Pair::new("missing-offered");
        let missing = Key::new([9_u8; 32]);
        let keys = [&missing];
        let (client, server) = session();
        let mut workspace_ctx = ActionContext::new_workspace_ctx(Account::default())
            .with_current_workspace(&pair.workspace)
            .with_channel(client);
        let mut vault_ctx = ActionContext::new_vault_ctx(Member::default())
            .with_current_vault(&pair.vault)
            .with_channel(server);

        let (sent, taken) = run(async {
            let mut sender = workspace_ctx.progress().begin("", Some(1));
            let mut taker = vault_ctx.progress().begin("", Some(1));

            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(
                    send_keys(
                        &mut workspace_ctx,
                        &pair.workspace_index,
                        &keys,
                        Side::Vault,
                        &mut sender,
                        0,
                    ),
                    take_keys(
                        &mut vault_ctx,
                        &pair.vault_index,
                        &keys,
                        Side::Vault,
                        &mut taker,
                        0,
                    ),
                )
            })
            .await
            .expect("the direction ends rather than waiting for a packet that never comes")
        });

        assert!(
            matches!(sent, Err(ActionError::MissingObject)),
            "the sender names the missing object: {sent:?}"
        );
        assert!(
            matches!(taken, Ok(Taken::Held(ref held)) if *held == vec![Key::new([9_u8; 32])]),
            "the taker finishes and names the key it did not take"
        );
    }
}
