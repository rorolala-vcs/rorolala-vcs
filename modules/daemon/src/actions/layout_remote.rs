//! The Layout a Vault-side action works on, and what became of an ownership change.
//!
//! Ownership is not a thing of its own: it is the `owner` a Layout keeps for one entry, and it
//! changes the way everything else about an entry changes, through the Layout's own log. So the
//! actions here reach the Vault's Layout through this module rather than opening one each, and
//! what they answer is one [`Ownership`], so the two ends of an exchange read the same three
//! outcomes without either being told a second time.

use std::path::PathBuf;
use std::str::FromStr as _;

use log::info;
use rorolala_errors::{BincodeError, IoError};
use rorolala_layout::{Batch, EntryKind, Layout, LayoutError, LayoutPath, MutableData};
use rorolala_protocol::{ActionContext, ActionError, Encodable as _, OnlyWorkspace};
use rorolala_storage::Key;
use rorolala_utils_constants::VAULT_LAYOUT_DIR;
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::Locate as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::sync_storage::{Side, carry_blob};

/// The markers a remote path may sit under, at the top of the path.
///
/// A path is normally where the file belongs. A marker path says what state the file is in instead:
/// `new` is how an entry an older run submitted before it was placed reads, and moving a file under
/// `removed` is how it is deprecated. Both are states rather than places, so `@` is reserved for
/// them and a located path does not start with one, and `@` rather than `#`, which a shell reads as
/// the start of a comment.
const MARKERS: &[&str] = &["new", "removed"];

/// The smallest log, in bytes, that is compacted for its own sake.
///
/// A compaction writes every shard's snapshot down and raises the age beside each log, so what it
/// costs is a flush per shard rather than a flush per change. Reading a log costs far less than
/// writing a snapshot, so a layout whose history is short is left alone: below this a log is many
/// thousands of changes, and replaying them is cheaper than folding them, and a layout that small
/// is one whose open is a few milliseconds either way.
const COMPACT_AT: u64 = 1024 * 1024;

/// How many times its own snapshots a log may hold before it is compacted.
///
/// What an open replays is the log, and what it reads whole is the snapshots, so the two are the
/// same kind of cost once the log is longer: a log shorter than the snapshots beside it adds less to
/// an open than the snapshots do, and one that is longer is most of it. A log no longer than them is
/// where the fold is worth its flush: at twenty thousand entries a snapshot is about a mebibyte, so
/// the log is folded back to that every eighteen thousand changes or so, a compaction of under a
/// tenth of a second, spread over changes that each cost microseconds.
const LOG_PER_SNAPSHOT: u64 = 1;

/// What became of a request to take or let go of an entry.
///
/// It is the answer of a Vault-side change, and the Workspace reads it to know whether to touch
/// the Layout it keeps a copy of: [`Owner`](Self::Owner) is the one outcome that is a change,
/// since it is the only one the Vault made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ownership {
    /// The entry is now held by this account, or by none when it is empty.
    Owner(Option<String>),
    /// The Vault holds no entry by that `Uuid`.
    Missing,
    /// Another account holds it, so nothing was changed.
    HeldBy(String),
}

/// What a batch of ownership requests changes, as the action reads it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OwnershipChange {
    /// The words the bar is drawn under, or empty for none.
    pub name: String,
    /// The `Uuid`s to change, in the order they are answered.
    pub uuids: Vec<String>,
}

/// What became of a batch of ownership requests, as a C caller reads them.
///
/// # FFI
///
/// A `RolaDaemonOwnerships *` the caller releases with `free_rola_daemon_ownerships`. Its `_count`
/// and `_at` answer with the outcomes, one per `Uuid`, in the order they were asked for. Each is a
/// `RolaDaemonOwnershipOutcome *` the caller releases with `free_rola_daemon_ownership_outcome`.
#[lazyffi(export = RolaDaemonOwnerships)]
#[derive(Debug, Clone, Default, Serialize)]
pub struct Ownerships {
    /// Each outcome, in the order the `Uuid`s were asked for.
    outcomes: Vec<OwnershipOutcome>,
}

#[lazyffi(export = rola_daemon_)]
impl Ownerships {
    /// How many outcomes the batch answered.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.outcomes.len()
    }

    /// The outcome at `index`, or null past the end.
    #[must_use]
    pub fn at(&self, index: usize) -> Option<OwnershipOutcome> {
        self.outcomes.get(index).cloned()
    }
}

impl From<Vec<Ownership>> for Ownerships {
    fn from(outcomes: Vec<Ownership>) -> Self {
        Self {
            outcomes: outcomes.into_iter().map(OwnershipOutcome::from).collect(),
        }
    }
}

/// One outcome of an ownership request, as a C caller reads it.
///
/// # FFI
///
/// A `RolaDaemonOwnershipOutcome *` the caller releases with `free_rola_daemon_ownership_outcome`. `kind` says which
/// outcome it was, and `owner` is the account named: the holder it now has, or the other account
/// that holds it and refused the change. `owner` is empty when the outcome names nobody.
#[lazyffi(export = RolaDaemonOwnershipOutcome)]
#[derive(Debug, Clone, Serialize)]
pub struct OwnershipOutcome {
    /// Which outcome the request reached.
    kind: OwnershipKind,
    /// The account the outcome names, empty when it names none.
    owner: String,
}

/// Which outcome an ownership request reached.
#[lazyffi(export = RolaDaemonOwnershipKind)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OwnershipKind {
    /// The entry is now held by the account `owner` names, or by nobody when it is empty.
    Owner,
    /// The Vault holds no entry by that `Uuid`.
    Missing,
    /// Another account holds it, and `owner` names it.
    HeldBy,
}

#[lazyffi(export = rola_daemon_)]
impl OwnershipOutcome {
    /// Which outcome the request reached.
    #[must_use]
    pub const fn kind(&self) -> OwnershipKind {
        self.kind
    }

    /// The account the outcome names, or an empty string when it names none.
    ///
    /// # FFI
    ///
    /// The caller releases it with `free_string`.
    #[must_use]
    pub fn owner(&self) -> String {
        self.owner.clone()
    }
}

impl From<Ownership> for OwnershipOutcome {
    fn from(outcome: Ownership) -> Self {
        match outcome {
            Ownership::Owner(owner) => Self {
                kind: OwnershipKind::Owner,
                owner: owner.unwrap_or_default(),
            },
            Ownership::Missing => Self {
                kind: OwnershipKind::Missing,
                owner: String::new(),
            },
            Ownership::HeldBy(owner) => Self {
                kind: OwnershipKind::HeldBy,
                owner,
            },
        }
    }
}

impl Ownerships {
    /// The outcomes as the action made them, for a caller inside Rust.
    #[must_use]
    pub fn outcomes(&self) -> Vec<Ownership> {
        self.outcomes
            .iter()
            .map(OwnershipOutcome::outcome)
            .collect()
    }
}

impl OwnershipOutcome {
    /// The outcome as the action made it, for a caller inside Rust.
    #[must_use]
    pub fn outcome(&self) -> Ownership {
        match self.kind {
            OwnershipKind::Owner if self.owner.is_empty() => Ownership::Owner(None),
            OwnershipKind::Owner => Ownership::Owner(Some(self.owner.clone())),
            OwnershipKind::Missing => Ownership::Missing,
            OwnershipKind::HeldBy => Ownership::HeldBy(self.owner.clone()),
        }
    }
}

/// The Vault's own Layout, made if the Vault has not one yet.
///
/// Which Vault that is follows from where this runs: an action served by a Vault works on the
/// Vault's Layout, and a Workspace side has none, so a context that is not a Vault is not one an
/// ownership change can run on.
///
/// A Layout that could not be opened is [`ActionError::LocalFile`] when the operating system
/// refused a file, naming the directory it is kept in: the path is what a reader acts on, and a
/// failure that says "access is denied" and nothing else says nothing they can go and look at.
///
/// This is the one door a Vault-side action opens the Layout by, which is what makes it the place a
/// layout that has grown too long a history is folded back down: what an open replays is paid by
/// every action, and paying it forever is what turns a log kept on purpose into a log nobody can
/// afford.
pub(crate) fn local_layout(ctx: &ActionContext<'_>) -> Result<Layout, ActionError> {
    let vault = ctx
        .current_vault()
        .into_inner()
        .ok_or(ActionError::MissingValue)?;

    let dir: PathBuf = vault
        .get_root()
        .join(VAULT_LAYOUT_DIR)
        .components()
        .collect();

    let layout = vault.layout().map_err(|error| match error {
        LayoutError::Io(source) => ActionError::LocalFile(IoError::new(
            source.kind().into(),
            format!("`{}`: {source}", dir.display()),
        )),
        other => ActionError::Store(format!("`{}`: {other}", dir.display())),
    })?;

    compact_if_stale(&layout);

    Ok(layout)
}

/// Folds a layout's log into its snapshots when the log has grown past what reading it costs.
///
/// A failure here is left to the next action rather than failing this one: a compaction is
/// maintenance the action did not ask for, and what a bad one costs is an open that replays what it
/// could not fold, the change that follows is still the change that was asked for. What it may not
/// do is fail where the action would otherwise succeed, which is why nothing is returned.
fn compact_if_stale(layout: &Layout) {
    let sizes = layout.sizes();
    let stale = sizes.logs > COMPACT_AT.max(sizes.snapshots.saturating_mul(LOG_PER_SNAPSHOT));

    if stale {
        // The layout is held for the whole of this by every shard's own lock, so a concurrent action
        // waiting on a shard waits for that shard's compaction and not for all sixteen of them.
        let _ = layout.compact();
    }
}

/// The path the side this action runs on names `id` by, when it names one.
fn local_path(ctx: &ActionContext<'_>, id: Uuid) -> Option<String> {
    let layout = if ctx.is_vault() {
        ctx.current_vault().into_inner()?.layout().ok()?
    } else {
        ctx.current_workspace()
            .into_inner()?
            .layout_if_there()
            .ok()??
    };

    layout.path_of(id).map(|path| path.as_str().to_owned())
}

/// Says what became of each ownership change, on the side the action runs on.
fn log_ownership(ctx: &ActionContext<'_>, ids: &[String], outcomes: &[Ownership], word: &str) {
    for (named, outcome) in ids.iter().zip(outcomes) {
        if !matches!(outcome, Ownership::Owner(_)) {
            continue;
        }

        let path = Uuid::parse_str(named.trim())
            .ok()
            .and_then(|id| local_path(ctx, id))
            .unwrap_or_else(|| named.clone());

        info!(target: "rola::daemon", "{word} `{path}`.");
    }
}

/// Runs one ownership change per `Uuid`, all over the one session.
///
/// The whole list crosses at once rather than one `Uuid` per exchange: the Workspace already holds
/// it, and the changes are written by one batch, so the Vault has to make every decision before it
/// writes any of them, a `Uuid` read between two writes would be read from a layout a commit is
/// part of the way through. What comes back is one outcome per `Uuid`, in the order they were named.
///
/// Which change it is is `decide`'s to make, as it was for one entry: it is handed the batch the
/// changes are collected in, so what it reads is the layout as the changes already collected leave
/// it, and what it writes is written once with the rest. The two actions that use this differ in
/// nothing else.
///
/// What the bar is called crosses with the input rather than being written here: the words for it
/// belong to whoever asked the run for them, and this crate holds none of its own.
///
/// # Errors
///
/// Returns [`ActionError::MissingValue`] if the Vault holds no member to act as,
/// [`ActionError::Codec`] if an input, a `Uuid` or an outcome will not cross,
/// [`ActionError::Store`] if the Vault's Layout could not be written, and whatever the exchange
/// fails with.
pub(crate) async fn ownership_batch(
    ctx: &mut ActionContext<'_>,
    input: OnlyWorkspace<OwnershipChange>,
    word: &str,
    decide: impl Fn(&mut Batch<'_>, Uuid, &str) -> Result<Ownership, ActionError>,
) -> Result<Vec<Ownership>, ActionError> {
    // What to change is the words the bar is drawn under and the `Uuid`s, both the caller's: the
    // Workspace holds them and the Vault is told the list as one value.
    let OwnershipChange { name, uuids: ids } = input.into_inner().unwrap_or_default();

    // The `Uuid`s cross up whole: both ends come out holding the same list rather than counting it
    // out one entry at a time.
    let announced = ctx
        .is_workspace()
        .then(|| ids.encode())
        .transpose()
        .map_err(codec_failed)?;
    let arrived = carry_blob(ctx, Side::Vault, announced.clone()).await?;
    let ids =
        Vec::<String>::decode(arrived.or(announced).unwrap_or_default()).map_err(codec_failed)?;

    // Which account this runs as is the Vault's to say: the session was established as a member, and
    // a name the caller sent would be one the Vault cannot hold itself to. The Workspace side holds no
    // member at all, which is what the guard leaves alone.
    let me = ctx
        .get_member()
        .into_inner()
        .map_or_default(|member| member.name());

    if ctx.is_vault() && me.is_empty() {
        return Err(ActionError::MissingValue);
    }

    let count = u64::try_from(ids.len()).unwrap_or(u64::MAX);
    let mut task = ctx.progress().begin(name, Some(count));

    if ctx.is_vault() {
        let layout = local_layout(ctx)?;
        let (outcomes, written) = decide_all(&layout, &ids, &me, &decide);

        // What came of the write crosses before what came of each entry does: an outcome the Vault
        // could not write down is not an outcome, and the Workspace has to hear that before it
        // changes the copy it keeps. A write that failed says why, so the reason is the same one the
        // caller is told; a write that succeeded says nothing.
        let said = match &written {
            Ok(()) => Vec::new(),
            Err(error) => error.to_string().into_bytes(),
        };
        carry_blob(ctx, Side::Workspace, Some(said)).await?;

        written?;
        log_ownership(ctx, &ids, &outcomes, word);

        let encoded = outcomes.encode().map_err(codec_failed)?;
        carry_blob(ctx, Side::Workspace, Some(encoded)).await?;
        task.advance_by(count);

        Ok(outcomes)
    } else {
        let said = carry_blob(ctx, Side::Workspace, None)
            .await?
            .unwrap_or_default();
        if !said.is_empty() {
            return Err(ActionError::Store(
                String::from_utf8_lossy(&said).into_owned(),
            ));
        }

        let bytes = carry_blob(ctx, Side::Workspace, None)
            .await?
            .unwrap_or_default();
        let outcomes = Vec::<Ownership>::decode(bytes).map_err(codec_failed)?;
        log_ownership(ctx, &ids, &outcomes, word);
        task.advance_by(count);

        Ok(outcomes)
    }
}

/// Runs `decide` for every `Uuid` of `ids` against one batch, and commits it once.
///
/// A `decide` that fails part of the way through is not a reason to lose what it decided before
/// that: each of those is a change the single-entry calls would have written already, and a batch is
/// not a transaction. What it came to is handed back beside the error, so the caller can commit the
/// changes that were made and then say what stopped the rest.
fn decide_all(
    layout: &Layout,
    ids: &[String],
    me: &str,
    decide: &impl Fn(&mut Batch<'_>, Uuid, &str) -> Result<Ownership, ActionError>,
) -> (Vec<Ownership>, Result<(), ActionError>) {
    let mut batch = layout.batch();
    let mut outcomes = Vec::with_capacity(ids.len());
    let mut broken = None;

    for named in ids {
        let Ok(id) = Uuid::parse_str(named.trim()) else {
            broken = Some(codec_failed("the uuid does not read"));
            break;
        };

        match decide(&mut batch, id, me) {
            Ok(outcome) => outcomes.push(outcome),
            Err(error) => {
                broken = Some(error);
                break;
            }
        }
    }

    let written = batch
        .commit()
        .map_err(|error| ActionError::Store(error.to_string()));

    (outcomes, broken.map_or(written, Err))
}

/// Runs `write` against `layout` as one batch, so what it changes is written once per shard.
///
/// It is the shape every Vault-side write takes, one entry or a thousand: a change on its own reads
/// what others have written and flushes a write to the shard it names, and a batch reads that once
/// and flushes once per shard its changes fall in. What a writer may read while it writes is the
/// layout as the changes before it leave it, which is what [`Batch`] answers.
pub(crate) fn batched<Output>(
    layout: &Layout,
    write: impl FnOnce(&mut Batch<'_>) -> Result<Output, ActionError>,
) -> Result<Output, ActionError> {
    let mut batch = layout.batch();
    let output = write(&mut batch)?;
    batch
        .commit()
        .map_err(|error| ActionError::Store(error.to_string()))?;

    Ok(output)
}

/// Names the entry `id` as held by `owner`, refusing when another account holds it.
///
/// What is rewritten is the whole of what the Layout keeps for the entry, since that is what a
/// Layout's log holds: the version and what it says are read back as they were and written
/// unchanged, so naming an owner changes nothing else about the entry.
///
/// What it writes is a change of `batch`, which is committed with whatever else the run collected,
/// see [`ownership_batch`]. The entry it reads is the batch's, so a `Uuid` the run named twice is
/// decided against the first change rather than against what the layout held before it.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn take(batch: &mut Batch<'_>, id: Uuid, owner: &str) -> Result<Ownership, ActionError> {
    let Some(data) = batch.entry(id) else {
        return Ok(Ownership::Missing);
    };

    if let Some(held) = data.owner()
        && held != owner
    {
        return Ok(Ownership::HeldBy(held.to_owned()));
    }

    batch
        .update_entry(id, data.renewed(Some(owner.to_owned()), data.version()))
        .map_err(|error| ActionError::Store(error.to_string()))?;

    Ok(Ownership::Owner(Some(owner.to_owned())))
}

/// Removes the name of whoever holds the entry `id`, refusing when it is another account's.
///
/// Naming no owner for an entry nobody holds is nothing to write, so it is answered as the
/// success it is rather than as a change: a run that lets go of what it no longer holds has
/// done what it asked.
///
/// What it writes is a change of `batch`, as [`take`] does.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn giveup(
    batch: &mut Batch<'_>,
    id: Uuid,
    owner: &str,
) -> Result<Ownership, ActionError> {
    let Some(data) = batch.entry(id) else {
        return Ok(Ownership::Missing);
    };

    match data.owner() {
        Some(held) if held != owner => Ok(Ownership::HeldBy(held.to_owned())),
        None => Ok(Ownership::Owner(None)),
        Some(_) => {
            batch
                .update_entry(id, data.renewed(None, data.version()))
                .map_err(|error| ActionError::Store(error.to_string()))?;

            Ok(Ownership::Owner(None))
        }
    }
}

/// What became of a request to move a path in the Vault's Layout.
///
/// A move is how a file is located and how it is deprecated: the Workspace reads which of the outcomes
/// came back to know whether the Layout it keeps a copy of is to be changed with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PathMove {
    /// The entry is now at the path it was moved to.
    Moved,
    /// The Vault's Layout names nothing at the path that was to move.
    Missing,
    /// The path it was to move to already names something.
    Taken,
    /// A path is not one a remote Layout may name.
    Malformed,
}

/// Moves whatever is at `from` to `to`.
///
/// Who may move is the account's that can write the Vault's Layout at all: a move changes where an
/// entry is, not who holds it, so requiring the holder made locating a file someone else's to do and
/// made the answer depend on a reading that another writer could change between the read and the
/// write. What is decided here is only about the Layout as `batch` leaves it.
///
/// Two moves racing are left as the Layout's log leaves them: whichever wrote last is the path the
/// entry has, since a Layout holds no reservation for a path that is only going to be moved. A
/// caller that reads a path and then moves it may find something else there, which is answered as
/// [`PathMove::Taken`] rather than overwritten.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn move_remote(
    batch: &mut Batch<'_>,
    from: &str,
    to: &str,
) -> Result<PathMove, ActionError> {
    let (Ok(from), Ok(to)) = (LayoutPath::new(from), LayoutPath::new(to)) else {
        return Ok(PathMove::Malformed);
    };

    if !is_remote_path(&to) {
        return Ok(PathMove::Malformed);
    }

    if batch.id_of(&from).is_none() {
        return Ok(PathMove::Missing);
    }
    if batch.id_of(&to).is_some() {
        return Ok(PathMove::Taken);
    }

    batch
        .move_path(&from, &to)
        .map_err(|error| ActionError::Store(error.to_string()))?;

    Ok(PathMove::Moved)
}

/// Whether `path` is one a remote Layout may name.
///
/// A path whose first component is `@` is a marker path: it says what state the file is in rather
/// than where it belongs, so only the markers this design names may follow the `@`, and something
/// has to be under them. A path that starts anywhere else is a located path, and is left alone.
fn is_remote_path(path: &LayoutPath) -> bool {
    let mut components = path.as_str().split('/');

    if components.next() != Some("@") {
        return true;
    }

    components
        .next()
        .is_some_and(|marker| MARKERS.contains(&marker))
        && components.next().is_some()
}

/// What an encodable payload that will not cross means to an action.
pub(crate) fn codec_failed(error: impl std::fmt::Display) -> ActionError {
    ActionError::Codec(BincodeError::new(error.to_string()))
}

/// What became of a request to write an entry of the Vault's Layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryWrite {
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
    /// A path, a `Uuid`, or a version is not one this can read.
    Malformed,
}

/// What became of a request to take an entry out of the Vault's Layout.
///
/// It is told apart from [`EntryWrite`] because what it answers is a loss rather than a write: an
/// entry that was removed is one no path names any more, and a caller that reads it as a write would
/// have nothing to say about what is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryRemove {
    /// The Vault's Layout no longer holds the entry, or names a path for it.
    Removed,
    /// The Vault's Layout names nothing at that path, or holds no entry by it.
    Missing,
    /// The account does not hold the entry and does not administrate the Vault.
    Refused {
        /// The account that holds it, when one does.
        owner: Option<String>,
    },
    /// A path is not one a remote Layout may name.
    Malformed,
}

/// Takes the entry the path names out of the Vault's Layout, path and all.
///
/// Removing is not a move: a move keeps what is at the path and changes where it is, while this is
/// the entry going. The content the entry's version names stays in the store, and the version and
/// the objects under it stay in the index, what is removed is the Vault's Layout naming it, which
/// is what makes it a file of the Vault's at all.
///
/// Who may remove is the account that holds it, or one that administrates the Vault: an entry is a
/// thing an account holds, and taking it away is a change of who holds what, the shape of change
/// [`set_remote`] refuses across accounts already.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn remove_remote(
    layout: &Layout,
    path: &str,
    me: &str,
    admin: bool,
) -> Result<EntryRemove, ActionError> {
    let Ok(path) = LayoutPath::new(path) else {
        return Ok(EntryRemove::Malformed);
    };

    if !is_remote_path(&path) {
        return Ok(EntryRemove::Malformed);
    }

    let Some(id) = layout.id_of(&path) else {
        return Ok(EntryRemove::Missing);
    };
    let Some(data) = layout.entry(id) else {
        return Ok(EntryRemove::Missing);
    };

    if !admin && data.owner() != Some(me) {
        return Ok(EntryRemove::Refused {
            owner: data.owner().map(str::to_owned),
        });
    }

    batched(layout, |batch| {
        batch
            .remove_entry(id)
            .map_err(|error| ActionError::Store(error.to_string()))
    })?;

    Ok(EntryRemove::Removed)
}

/// Runs one write against the Vault, carrying the input there and the outcome back.
///
/// Which write it is is `decide`'s to make: it is handed the Vault's Layout, what crossed, the
/// name of the account the session was established as, and whether that account administrates the
/// Vault. Neither of the last two is taken from the caller. What it writes it writes through
/// [`batched`], so one write and a run's thousand are the same shape.
///
/// # Errors
///
/// Returns [`ActionError::MissingValue`] if the Vault holds no member to act as,
/// [`ActionError::Codec`] if the input or the outcome will not cross, and whatever the exchange
/// fails with.
pub(crate) async fn remote_write<Input>(
    ctx: &mut ActionContext<'_>,
    input: OnlyWorkspace<Input>,
    decide: impl FnOnce(&Layout, Input, &str, bool) -> Result<EntryWrite, ActionError>,
) -> Result<EntryWrite, ActionError>
where
    Input: rorolala_protocol::Encodable + Send + Sync + 'static,
{
    remote_transact(ctx, input, decide).await
}

/// Runs one exchange against the Vault: the input there, the answer of `decide` back.
///
/// It is [`remote_write`] with the answer left to the caller, so an action that writes more than
/// one thing, a sync's batch, carries them all in one exchange rather than one connection and
/// handshake per entry.
///
/// # Errors
///
/// Returns [`ActionError::MissingValue`] if the Vault holds no member to act as,
/// [`ActionError::Codec`] if the input or the answer will not cross, and whatever the exchange
/// fails with.
pub(crate) async fn remote_transact<Input, Output>(
    ctx: &mut ActionContext<'_>,
    input: OnlyWorkspace<Input>,
    decide: impl FnOnce(&Layout, Input, &str, bool) -> Result<Output, ActionError>,
) -> Result<Output, ActionError>
where
    Input: rorolala_protocol::Encodable + Send + Sync + 'static,
    Output: rorolala_protocol::Encodable + Send + Sync + 'static,
{
    let here = input.into_inner();
    let to_vault = here
        .as_ref()
        .map(rorolala_protocol::Encodable::encode)
        .transpose()
        .map_err(codec_failed)?;
    let arrived = carry_blob(ctx, Side::Vault, to_vault.clone()).await?;
    let bytes = arrived.or(to_vault).unwrap_or_default();
    let crossed = Input::decode(bytes).map_err(codec_failed)?;

    let outcome = if ctx.is_vault() {
        let me = ctx
            .get_member()
            .into_inner()
            .map(|member| member.name())
            .ok_or(ActionError::MissingValue)?;
        let admin = ctx
            .current_vault_config()
            .into_inner()
            .is_some_and(|config| config.auth_config().is_admin(&me));

        Some(decide(&local_layout(ctx)?, crossed, &me, admin)?)
    } else {
        None
    };

    let mine = outcome
        .as_ref()
        .map(rorolala_protocol::Encodable::encode)
        .transpose()
        .map_err(codec_failed)?;
    let arrived = carry_blob(ctx, Side::Workspace, mine.clone()).await?;
    let bytes = arrived.or(mine).unwrap_or_default();

    if ctx.is_vault() {
        // UNWRAP: the answer above was made on exactly this side.
        Ok(outcome.unwrap())
    } else {
        Output::decode(bytes).map_err(codec_failed)
    }
}

/// Creates an entry of the Vault's Layout at the name the caller gives, held by the account that
/// asks.
///
/// The name is the caller's to choose, and is the path the work tracks the file at: the Vault's
/// Layout names a first submission where the work holds it. When that path is free it is that path,
/// and when it is taken the caller disambiguates it, so two files submitted under one name are still
/// two paths. A marker path is still a name an entry may be made under, since what an older run
/// submitted under `@/new/` has to stay readable and movable.
///
/// The entry and the path that names it are made as one change rather than two: a create that was
/// cut in half would leave an entry no path names or a path naming no entry, and a layout holds
/// neither as anything but a `rola layout` reading of its orphans.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn create_remote(
    batch: &mut Batch<'_>,
    path: &str,
    uuid: &str,
    version: &str,
    kind: &str,
    owner: &str,
) -> Result<EntryWrite, ActionError> {
    let Ok(path) = LayoutPath::new(path) else {
        return Ok(EntryWrite::Malformed);
    };
    let Ok(id) = Uuid::parse_str(uuid.trim()) else {
        return Ok(EntryWrite::Malformed);
    };
    let Ok(version) = Key::from_str(version.trim()) else {
        return Ok(EntryWrite::Malformed);
    };

    if !is_remote_path(&path) {
        return Ok(EntryWrite::Malformed);
    }
    if batch.entry(id).is_some() {
        return Ok(EntryWrite::Exists);
    }
    if batch.names(&path) {
        return Ok(EntryWrite::Taken);
    }

    let kind = match kind {
        "tree" => EntryKind::Tree,
        _ => EntryKind::File,
    };

    batch
        .create_file(
            id,
            MutableData::new(Some(owner.to_owned()), *version.digest(), String::new())
                .with_kind(kind),
            &path,
        )
        .map_err(|error| ActionError::Store(error.to_string()))?;

    Ok(EntryWrite::Written)
}

/// Sets the version an entry of the Vault's Layout is at, leaving its path and holder alone.
///
/// # Errors
///
/// Returns [`ActionError::Store`] if the change could not be made.
pub(crate) fn set_remote(
    batch: &mut Batch<'_>,
    uuid: &str,
    version: &str,
    me: &str,
    admin: bool,
) -> Result<EntryWrite, ActionError> {
    let Ok(id) = Uuid::parse_str(uuid.trim()) else {
        return Ok(EntryWrite::Malformed);
    };
    let Ok(version) = Key::from_str(version.trim()) else {
        return Ok(EntryWrite::Malformed);
    };

    let Some(data) = batch.entry(id) else {
        return Ok(EntryWrite::Missing);
    };
    if !admin && data.owner() != Some(me) {
        return Ok(EntryWrite::Refused);
    }

    batch
        .update_entry(
            id,
            data.renewed(data.owner().map(str::to_owned), *version.digest()),
        )
        .map_err(|error| ActionError::Store(error.to_string()))?;

    Ok(EntryWrite::Written)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use std::str::FromStr as _;

    use rorolala_layout::{Batch, Layout, LayoutPath, MutableData};
    use rorolala_storage::Key;

    use super::{
        EntryRemove, EntryWrite, Ownership, PathMove, create_remote, giveup, move_remote,
        remove_remote, set_remote, take,
    };

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-layout-remote-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Runs `write` against `layout` as one batch, as an action does, and commits what it collected.
    fn batched<T>(layout: &Layout, write: impl FnOnce(&mut Batch<'_>) -> T) -> T {
        let mut batch = layout.batch();
        let output = write(&mut batch);
        batch.commit().unwrap();

        output
    }

    /// A Layout holding one entry nobody owns.
    fn held(label: &str) -> (Layout, uuid::Uuid) {
        let layout = Layout::open(scratch(label)).unwrap();
        let id = uuid::Uuid::from_u128(1);
        layout
            .create_entry(id, MutableData::new(None, [1; 32], "x".to_owned()))
            .unwrap();

        (layout, id)
    }

    #[test]
    fn an_entry_nobody_holds_is_taken_and_let_go_of() {
        let (layout, id) = held("take");

        assert_eq!(
            batched(&layout, |batch| take(batch, id, "alice")).unwrap(),
            Ownership::Owner(Some("alice".to_owned()))
        );
        // The version and what the entry says are not what an ownership change touches.
        let data = layout.entry(id).unwrap();
        assert_eq!(data.owner(), Some("alice"));
        assert_eq!(data.version(), [1; 32]);
        assert_eq!(data.description(), "x");

        assert_eq!(
            batched(&layout, |batch| giveup(batch, id, "alice")).unwrap(),
            Ownership::Owner(None)
        );
        assert_eq!(layout.entry(id).unwrap().owner(), None);

        // Letting go of what nobody holds is already what was asked for.
        assert_eq!(
            batched(&layout, |batch| giveup(batch, id, "alice")).unwrap(),
            Ownership::Owner(None)
        );
    }

    #[test]
    fn an_entry_another_account_holds_is_left_alone() {
        let (layout, id) = held("held");

        batched(&layout, |batch| take(batch, id, "alice")).unwrap();

        assert_eq!(
            batched(&layout, |batch| take(batch, id, "bob")).unwrap(),
            Ownership::HeldBy("alice".to_owned())
        );
        assert_eq!(
            batched(&layout, |batch| giveup(batch, id, "bob")).unwrap(),
            Ownership::HeldBy("alice".to_owned())
        );

        // Neither refusal changed it.
        assert_eq!(layout.entry(id).unwrap().owner(), Some("alice"));
    }

    #[test]
    fn an_entry_the_layout_does_not_hold_is_reported_missing() {
        let (layout, _) = held("missing");

        assert_eq!(
            batched(&layout, |batch| take(
                batch,
                uuid::Uuid::from_u128(9),
                "alice"
            ))
            .unwrap(),
            Ownership::Missing
        );
        assert_eq!(
            batched(&layout, |batch| giveup(
                batch,
                uuid::Uuid::from_u128(9),
                "alice"
            ))
            .unwrap(),
            Ownership::Missing
        );
    }

    /// A Layout holding one entry at a marker path, held by `owner`.
    fn at(label: &str, path: &str, owner: Option<&str>) -> (Layout, uuid::Uuid) {
        let layout = Layout::open(scratch(label)).unwrap();
        let id = uuid::Uuid::from_u128(2);
        layout
            .create_entry(
                id,
                MutableData::new(owner.map(str::to_owned), [2; 32], String::new()),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(path).unwrap(), id)
            .unwrap();

        (layout, id)
    }

    #[test]
    fn a_path_is_moved_by_any_account_that_may_write_the_layout() {
        let (layout, id) = at(
            "move-holder",
            "@/new/临时文件/模型.fbx@a1b2c3",
            Some("alice"),
        );

        // A move changes where an entry is, not who holds it: an account that holds neither the
        // entry nor the Vault may make one.
        assert_eq!(
            batched(&layout, |batch| move_remote(
                batch,
                "@/new/临时文件/模型.fbx@a1b2c3",
                "Models/model.fbx",
            ))
            .unwrap(),
            PathMove::Moved
        );
        assert_eq!(
            layout.id_of(&LayoutPath::new("Models/model.fbx").unwrap()),
            Some(id)
        );
        assert!(
            layout
                .id_of(&LayoutPath::new("@/new/临时文件/模型.fbx@a1b2c3").unwrap())
                .is_none()
        );
        // The holder is not the move's to change.
        assert_eq!(layout.entry(id).unwrap().owner(), Some("alice"));

        // A path moved under the deprecated marker is a move like any other.
        let (other, other_id) = at("move-deprecate", "@/new/a.psd@d4e5f6", Some("bob"));
        assert_eq!(
            batched(&other, |batch| move_remote(
                batch,
                "@/new/a.psd@d4e5f6",
                "@/removed/a.psd",
            ))
            .unwrap(),
            PathMove::Moved
        );
        assert_eq!(
            other.id_of(&LayoutPath::new("@/removed/a.psd").unwrap()),
            Some(other_id)
        );
    }

    #[test]
    fn a_move_that_cannot_be_made_says_which_way() {
        let (layout, _) = at("move-missing", "@/new/a.psd@d4e5f6", Some("alice"));

        // Nothing is at the path that was to move.
        assert_eq!(
            batched(&layout, |batch| move_remote(
                batch,
                "nowhere/a.psd",
                "Models/a.psd",
            ))
            .unwrap(),
            PathMove::Missing
        );

        // The path it was to move to already names something.
        assert_eq!(
            batched(&layout, |batch| move_remote(
                batch,
                "@/new/a.psd@d4e5f6",
                "@/new/a.psd@d4e5f6",
            ))
            .unwrap(),
            PathMove::Taken
        );

        // `@` is reserved for the two markers this design names, and a marker names a state
        // rather than a place, so something has to be under it.
        for refused in ["@/archive/a.psd", "@/new", "@/removed"] {
            assert_eq!(
                batched(&layout, |batch| move_remote(
                    batch,
                    "@/new/a.psd@d4e5f6",
                    refused,
                ))
                .unwrap(),
                PathMove::Malformed,
                "{refused}"
            );
        }
    }

    #[test]
    fn a_new_entry_is_made_at_the_name_it_is_given_and_is_held_by_its_creator() {
        let layout = Layout::open(scratch("create")).unwrap();
        let id = uuid::Uuid::from_u128(3);
        let version = "11".repeat(32);

        assert_eq!(
            batched(&layout, |batch| create_remote(
                batch,
                "art/hero@abc1234.psd",
                &id.to_string(),
                &version,
                "file",
                "alice"
            ))
            .unwrap(),
            EntryWrite::Written
        );
        assert_eq!(layout.entry(id).unwrap().owner(), Some("alice"));
        assert_eq!(
            layout.id_of(&LayoutPath::new("art/hero@abc1234.psd").unwrap()),
            Some(id)
        );

        // The same `Uuid` again, and a path already taken, are told apart from a write.
        assert_eq!(
            batched(&layout, |batch| create_remote(
                batch,
                "art/other@abc1234.psd",
                &id.to_string(),
                &version,
                "file",
                "alice"
            ))
            .unwrap(),
            EntryWrite::Exists
        );
        assert_eq!(
            batched(&layout, |batch| create_remote(
                batch,
                "art/hero@abc1234.psd",
                &uuid::Uuid::from_u128(4).to_string(),
                &version,
                "file",
                "alice"
            ))
            .unwrap(),
            EntryWrite::Taken
        );

        // A marker path is still a name an entry may be made under: what an older run submitted
        // under `@/new/` has to stay readable.
        assert_eq!(
            batched(&layout, |batch| create_remote(
                batch,
                "@/new/old.psd",
                &uuid::Uuid::from_u128(5).to_string(),
                &version,
                "file",
                "alice"
            ))
            .unwrap(),
            EntryWrite::Written
        );

        // A marker path this design does not name is not one, and neither is a marker with
        // nothing under it.
        for refused in ["@/archive/a.psd", "@/new", "@/removed"] {
            assert_eq!(
                batched(&layout, |batch| create_remote(
                    batch,
                    refused,
                    &uuid::Uuid::from_u128(6).to_string(),
                    &version,
                    "file",
                    "alice"
                ))
                .unwrap(),
                EntryWrite::Malformed,
                "{refused}"
            );
        }
    }

    #[test]
    fn a_version_is_set_by_the_holder_and_left_by_others() {
        let (layout, id) = at("set", "@/new/a.psd@d4e5f6", Some("alice"));
        let version = "22".repeat(32);

        assert_eq!(
            batched(&layout, |batch| set_remote(
                batch,
                &id.to_string(),
                &version,
                "bob",
                false
            ))
            .unwrap(),
            EntryWrite::Refused
        );
        assert_eq!(
            batched(&layout, |batch| set_remote(
                batch,
                &id.to_string(),
                &version,
                "alice",
                false
            ))
            .unwrap(),
            EntryWrite::Written
        );
        assert_eq!(
            layout.entry(id).unwrap().version(),
            *Key::from_str(&version).unwrap().digest()
        );

        // A version change touches neither the holder nor the path, and an administrator may
        // make one it does not hold.
        assert_eq!(layout.entry(id).unwrap().owner(), Some("alice"));
        assert_eq!(
            layout.id_of(&LayoutPath::new("@/new/a.psd@d4e5f6").unwrap()),
            Some(id)
        );
        assert_eq!(
            batched(&layout, |batch| set_remote(
                batch,
                &id.to_string(),
                &version,
                "carol",
                true
            ))
            .unwrap(),
            EntryWrite::Written
        );

        // A `Uuid` the Layout does not hold is missing.
        assert_eq!(
            batched(&layout, |batch| set_remote(
                batch,
                &uuid::Uuid::from_u128(9).to_string(),
                &version,
                "alice",
                false
            ))
            .unwrap(),
            EntryWrite::Missing
        );
    }

    /// The entry a path names is the holder's to take away, and with it the path.
    #[test]
    fn an_entry_is_removed_by_the_account_that_holds_it() {
        let (layout, id) = at("remove-holder", "@/new/a.psd@d4e5f6", Some("alice"));

        assert_eq!(
            remove_remote(&layout, "@/new/a.psd@d4e5f6", "alice", false).unwrap(),
            EntryRemove::Removed
        );
        assert!(layout.entry(id).is_none());
        assert!(
            layout
                .id_of(&LayoutPath::new("@/new/a.psd@d4e5f6").unwrap())
                .is_none()
        );

        // What was removed is gone from a reading of the Layout as well, which is what another open
        // sees: the removal was written, not only held in the batch.
        let again = Layout::open(layout.dir()).expect("the same Layout");
        assert!(again.entry(id).is_none());
    }

    /// An entry another account holds is left alone, and one that is nobody's is not a holder's to
    /// take away either.
    #[test]
    fn an_entry_another_account_holds_is_not_removed() {
        let (layout, id) = at("remove-held", "@/new/a.psd@d4e5f6", Some("alice"));

        assert_eq!(
            remove_remote(&layout, "@/new/a.psd@d4e5f6", "bob", false).unwrap(),
            EntryRemove::Refused {
                owner: Some("alice".to_owned())
            }
        );
        assert_eq!(layout.entry(id).unwrap().owner(), Some("alice"));

        // An entry nobody holds is no account's to remove without administrating the Vault.
        let (unnamed, unnamed_id) = at("remove-unheld", "b.psd", None);
        assert_eq!(
            remove_remote(&unnamed, "b.psd", "alice", false).unwrap(),
            EntryRemove::Refused { owner: None }
        );
        assert!(unnamed.entry(unnamed_id).is_some());
    }

    /// An administrator may remove what another account holds, as it may set it.
    #[test]
    fn an_admin_removes_what_another_account_holds() {
        let (layout, id) = at("remove-admin", "c.psd", Some("alice"));

        assert_eq!(
            remove_remote(&layout, "c.psd", "carol", true).unwrap(),
            EntryRemove::Removed
        );
        assert!(layout.entry(id).is_none());

        // The same is true of an entry nobody holds.
        let (unnamed, unnamed_id) = at("remove-admin-unheld", "d.psd", None);
        assert_eq!(
            remove_remote(&unnamed, "d.psd", "carol", true).unwrap(),
            EntryRemove::Removed
        );
        assert!(unnamed.entry(unnamed_id).is_none());
    }

    /// A path nothing is at is answered as missing rather than as a removal that happened.
    #[test]
    fn a_removal_that_cannot_be_made_says_which_way() {
        let (layout, _) = at("remove-missing", "@/new/a.psd@d4e5f6", Some("alice"));

        assert_eq!(
            remove_remote(&layout, "nowhere/a.psd", "alice", false).unwrap(),
            EntryRemove::Missing
        );

        // @ is reserved for the markers this design names, and a marker names a state rather
        // than a place, so a path under none of them is not one a remote Layout may name.
        for refused in ["@/archive/a.psd", "@/new", "@/removed"] {
            assert_eq!(
                remove_remote(&layout, refused, "alice", false).unwrap(),
                EntryRemove::Malformed,
                "{refused}"
            );
        }
    }
}
