//! The plan `rola sync` makes: what the Layout being worked in and the Vault it tracks each hold,
//! and what is to move between them.
//!
//! The plan is read off three things: the Layout being worked in, the copy of the Vault's Layout a
//! fetch brings here, and the index below both. A `Uuid` only one side holds is a creation or a
//! file to bring in; one both hold is compared by version, along the chain the index keeps, to say
//! which side is ahead. Ownership is read from the Vault's copy, since the Vault is where it is
//! kept, and a file changed here is read off the working tree, since that is what a pull would
//! overwrite.

use std::collections::{BTreeSet, HashMap};

use crate::auth::Account;
use crate::daemon::{FetchLayoutRequest, action_fetch_layout};
use crate::layout::{EntryKind, Layout, LayoutPath};
use crate::protocol::VaultAddress;
use crate::storage::{Blake3Hash, Key, StorageSet};
use crate::tree::{
    MAX_DEPTH, Positions, TreeReader, TreeStructure, pinned_positions, read_structure,
};
use crate::tree_refs::{self, RefName};
use crate::vcs::{VCSIndex, VCSIndexObject, VCSIndexReadingError, Version};
use crate::workspace::Workspace;
use crate::workspace_analyze::tree_diff_modified;
use crate::write::layout::cached_copy;
use crate::write::progress::WriteProgress;
use crate::write::request::{Common, Reached, WriteCommon};
use crate::write::{Cancellation, WriteError};
use log::trace;
use rorolala_errors::Failure as _;
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::Locate as _;
use rorolala_utils_progress::Progress;
use serde::{Deserialize, Serialize};

/// The marker a remote path carries when the Vault has deprecated the file.
const REMOVED_PREFIX: &str = "@/removed/";

/// The name the Vault's Layout is to give a `Uuid` only this Layout holds.
///
/// It is the path the file is tracked under here, so the Vault's Layout names a first submission
/// where the work holds it rather than in a staging area of the Vault's own. When that name is
/// taken, the parent, the stem, the `Uuid` in short form, and the extension: `art/hero.psd` becomes
/// `art/hero@1a2b3c4.psd`. The short form grows a character at a time while even that name is taken,
/// so two files submitted under one path stay two names, the whole `Uuid` last, which no
/// `Uuid`-carrying name can share.
///
/// `None` when even the whole `Uuid` leaves the name taken, which cannot happen for a real one.
fn create_remote_path(
    local_path: &LayoutPath,
    uuid: &str,
    taken: impl Fn(&LayoutPath) -> bool,
) -> Option<String> {
    let clean = LayoutPath::new(local_path.as_str()).ok()?;
    if !taken(&clean) {
        return Some(clean.as_str().to_owned());
    }

    let (parent, file) = split_parent(local_path.as_str());
    let (stem, extension) = split_extension(file);
    let plain: String = uuid.chars().filter(|c| *c != '-').collect();

    for length in plain.len().min(7)..=plain.len() {
        let short = &plain[..length];
        let candidate = if parent.is_empty() {
            format!("{stem}@{short}{extension}")
        } else {
            format!("{parent}/{stem}@{short}{extension}")
        };

        let Ok(named) = LayoutPath::new(&candidate) else {
            continue;
        };
        if !taken(&named) {
            return Some(named.as_str().to_owned());
        }
    }

    None
}

/// `text` split into its parent and its last component; the parent is empty at the root.
fn split_parent(text: &str) -> (&str, &str) {
    text.rfind('/')
        .map_or(("", text), |at| (&text[..at], &text[at + 1..]))
}

/// A file name split at its last `.` into the stem and the extension, dot included.
///
/// `a.png` is `("a", ".png")` and `a.pkg.tar.zst` is `("a.pkg.tar", ".zst")`. A name with no dot, or
/// one whose only dot leads it, has no extension: `.gitignore` is all stem.
fn split_extension(file: &str) -> (&str, &str) {
    match file.rfind('.') {
        Some(at) if at > 0 => file.split_at(at),
        _ => (file, ""),
    }
}

/// How far a run is to go.
///
/// # FFI
///
/// A `RolaWriteDirection` the caller fills, one `tag` naming which way content may move.
#[lazyffi(export = RolaWriteDirection)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Only what this Layout holds goes up.
    Up,
    /// Only what the Vault holds comes down.
    Down,
    /// Both directions.
    #[default]
    Both,
}

/// Which entries a run may move back to a version below the Vault's.
///
/// A rewind is a direction of its own rather than a stronger `--force`: what it publishes is the
/// version the default sync would pull down. It is named apart from [`Direction`] because it is one
/// answer to a direction rather than a narrowing of one: a run may send what it is ahead on and move
/// one entry back in the same pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Rewind {
    /// Nothing is moved back, which is what a run that said nothing gets.
    #[default]
    Off,
    /// Every entry this account holds whose local version is proven below the Vault's.
    Every,
    /// The one path named, when its local version is proven below the Vault's.
    ///
    /// The path is the one this Layout names it by. An entry only the Vault names has no local
    /// version to send, so no path of the Vault's own can move anything back.
    Only(LayoutPath),
}

impl Rewind {
    /// Whether `path` is the entry this names, or every entry when it names them all.
    ///
    /// A root tree has no path of its own, so it is named by the empty path that `.` parses to.
    fn names(&self, path: Option<&LayoutPath>) -> bool {
        match self {
            Self::Off => false,
            Self::Every => true,
            Self::Only(named) => path == Some(named),
        }
    }
}

/// What a plan means to do with one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Only this Layout names it, so it goes up as an entry of the Vault's Layout.
    Create,
    /// The Vault is behind and this account holds it, so the newer version goes up.
    Send,
    /// This Layout is behind, so the Vault's version comes down.
    Receive,
    /// This Layout is behind, and the run was told to publish its version over the Vault's, so the
    /// Vault's entry moves back. No content moves: the version below the Vault's is already there.
    Rewind,
    /// The two moved apart, so only `--force` may send this one.
    Diverged,
    /// The Vault holds it and this account does not, so it is not sent.
    Refused,
    /// Bringing the Vault's version down would overwrite a file changed here.
    Blocked,
    /// The Vault holds a `Uuid` this Layout does not; `bring` is what brings one.
    RemoteOnly,
    /// The two name it as different things, a file and a tree, so neither side may take it.
    #[serde(rename = "kind_mismatch")]
    Mismatched,
    /// A position inside a tree pins a version or content the local index or store does not hold.
    Ungrounded,
    /// Both are at the version the Vault holds.
    UpToDate,
}

impl Kind {
    /// The word a plan reports the entry by, in the spelling the C caller reads.
    const fn word(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Send => "send",
            Self::Receive => "receive",
            Self::Rewind => "rewind",
            Self::Diverged => "diverged",
            Self::Refused => "refused",
            Self::Blocked => "blocked",
            Self::RemoteOnly => "remote_only",
            Self::Mismatched => "kind_mismatch",
            Self::Ungrounded => "ungrounded",
            Self::UpToDate => "up_to_date",
        }
    }

    /// The kind a plan's word names, or nothing when it names none this build writes.
    pub(crate) fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "create" => Self::Create,
            "send" => Self::Send,
            "receive" => Self::Receive,
            "rewind" => Self::Rewind,
            "diverged" => Self::Diverged,
            "refused" => Self::Refused,
            "blocked" => Self::Blocked,
            "remote_only" => Self::RemoteOnly,
            "kind_mismatch" => Self::Mismatched,
            "ungrounded" => Self::Ungrounded,
            "up_to_date" => Self::UpToDate,
            _ => return None,
        })
    }
}

/// What a plan means to do with one position inside a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionKind {
    /// The position is new in this tree version.
    Create,
    /// The position pins a newer version than the Vault's copy of the tree did.
    Advance,
    /// The position pins the same version, with a different record.
    Metadata,
    /// The position is gone from this tree version.
    Remove,
    /// The Vault holds the position and this account does not, so it is not sent.
    Refused,
    /// The pinned version moved apart from the Vault's, so only `--force` may send it.
    Diverged,
    /// A position this tree pins is missing from the local index or store.
    Ungrounded,
}

impl PositionKind {
    /// The word a plan reports the position by, in the spelling the JSON and the C caller read.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Advance => "advance",
            Self::Metadata => "metadata",
            Self::Remove => "remove",
            Self::Refused => "refused",
            Self::Diverged => "diverged",
            Self::Ungrounded => "ungrounded",
        }
    }

    /// The kind a plan's word names, or nothing when it names none this build writes.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "create" => Self::Create,
            "advance" => Self::Advance,
            "metadata" => Self::Metadata,
            "remove" => Self::Remove,
            "refused" => Self::Refused,
            "diverged" => Self::Diverged,
            "ungrounded" => Self::Ungrounded,
            _ => return None,
        })
    }
}

/// One position inside a tree that the plan says something about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionMove {
    /// The path the position is at, tree-root relative.
    pub path: String,
    /// The `Uuid` the position follows.
    pub uuid: String,
    /// The version this Layout pins, as hex, when the position stands here.
    pub local_version: Option<String>,
    /// The version the Vault's copy of the tree pins, as hex, when it stood there.
    pub remote_version: Option<String>,
    /// What the plan means to do with the position.
    pub kind: PositionKind,
}

/// One entry the plan speaks about.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// The `Uuid` it is known by.
    pub uuid: String,
    /// The path this Layout names it by, when it names one.
    pub local_path: Option<String>,
    /// The path the Vault's Layout names it by, when it names one.
    pub remote_path: Option<String>,
    /// The name the Vault's Layout is to give it, when this would create one.
    pub planned_path: Option<String>,
    /// The version this Layout is at, as hex.
    pub local_version: Option<String>,
    /// The version the Vault is at, as hex.
    pub remote_version: Option<String>,
    /// The account the Vault names as its holder.
    pub owner: Option<String>,
    /// Whether the Vault has moved it under `@/removed/`.
    pub deprecated: bool,
    /// What the entry is, a file or a tree, as the Layout names it.
    pub item_kind: Option<&'static str>,
    /// Whether the file this Layout names has been changed in the tree.
    pub modified: bool,
    /// What the plan means to do with it.
    pub kind: Kind,
    /// The changes inside the tree's positions, in path order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<PositionMove>,
}

/// What a run is to do.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The Layout being worked in.
    pub layout: String,
    /// The Vault it tracks.
    pub vault: String,
    /// Whether the run was told to change history rather than refuse.
    pub forced: bool,
    /// What is to move, in path order.
    pub entries: Vec<Entry>,
    /// How many entries both sides already hold at the same version.
    pub up_to_date: usize,
}

/// Builds the plan for `local` beside `remote`, both read against `index` and the tree under
/// `workspace`.
///
/// `rewind` says which entries may be published over the Vault's rather than pulled down, and is
/// [`Rewind::Off`] for a run that said nothing, which is what keeps the default sync one way.
///
/// # Errors
///
/// Returns [`WriteError::Layout`] when the tree or a Layout cannot be read,
/// [`WriteError::Internal`] when the index cannot be read, and [`WriteError::Cancelled`] when
/// `cancellation` was set before the plan or between two of its entries.
// The plan reads through the Workspace, both Layouts, the index and the caller's flags, and its
// callers hold exactly those; grouping them into a struct here would only move the same list.
#[allow(
    clippy::too_many_arguments,
    reason = "the plan reads through the Workspace, both Layouts, the index and the caller's flags, which every caller holds side by side"
)]
pub async fn plan(
    workspace: &Workspace,
    local: &Layout,
    remote: &Layout,
    index: &VCSIndex,
    store: Option<&StorageSet>,
    me: &str,
    direction: Direction,
    forced: bool,
    rewind: Rewind,
    cancellation: &Cancellation,
) -> Result<Plan, WriteError> {
    // A run asked to stop before it began reads nothing: the tree and the index below are the
    // work, and doing it for a run nobody waits for is work for nothing.
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    // A sync moves content between entries the Layouts name; what the tree gained and nobody
    // recorded is not synced, so only the tracked files whose stamp changed or that the cache has
    // not seen are read, and the whole tree is not walked for untracked work or moves.
    let modified: BTreeSet<LayoutPath> = tree_diff_modified(local, workspace)
        .map_err(|error| WriteError::Layout {
            reason: error.to_string(),
        })?
        .into_iter()
        .collect();
    let root_name = tree_refs::current(workspace.get_root()).map_err(|error| WriteError::Tree {
        reason: error.to_string(),
    })?;

    let (mut entries, up_to_date) = local_entries(
        local,
        remote,
        &mut Relations::new(index, cancellation),
        me,
        direction,
        rewind,
        &modified,
        root_name.as_ref(),
        store,
        cancellation,
    )
    .await?;
    entries.extend(remote_only(local, remote, direction, cancellation)?);

    entries.sort_by(|left, right| {
        left.local_path
            .cmp(&right.local_path)
            .then_with(|| left.remote_path.cmp(&right.remote_path))
            .then_with(|| left.uuid.cmp(&right.uuid))
    });

    Ok(Plan {
        layout: layout_name(local),
        vault: String::new(),
        forced,
        entries,
        up_to_date,
    })
}

/// The name the Layout a plan is made in goes by.
pub(crate) fn layout_name(local: &Layout) -> String {
    local
        .dir()
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// The failure a plan reports when a read under it falls short.
const fn failed(reason: String) -> WriteError {
    WriteError::Internal { reason }
}

/// What is to be done with one `Uuid` both Layouts hold, once the chain below it is read.
///
/// A run that named the entry may publish this side's version over the Vault's, so the chain is
/// asked whether this side is really below it: the relation alone answers that the Vault is ahead
/// or that the Vault's version is not here to compare, and only the first may be overwritten.
///
/// # Errors
///
/// Returns [`WriteError::Internal`] when the index cannot be read, and [`WriteError::Cancelled`]
/// when `cancellation` was set between two steps of the walk.
#[allow(
    clippy::too_many_arguments,
    reason = "the decision reads the two versions, the holder, the account, the rewind, the path and the change, each of which the caller already holds"
)]
async fn held_kind(
    relations: &mut Relations<'_>,
    local_version: &[u8; 32],
    remote_version: &[u8; 32],
    owner: Option<&str>,
    me: &str,
    rewind: &Rewind,
    path: Option<&LayoutPath>,
    changed: bool,
) -> Result<Kind, WriteError> {
    if local_version == remote_version {
        return Ok(Kind::UpToDate);
    }

    let named = rewind.names(path);
    let relation = relations.relation(local_version, remote_version).await?;
    let below = named
        && relation.is_remote_ahead()
        && relations.descends(remote_version, local_version).await?;
    let kind = decide(local_version, remote_version, owner, me, relation, below);

    // An entry named by its path that this account does not hold is said to be another account's
    // rather than pulled down: the run pointed at that one entry, and what it asked is not this. A
    // run that named every entry is not about one of them, so an entry it may not move back comes
    // down as it would have without the flag. A file changed here is refused either way, since the
    // record would then name a version the file does not hold.
    Ok(match kind {
        Kind::Receive | Kind::Rewind if changed => Kind::Blocked,
        Kind::Receive if named && matches!(rewind, Rewind::Only(_)) => Kind::Refused,
        other => other,
    })
}

/// What this Layout holds, read against the Vault's copy and the index.
///
/// `modified` is the set of paths the tree has changed, so an entry the Vault is ahead on and that
/// was changed here is [`Kind::Blocked`] rather than [`Kind::Receive`]: bringing the Vault's
/// version down would overwrite the change, and moving the Vault's entry back would leave the record
/// naming a version the file does not hold, which is a state only `track` may make.
///
/// `rewind` says which entries the run may move back. An entry it names is asked one more question,
/// whether this side's version is proven to be on the chain under the Vault's, because a relation
/// that could not be read is not a version this run may publish.
///
/// # Errors
///
/// Returns [`WriteError::Internal`] when the index cannot be read, and [`WriteError::Cancelled`]
/// when `cancellation` was set between two entries.
#[allow(
    clippy::too_many_arguments,
    reason = "the plan reads both Layouts, the relations, the account, the direction, the rewind, the changes, the root name, the store and the stop"
)]
#[allow(
    clippy::too_many_lines,
    reason = "the plan reads each entry with its path, change and position moves in one pass"
)]
async fn local_entries(
    local: &Layout,
    remote: &Layout,
    relations: &mut Relations<'_>,
    me: &str,
    direction: Direction,
    rewind: Rewind,
    modified: &BTreeSet<LayoutPath>,
    root_name: Option<&RefName>,
    store: Option<&StorageSet>,
    cancellation: &Cancellation,
) -> Result<(Vec<Entry>, usize), WriteError> {
    let mut entries = Vec::new();
    let mut up_to_date = 0;

    for (id, data) in local.entries() {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let local_path = local.path_of(id);
        let changed = local_path
            .as_ref()
            .is_some_and(|path| modified.contains(path));

        let Some(held) = remote.entry(id) else {
            if kept(Kind::Create, direction) {
                let uuid = id.to_string();
                let planned_path = if data.kind() == EntryKind::Tree
                    && local_path.as_ref().is_some_and(LayoutPath::is_root)
                {
                    // A root tree has no path of its own, so the name it waits under is what the
                    // Vault receives it as. Without that name there is nothing to create it under,
                    // and the apply says so rather than skipping it silently.
                    root_name.and_then(|name| {
                        let name = LayoutPath::new(name.as_str()).ok()?;

                        create_remote_path(&name, &uuid, |candidate| {
                            remote.id_of(candidate).is_some()
                        })
                    })
                } else {
                    local_path.as_ref().and_then(|path| {
                        create_remote_path(path, &uuid, |candidate| {
                            remote.id_of(candidate).is_some()
                        })
                    })
                };

                let (positions, position_kind) = if data.kind() == EntryKind::Tree {
                    position_moves(relations, remote, me, store, &data.version(), None).await?
                } else {
                    (Vec::new(), None)
                };

                entries.push(Entry {
                    uuid,
                    local_path: local_path.map(|path| path.as_str().to_owned()),
                    remote_path: None,
                    planned_path,
                    local_version: Some(hex(data.version())),
                    remote_version: None,
                    owner: None,
                    deprecated: false,
                    item_kind: Some(kind_name(data.kind())),
                    modified: changed,
                    kind: position_kind.unwrap_or(Kind::Create),
                    positions,
                });
            }

            continue;
        };

        let remote_path = remote.path_of(id);
        let deprecated = remote_path
            .as_ref()
            .is_some_and(|path| path.as_str().starts_with(REMOVED_PREFIX));

        let kind = held_kind(
            relations,
            &data.version(),
            &held.version(),
            held.owner(),
            me,
            &rewind,
            local_path.as_ref(),
            changed,
        )
        .await?;

        // A path the two name as different things is not one either side may take: a file and a tree
        // are not two shapes of one thing, and a transfer would write one over the other.
        let kind = if data.kind() == held.kind() {
            kind
        } else {
            Kind::Mismatched
        };

        trace!(
            target: "rola::sync",
            "{}: {} at {}",
            id,
            kind.word(),
            local_path.as_ref().map_or("-", |path| path.as_str())
        );

        if kind == Kind::UpToDate {
            up_to_date += 1;

            continue;
        }
        if !kept(kind, direction) {
            continue;
        }

        let (positions, position_kind) =
            if data.kind() == EntryKind::Tree && matches!(kind, Kind::Send | Kind::Diverged) {
                position_moves(
                    relations,
                    remote,
                    me,
                    store,
                    &data.version(),
                    Some(&held.version()),
                )
                .await?
            } else {
                (Vec::new(), None)
            };

        entries.push(Entry {
            uuid: id.to_string(),
            local_path: local_path.map(|path| path.as_str().to_owned()),
            remote_path: remote_path.map(|path| path.as_str().to_owned()),
            planned_path: None,
            local_version: Some(hex(data.version())),
            remote_version: Some(hex(held.version())),
            owner: held.owner().map(str::to_owned),
            deprecated,
            item_kind: Some(kind_name(data.kind())),
            modified: changed,
            kind: position_kind.unwrap_or(kind),
            positions,
        });
    }

    Ok((entries, up_to_date))
}

/// The changes a tree's positions hold between the old tree version and this one, and the kind
/// the tree entry takes because of them.
///
/// `old_version` is the Vault's tree version when the two Layouts both hold the entry, and `None`
/// for a tree the Vault does not hold yet. A remote tree whose structure cannot be read here is
/// read as holding no positions: the run is about to publish this side's tree, and an old copy
/// nobody can read names no pin to compare against.
///
/// The checks run in the order a refusal is strongest: the local closure, the holder of each
/// position, then the version relation. The tree's kind is the one its positions demand, in the
/// same order of precedence, or `None` when every position is ordinary and the entry keeps the
/// kind the plan gave it.
///
/// # Errors
///
/// Returns [`WriteError::Internal`] when the index or the store cannot be read, and
/// [`WriteError::Cancelled`] when `cancellation` was set between two positions.
#[allow(
    clippy::too_many_lines,
    reason = "the walk compares both tree structures, checks closure, holder and version for each position and builds the moves in one pass"
)]
async fn position_moves(
    relations: &mut Relations<'_>,
    remote: &Layout,
    me: &str,
    store: Option<&StorageSet>,
    local_version: &Blake3Hash,
    old_version: Option<&Blake3Hash>,
) -> Result<(Vec<PositionMove>, Option<Kind>), WriteError> {
    let Some(store) = store else {
        // A tree version whose store is not here cannot be grounded: the Vault would refuse the
        // same version, so the plan refuses it first.
        return Ok((Vec::new(), Some(Kind::Ungrounded)));
    };
    let index = relations.index;
    let Ok(local_structure) = read_structure(index, store, local_version).await else {
        // A structure that does not read names no position to send, and a tree that cannot be
        // read is no tree this run may publish.
        return Ok((Vec::new(), Some(Kind::Ungrounded)));
    };
    let old_structure = match old_version {
        Some(version) => read_structure(index, store, version).await.ok(),
        None => None,
    };

    let local_positions = pinned_positions(store, &local_structure).await;
    let old_positions = match &old_structure {
        Some(structure) => pinned_positions(store, structure).await,
        None => Positions::empty(),
    };
    let mut paths: BTreeSet<String> = position_paths(store, &local_structure)
        .await
        .into_iter()
        .collect();
    if let Some(structure) = &old_structure {
        paths.extend(position_paths(store, structure).await);
    }

    let tree_grounded = rorolala_tree::grounded(index, store, local_version)
        .await
        .map_err(failed)?
        .is_none();

    let mut moves = Vec::new();

    for path in paths {
        if relations.cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let old = old_positions.record(&path);
        let new = local_positions.record(&path);

        let Some(record) = new else {
            if let Some(old) = old {
                moves.push(PositionMove {
                    path,
                    uuid: old.id().to_string(),
                    local_version: None,
                    remote_version: Some(hex(old.version())),
                    kind: PositionKind::Remove,
                });
            }

            continue;
        };

        let (old_pin, mut kind) = match old {
            None => (None, PositionKind::Create),
            Some(old) if old == record => {
                // An unchanged position is no move, unless what it pins is not grounded here: the
                // tree cannot be published then, and naming the position says what to repair.
                if !tree_grounded
                    && rorolala_tree::grounded(index, store, &record.version())
                        .await
                        .map_err(failed)?
                        .is_some()
                {
                    moves.push(PositionMove {
                        path,
                        uuid: record.id().to_string(),
                        local_version: Some(hex(record.version())),
                        remote_version: Some(hex(old.version())),
                        kind: PositionKind::Ungrounded,
                    });
                }

                continue;
            }
            Some(old) if old.id() == record.id() && old.version() == record.version() => {
                (Some(old), PositionKind::Metadata)
            }
            Some(old) if old.id() == record.id() => (Some(old), PositionKind::Advance),
            Some(old) => {
                // Another identity now stands where the old position was: the old one is gone and
                // the new one is created.
                moves.push(PositionMove {
                    path: path.clone(),
                    uuid: old.id().to_string(),
                    local_version: None,
                    remote_version: Some(hex(old.version())),
                    kind: PositionKind::Remove,
                });
                (None, PositionKind::Create)
            }
        };

        if !tree_grounded
            && rorolala_tree::grounded(index, store, &record.version())
                .await
                .map_err(failed)?
                .is_some()
        {
            kind = PositionKind::Ungrounded;
        }

        let holder_allows = remote.entry(record.id()).map_or_else(
            || record.owner().is_none_or(|owner| owner == me),
            |data| data.owner() == Some(me),
        );
        if !holder_allows {
            kind = PositionKind::Refused;
        }

        if !matches!(kind, PositionKind::Ungrounded | PositionKind::Refused) {
            let old_pin_version = old_pin.map_or_else(
                || remote.entry(record.id()).map(|data| data.version()),
                |old| (old.version() != record.version()).then(|| old.version()),
            );
            if let Some(old_pin_version) = old_pin_version {
                let relation = relations
                    .relation(&record.version(), &old_pin_version)
                    .await?;
                if !matches!(relation, Relation::LocalAhead) {
                    kind = PositionKind::Diverged;
                }
            }
        }

        moves.push(PositionMove {
            path,
            uuid: record.id().to_string(),
            local_version: Some(hex(record.version())),
            remote_version: old_pin.map(|old| hex(old.version())),
            kind,
        });
    }

    let kind = if moves.iter().any(|m| m.kind == PositionKind::Refused) {
        Some(Kind::Refused)
    } else if !tree_grounded || moves.iter().any(|m| m.kind == PositionKind::Ungrounded) {
        Some(Kind::Ungrounded)
    } else if moves.iter().any(|m| m.kind == PositionKind::Diverged) {
        Some(Kind::Diverged)
    } else {
        None
    };

    Ok((moves, kind))
}

/// The paths of every position `structure` holds, positions inside pinned trees at their full
/// paths.
///
/// Only the paths are walked here: the records themselves come from [`pinned_positions`], which
/// reads the same pinned trees and guards against a projection reached twice.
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

/// The name of what a Layout entry is, as a plan says it.
const fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Tree => "tree",
    }
}

/// What the Vault holds and this Layout does not.
///
/// It is not the sync's to bring, a `Uuid` enters a Layout by `bring`, so these are named
/// rather than planned.
///
/// # Errors
///
/// Returns [`WriteError::Cancelled`] when `cancellation` was set between two entries.
fn remote_only(
    local: &Layout,
    remote: &Layout,
    direction: Direction,
    cancellation: &Cancellation,
) -> Result<Vec<Entry>, WriteError> {
    if !kept(Kind::RemoteOnly, direction) {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();

    for (id, data) in remote.entries() {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        if local.entry(id).is_some() {
            continue;
        }

        let remote_path = remote.path_of(id);
        let deprecated = remote_path
            .as_ref()
            .is_some_and(|path| path.as_str().starts_with(REMOVED_PREFIX));

        entries.push(Entry {
            uuid: id.to_string(),
            local_path: None,
            remote_path: remote_path.map(|path| path.as_str().to_owned()),
            planned_path: None,
            local_version: None,
            remote_version: Some(hex(data.version())),
            owner: data.owner().map(str::to_owned),
            deprecated,
            item_kind: Some(kind_name(data.kind())),
            modified: false,
            kind: Kind::RemoteOnly,
            positions: Vec::new(),
        });
    }

    Ok(entries)
}

/// Whether a plan for `direction` names this kind of action.
const fn kept(kind: Kind, direction: Direction) -> bool {
    match direction {
        Direction::Both => true,
        Direction::Up => matches!(
            kind,
            Kind::Create
                | Kind::Send
                | Kind::Rewind
                | Kind::Diverged
                | Kind::Refused
                | Kind::Mismatched
                | Kind::Ungrounded
        ),
        Direction::Down => matches!(
            kind,
            Kind::Receive | Kind::Blocked | Kind::RemoteOnly | Kind::Mismatched
        ),
    }
}

/// What to do with one `Uuid` both Layouts hold, once the versions are known.
///
/// `below` is whether this Layout's version was proven to be on the chain under the Vault's. Only a
/// proven one may be published over the Vault's, so an entry whose relation could not be read is
/// pulled down as it always was rather than overwriting what this side cannot compare.
fn decide(
    local_version: &[u8; 32],
    remote_version: &[u8; 32],
    owner: Option<&str>,
    me: &str,
    relation: Relation,
    below: bool,
) -> Kind {
    if local_version == remote_version {
        return Kind::UpToDate;
    }

    match relation {
        Relation::LocalAhead => {
            if owner == Some(me) {
                Kind::Send
            } else {
                Kind::Refused
            }
        }
        Relation::RemoteAhead => {
            if below && owner == Some(me) {
                Kind::Rewind
            } else {
                Kind::Receive
            }
        }
        Relation::Apart => {
            if owner == Some(me) {
                Kind::Diverged
            } else {
                Kind::Refused
            }
        }
    }
}

/// How the version this Layout is at stands beside the Vault's.
#[derive(Clone, Copy)]
enum Relation {
    /// The Vault's version is on the chain below this one.
    LocalAhead,
    /// This version is on the chain below the Vault's, or the Vault's is not here to compare.
    RemoteAhead,
    /// Neither is below the other.
    Apart,
}

impl Relation {
    /// Whether the Vault's side is the one ahead or is unread, which is the only case a rewind
    /// could speak about.
    ///
    /// It is not the same question as whether this side's version is below the Vault's: that one is
    /// only answered by walking the chain, which is what the plan does for an entry it named.
    const fn is_remote_ahead(self) -> bool {
        matches!(self, Self::RemoteAhead)
    }
}

/// The relations between versions, read once and remembered for the whole plan.
///
/// A plan compares every entry both sides hold, and the chains those entries lie on share their
/// ancestors: a version read to walk one entry's chain lies below the next entry's as well. What
/// each read found is kept here, so a plan costs one index read per version rather than one per step
/// of every walk.
struct Relations<'a> {
    /// The index the versions are read from.
    index: &'a VCSIndex,

    /// The flag the caller sets to stop the walk.
    cancellation: &'a Cancellation,

    /// What the index holds under a version digest, or nothing when it holds none.
    versions: HashMap<Blake3Hash, Option<Version>>,

    /// The version below a version, its variant's base, or nothing when it is the root.
    parents: HashMap<Blake3Hash, Option<Blake3Hash>>,

    /// Whether one version is on the chain below another, by the pair of digests.
    below: HashMap<(Blake3Hash, Blake3Hash), bool>,
}

impl<'a> Relations<'a> {
    /// Reads relations against `index`, remembering nothing yet.
    fn new(index: &'a VCSIndex, cancellation: &'a Cancellation) -> Self {
        Self {
            index,
            cancellation,
            versions: HashMap::new(),
            parents: HashMap::new(),
            below: HashMap::new(),
        }
    }

    /// The version the index holds under `digest`, or nothing when it holds none.
    async fn version(&mut self, digest: &Blake3Hash) -> Result<Option<Version>, String> {
        if let Some(held) = self.versions.get(digest) {
            return Ok(held.clone());
        }

        let read = version(self.index, digest).await?;
        self.versions.insert(*digest, read.clone());

        Ok(read)
    }

    /// The version below `digest`, or nothing when it is the root or holds no version.
    async fn parent(&mut self, digest: &Blake3Hash) -> Result<Option<Blake3Hash>, String> {
        if let Some(held) = self.parents.get(digest) {
            return Ok(*held);
        }

        let parent = match self.version(digest).await? {
            Some(version) if !version.is_root() => Some(
                *read_variant(self.index, version.variant())
                    .await?
                    .base_version(),
            ),
            _ => None,
        };
        self.parents.insert(*digest, parent);

        Ok(parent)
    }

    /// Whether `ancestor` is on the chain below `descendant`.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Internal`] when the index cannot be read, and
    /// [`WriteError::Cancelled`] when `cancellation` was set between two steps of the walk.
    async fn descends(
        &mut self,
        descendant: &Blake3Hash,
        ancestor: &Blake3Hash,
    ) -> Result<bool, WriteError> {
        let key = (*descendant, *ancestor);
        if let Some(held) = self.below.get(&key) {
            return Ok(*held);
        }

        let mut at = *descendant;
        let below = loop {
            if self.cancellation.is_cancelled() {
                return Err(WriteError::Cancelled);
            }
            if at == *ancestor {
                break true;
            }
            match self.parent(&at).await.map_err(failed)? {
                Some(parent) => at = parent,
                None => break false,
            }
        };
        self.below.insert(key, below);

        Ok(below)
    }

    /// How the version this Layout is at stands beside the Vault's.
    ///
    /// A version the index does not hold is one this side never had, so it can only have come from
    /// elsewhere: the Vault is ahead. Both being here, the chain below each is walked to see whether
    /// the other is on it.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Internal`] when the index cannot be read, and
    /// [`WriteError::Cancelled`] when `cancellation` was set between two steps of the walk.
    async fn relation(
        &mut self,
        local_version: &Blake3Hash,
        remote_version: &Blake3Hash,
    ) -> Result<Relation, WriteError> {
        if self.version(local_version).await.map_err(failed)?.is_none() {
            return Ok(Relation::Apart);
        }
        if self
            .version(remote_version)
            .await
            .map_err(failed)?
            .is_none()
        {
            return Ok(Relation::RemoteAhead);
        }

        if self.descends(local_version, remote_version).await? {
            return Ok(Relation::LocalAhead);
        }
        if self.descends(remote_version, local_version).await? {
            return Ok(Relation::RemoteAhead);
        }

        Ok(Relation::Apart)
    }
}

/// The version the index holds under `digest`, or nothing when it holds none.
async fn version(index: &VCSIndex, digest: &[u8; 32]) -> Result<Option<Version>, String> {
    match index.read(Key::new(*digest)).await {
        Ok(VCSIndexObject::Version(version)) => Ok(Some(version)),
        Ok(_) | Err(VCSIndexReadingError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.reason()),
    }
}

/// The store key the version `digest` names, when the index holds the chain to it.
///
/// It is how a version is turned back into content: the version names a variant, and the variant
/// names what was stored. A version the index does not hold names nothing.
///
/// # Errors
///
/// Returns a message when the index could not be read.
pub async fn store_of(index: &VCSIndex, digest: &[u8; 32]) -> Result<Option<Key>, String> {
    let Some(version) = version(index, digest).await? else {
        return Ok(None);
    };

    match index.read(Key::new(*version.variant())).await {
        Ok(VCSIndexObject::Variant(variant)) => Ok(Some(Key::new(*variant.storage_hash()))),
        Ok(_) | Err(VCSIndexReadingError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.reason()),
    }
}

/// Every store key the chain from `head` back to its root names, head first.
///
/// A version is only a meaning once what it stored is in the store that names it, so what a run has
/// to carry for a version is not one content but the whole chain the version stands on. A run that
/// named only the top of a chain left every version below it a name in the Layout with no content
/// behind it: the version crossed, nothing it stored did, and nothing said so.
///
/// A tree version's storage key is its structure, and the structure names the description and every
/// file's content. `expand_all` asks for those on every version of the chain, which is what an upload
/// needs: a version below the head is exactly what a new Workspace reaches for when it moves a pointer
/// back. A pull expands only the head, because a version below it can ask for its inside when it is
/// reached, and fetching every tree's history to move one pointer would carry work nobody asked for.
///
/// A position inside a tree pins a version of its own, and the tree names that version as surely as
/// it names a file: its chain is walked here too, and a position that pins a tree walks the nodes and
/// the content its projection holds. One set of names answers the whole walk, so a position that
/// points back at a tree already seen names nothing new.
///
/// A version the index does not hold ends the walk, a chain the index cannot read is one it cannot
/// name content for, and guessing past it would name content no version is known to want.
///
/// # Errors
///
/// Returns a message when the index could not be read.
pub async fn chain_store_keys(
    index: &VCSIndex,
    head: &[u8; 32],
    store: Option<&StorageSet>,
    expand_all: bool,
) -> Result<Vec<Key>, String> {
    rorolala_tree::closure_store_keys(index, store, head, expand_all).await
}

/// The variant the index holds under `digest`.
async fn read_variant(
    index: &VCSIndex,
    digest: &Blake3Hash,
) -> Result<crate::vcs::Variant, String> {
    match index.read(Key::new(*digest)).await {
        Ok(VCSIndexObject::Variant(variant)) => Ok(variant),
        Ok(_) => Err(format!(
            "the index holds no variant {}",
            Key::new(*digest).hex()
        )),
        Err(error) => Err(error.reason()),
    }
}

/// A version as the hex a listing prints.
fn hex(digest: [u8; 32]) -> String {
    Key::new(digest).hex()
}

/// A sync asked for as one value, so a command line and a C caller fill the same request.
///
/// [`Common`] comes flattened, so the workspace, the account, the Vault, the offline flag, the
/// concurrency and the labels are the fields every write request carries. `direction`, `forced`,
/// `rewind_all`, `rewind_path`, `storage`, `index` and `layout` are the sync's own choices, and the
/// defaults are the ones a run that said nothing makes: both directions, a run that may not change
/// history, a run that moves nothing back, and every side moving.
///
/// `forced` is the sync's own gate. The shared `force` field is not read here, because what a sync
/// forces is a version whose chain moved apart rather than the gates the other workflows open.
///
/// `rewind_all` is carried on the request a C caller fills; `rewind_path` is the command line's
/// alone, since naming one path is not part of the request document and a caller that wants one
/// entry moved back asks for all and lets the plan name what may move.
// The struct is the command line's flags as a document, and each one is a switch a caller sets:
// folding them into a state machine would make the wire shape a program has to read harder, not
// easier, and the command line's own result struct is spelled the same way.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the request is the command's flags as a document, and each is a switch its caller sets"
)]
#[derive(Debug, Deserialize)]
pub struct SyncRequest {
    /// The fields every write request carries.
    #[serde(flatten)]
    pub(crate) common: Common,
    /// How far the run goes.
    #[serde(default)]
    pub(crate) direction: Direction,
    /// Whether a version whose chain moved apart may go up anyway.
    #[serde(default)]
    pub(crate) forced: bool,
    /// Whether every entry this account holds may be moved back to a version below the Vault's.
    #[serde(default)]
    pub(crate) rewind_all: bool,
    /// The one path that may be moved back, when the run names one rather than every entry.
    #[serde(default)]
    pub(crate) rewind_path: Option<String>,
    /// Whether the store moves.
    #[serde(default = "yes")]
    pub(crate) storage: bool,
    /// Whether the index moves.
    #[serde(default = "yes")]
    pub(crate) index: bool,
    /// Whether the Vault's Layout is read and written.
    #[serde(default = "yes")]
    pub(crate) layout: bool,
}

/// The default a side that a run may leave alone has.
const fn yes() -> bool {
    true
}

/// A sync a C caller asks for.
///
/// # FFI
///
/// A `RolaWriteSyncRequest` the caller fills. Every `const char *` is borrowed for the call and
/// released by the caller, so nothing here is freed when the call returns. `storage`, `index` and
/// `layout` say which sides move: a caller that fills them with true moves every side, which is
/// what the command line does when nothing is said, and a zeroed struct moves none of the three.
/// `rewind_all` asks to move back every entry the account holds whose local version is below the
/// Vault's; the plan names them as `rewind` and the run moves no content.
#[lazyffi(export = RolaWriteSyncRequest, input)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the request is the command's flags, and each is a switch its caller sets"
)]
#[derive(Debug, Clone)]
pub struct SyncInput {
    /// The fields every write request carries.
    pub common: WriteCommon,
    /// How far the run goes.
    pub direction: Direction,
    /// Whether a version whose chain moved apart may go up anyway.
    pub forced: bool,
    /// Whether the store moves.
    pub storage: bool,
    /// Whether the index moves.
    pub index: bool,
    /// Whether the Vault's Layout is read and written.
    pub layout: bool,
    /// Whether every entry this account holds may be moved back to a version below the Vault's.
    pub rewind_all: bool,
}

impl From<SyncInput> for SyncRequest {
    fn from(input: SyncInput) -> Self {
        Self {
            common: input.common.into(),
            direction: input.direction,
            forced: input.forced,
            rewind_all: input.rewind_all,
            // Naming one path is the command line's alone: a C caller asks for the whole rewind and
            // reads from the plan which entries are behind the Vault.
            rewind_path: None,
            storage: input.storage,
            index: input.index,
            layout: input.layout,
        }
    }
}

/// What a sync plan says, in the shape the C ABI hands it over.
///
/// It is the plan [`Plan`] carries, read together with the two sides the request may leave behind:
/// a plan names what is to move, and `index` and `storage` say whether the run that made it moves
/// the index and the store as well. `layout_read` is always true here, since a request that leaves
/// the Vault's Layout alone has no plan to answer with.
// The plan's shape is the command line's `--json` plan, where each side a run may leave alone is
// its own field; the four switches are the answer's contract, not a state a caller walks through.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the plan is the command line's JSON plan, where each side a run may leave alone is its own field"
)]
#[derive(Debug, Clone)]
pub struct SyncPlan {
    /// The Layout being worked in.
    pub layout: String,
    /// The Vault it tracks.
    pub vault: String,
    /// Whether the run was told to change history rather than refuse.
    pub forced: bool,
    /// What is to move, in path order.
    pub entries: Vec<Entry>,
    /// How many entries both sides already hold at the same version.
    pub up_to_date: usize,
    /// Whether the Vault's Layout was read.
    pub layout_read: bool,
    /// Whether the index is to move.
    pub index: bool,
    /// Whether the store is to move.
    pub storage: bool,
}

/// What a sync plan says, as the C ABI hands it over.
///
/// The plan a request answers with, read together with the two sides the request may leave behind:
/// a plan names what is to move, and `index` and `storage` say whether the run that made it moves
/// the index and the store as well.
///
/// # FFI
///
/// A `RolaWriteSyncPlan *` the caller releases with `free_rola_write_sync_plan`. `_layout`,
/// `_vault` and `_up_to_date` say what the plan is about, `_forced` whether it may change history,
/// `_layout_read`, `_index` and `_storage` which sides move, and `_entry_count` and `_entry_at`
/// name each entry, a `RolaWriteSyncEntry *` released with `free_rola_write_sync_entry`. Every
/// `char *` is released with `free_string`.
#[lazyffi(export = RolaWriteSyncPlan)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the plan's three sides are independent switches of the run, and a caller reads each on its own"
)]
#[derive(Debug, Clone, Default)]
pub struct WriteSyncPlan {
    /// The Layout being worked in.
    layout: String,
    /// The Vault it tracks.
    vault: String,
    /// Whether the run was told to change history rather than refuse.
    forced: bool,
    /// What is to move, in path order.
    entries: Vec<WriteSyncEntry>,
    /// How many entries both sides already hold at the same version.
    up_to_date: u64,
    /// Whether the Vault's Layout was read.
    layout_read: bool,
    /// Whether the index is to move.
    index: bool,
    /// Whether the store is to move.
    storage: bool,
}

impl WriteSyncPlan {
    /// The answer a plan is handed over as.
    fn of(plan: &SyncPlan) -> Self {
        Self {
            layout: plan.layout.clone(),
            vault: plan.vault.clone(),
            forced: plan.forced,
            entries: plan.entries.iter().map(WriteSyncEntry::of).collect(),
            up_to_date: u64::try_from(plan.up_to_date).unwrap_or(u64::MAX),
            layout_read: plan.layout_read,
            index: plan.index,
            storage: plan.storage,
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteSyncPlan {
    /// The Layout being worked in.
    #[must_use]
    pub fn layout(&self) -> String {
        self.layout.clone()
    }

    /// The Vault it tracks.
    #[must_use]
    pub fn vault(&self) -> String {
        self.vault.clone()
    }

    /// Whether the run was told to change history rather than refuse.
    #[must_use]
    pub const fn forced(&self) -> bool {
        self.forced
    }

    /// How many entries are to move.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// One entry that is to move, or null past the end.
    #[must_use]
    pub fn entry_at(&self, index: usize) -> Option<WriteSyncEntry> {
        self.entries.get(index).cloned()
    }

    /// How many entries both sides already hold at the same version.
    #[must_use]
    pub const fn up_to_date(&self) -> u64 {
        self.up_to_date
    }

    /// Whether the Vault's Layout was read.
    #[must_use]
    pub const fn layout_read(&self) -> bool {
        self.layout_read
    }

    /// Whether the index is to move.
    #[must_use]
    pub const fn index(&self) -> bool {
        self.index
    }

    /// Whether the store is to move.
    #[must_use]
    pub const fn storage(&self) -> bool {
        self.storage
    }
}

/// One entry a sync plan speaks about, as the C ABI hands it over.
///
/// Every path, version, owner and kind is an empty string when the plan names none, so a caller
/// that reads a field and finds nothing is told the plan said nothing rather than that it said
/// nothing exists.
///
/// # FFI
///
/// A `RolaWriteSyncEntry *` the caller releases with `free_rola_write_sync_entry`. `_uuid`,
/// `_local_path`, `_remote_path`, `_planned_path`, `_local_version`, `_remote_version`, `_owner`,
/// `_item_kind` and `_kind` each return a `char *` the caller releases with `free_string`, and
/// `_deprecated` and `_modified` say the two flags. `_position_count` and `_position_at` name each
/// position change the entry carries, a `RolaWriteSyncPosition *` released with
/// `free_rola_write_sync_position`.
#[lazyffi(export = RolaWriteSyncEntry)]
#[derive(Debug, Clone, Default)]
pub struct WriteSyncEntry {
    /// The `Uuid` it is known by.
    uuid: String,
    /// The path this Layout names it by, empty when it names none.
    local_path: String,
    /// The path the Vault's Layout names it by, empty when it names none.
    remote_path: String,
    /// The name the Vault's Layout is to give it, empty when this creates none.
    planned_path: String,
    /// The version this Layout is at, as hex, empty when it is at none.
    local_version: String,
    /// The version the Vault is at, as hex, empty when the Vault holds none.
    remote_version: String,
    /// The account the Vault names as its holder, empty when nobody holds it.
    owner: String,
    /// Whether the Vault has moved it under `@/removed/`.
    deprecated: bool,
    /// What the entry is, a file or a tree, empty when the plan names none.
    item_kind: String,
    /// Whether the file this Layout names has been changed in the tree.
    modified: bool,
    /// What the plan means to do with it.
    kind: String,
    /// The changes inside the tree's positions.
    positions: Vec<WriteSyncPosition>,
}

impl WriteSyncEntry {
    /// The answer one entry is handed over as.
    fn of(entry: &Entry) -> Self {
        Self {
            uuid: entry.uuid.clone(),
            local_path: entry.local_path.clone().unwrap_or_default(),
            remote_path: entry.remote_path.clone().unwrap_or_default(),
            planned_path: entry.planned_path.clone().unwrap_or_default(),
            local_version: entry.local_version.clone().unwrap_or_default(),
            remote_version: entry.remote_version.clone().unwrap_or_default(),
            owner: entry.owner.clone().unwrap_or_default(),
            deprecated: entry.deprecated,
            item_kind: entry.item_kind.unwrap_or_default().to_owned(),
            modified: entry.modified,
            kind: entry.kind.word().to_owned(),
            positions: entry.positions.iter().map(WriteSyncPosition::of).collect(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteSyncEntry {
    /// The `Uuid` it is known by.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.uuid.clone()
    }

    /// The path this Layout names it by, or an empty string when it names none.
    #[must_use]
    pub fn local_path(&self) -> String {
        self.local_path.clone()
    }

    /// The path the Vault's Layout names it by, or an empty string when it names none.
    #[must_use]
    pub fn remote_path(&self) -> String {
        self.remote_path.clone()
    }

    /// The name the Vault's Layout is to give it, or an empty string when this creates none.
    #[must_use]
    pub fn planned_path(&self) -> String {
        self.planned_path.clone()
    }

    /// The version this Layout is at, as hex, or an empty string when it is at none.
    #[must_use]
    pub fn local_version(&self) -> String {
        self.local_version.clone()
    }

    /// The version the Vault is at, as hex, or an empty string when the Vault holds none.
    #[must_use]
    pub fn remote_version(&self) -> String {
        self.remote_version.clone()
    }

    /// The account the Vault names as its holder, or an empty string when nobody holds it.
    #[must_use]
    pub fn owner(&self) -> String {
        self.owner.clone()
    }

    /// Whether the Vault has moved it under `@/removed/`.
    #[must_use]
    pub const fn deprecated(&self) -> bool {
        self.deprecated
    }

    /// What the entry is, a file or a tree, or an empty string when the plan names none.
    #[must_use]
    pub fn item_kind(&self) -> String {
        self.item_kind.clone()
    }

    /// Whether the file this Layout names has been changed in the tree.
    #[must_use]
    pub const fn modified(&self) -> bool {
        self.modified
    }

    /// What the plan means to do with it.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// How many positions the entry carries changes for.
    #[must_use]
    pub const fn position_count(&self) -> usize {
        self.positions.len()
    }

    /// One position the entry carries a change for, or null past the end.
    #[must_use]
    pub fn position_at(&self, index: usize) -> Option<WriteSyncPosition> {
        self.positions.get(index).cloned()
    }
}

/// One position inside a tree a sync plan speaks about, as the C ABI hands it over.
///
/// Every path, uuid and version is an empty string when the plan names none, so a caller that
/// reads a field and finds nothing is told the plan said nothing rather than that it said nothing
/// exists.
///
/// # FFI
///
/// A `RolaWriteSyncPosition *` the caller releases with `free_rola_write_sync_position`. `_path`,
/// `_uuid`, `_local_version`, `_remote_version` and `_kind` each return a `char *` the caller
/// releases with `free_string`.
#[lazyffi(export = RolaWriteSyncPosition)]
#[derive(Debug, Clone, Default)]
pub struct WriteSyncPosition {
    /// The path the position is at, tree-root relative, empty when the plan names none.
    path: String,
    /// The `Uuid` the position follows, empty when the plan names none.
    uuid: String,
    /// The version this Layout pins, as hex, empty when the position does not stand here.
    local_version: String,
    /// The version the Vault's copy of the tree pins, as hex, empty when it did not stand there.
    remote_version: String,
    /// What the plan means to do with the position.
    kind: String,
}

impl WriteSyncPosition {
    /// The answer one position is handed over as.
    fn of(position: &PositionMove) -> Self {
        Self {
            path: position.path.clone(),
            uuid: position.uuid.clone(),
            local_version: position.local_version.clone().unwrap_or_default(),
            remote_version: position.remote_version.clone().unwrap_or_default(),
            kind: position.kind.word().to_owned(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteSyncPosition {
    /// The path the position is at, tree-root relative, or an empty string when it names none.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The `Uuid` the position follows, or an empty string when it names none.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.uuid.clone()
    }

    /// The version this Layout pins, as hex, or an empty string when the position does not stand here.
    #[must_use]
    pub fn local_version(&self) -> String {
        self.local_version.clone()
    }

    /// The version the Vault's copy of the tree pins, as hex, or an empty string when it did not stand there.
    #[must_use]
    pub fn remote_version(&self) -> String {
        self.remote_version.clone()
    }

    /// What the plan means to do with the position.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }
}

/// What a request resolved to, and the plan it is about.
pub(crate) struct Prepared {
    /// The Workspace being worked in.
    pub(crate) workspace: Workspace,
    /// The Layout being worked in.
    pub(crate) layout: Layout,
    /// The Vault the request reaches for.
    pub(crate) reached: Reached,
    /// The account the run acts as.
    pub(crate) account: Account,
    /// Every Vault the Workspace knows, the one the run reaches for first.
    pub(crate) candidates: Vec<(String, VaultAddress)>,
    /// The index below both sides.
    pub(crate) index: VCSIndex,
    /// The store the content is written from, when the Workspace keeps one.
    pub(crate) store: Option<StorageSet>,
    /// The runtime the asynchronous exchanges are waited on.
    pub(crate) runtime: tokio::runtime::Runtime,
    /// The plan, or nothing when the request leaves the Vault's Layout alone.
    pub(crate) plan: Option<Plan>,
}

impl SyncRequest {
    /// The rewind the request names, as the plan reads it.
    ///
    /// A path that is not one a Layout may hold is refused before anything is planned: a run that
    /// named a path this cannot read would otherwise quieten into a run that named none, which moves
    /// nothing back and says nothing about why.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::InvalidPath`] when `rewind_path` is not a path a Layout may hold.
    fn rewind(&self) -> Result<Rewind, WriteError> {
        if self.rewind_all {
            return Ok(Rewind::Every);
        }

        self.rewind_path.as_deref().map_or(Ok(Rewind::Off), |text| {
            LayoutPath::new(text)
                .map(Rewind::Only)
                .map_err(|error| WriteError::InvalidPath {
                    path: text.to_owned(),
                    reason: error.to_string(),
                })
        })
    }

    /// Builds the plan the request is about.
    ///
    /// The order is the one a sync takes whichever caller asked for it: the Workspace, the Layout,
    /// the Vault, the account and the index are resolved, the Vault's Layout is fetched unless the
    /// run is offline, and the plan is read against the copy the fetch left. What the plan is made
    /// from is what the Vault holds now rather than a copy that may have gone stale, which is the
    /// reason the fetch is not the caller's step.
    ///
    /// `progress` is what the fetch says itself to, and `cancellation` is checked before the run
    /// reaches a Vault, after the fetch, and between two entries of the plan.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Precondition`] when the request leaves the Vault's Layout alone, since
    /// such a run has no plan to make, and when the Vault is named only by an address, since its
    /// Layout copy is kept under its name. Returns [`WriteError::NoWorkspace`],
    /// [`WriteError::NoLayout`], [`WriteError::NoTrack`], [`WriteError::NoAccount`] or
    /// [`WriteError::NoIndex`] when a part is missing, [`WriteError::Action`] when the fetch fails,
    /// [`WriteError::NotCached`] when no copy of the Vault's Layout is here, and
    /// [`WriteError::Layout`] or [`WriteError::Internal`] when the plan cannot be made, and
    /// [`WriteError::InvalidPath`] when a rewind names a path a Layout cannot hold.
    /// [`WriteError::Cancelled`] when `cancellation` was set before the run or between two of its
    /// steps.
    pub fn request_plan(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<SyncPlan, WriteError> {
        if !self.layout {
            return Err(WriteError::Precondition {
                what: "the sync plan".to_owned(),
                reason: "a run that leaves the Vault's Layout alone has none to make".to_owned(),
            });
        }

        let prepared = self.prepare(progress, cancellation, true)?;
        let Some(plan) = prepared.plan else {
            return Err(WriteError::Internal {
                reason: "the sync plan was not made".to_owned(),
            });
        };

        Ok(SyncPlan {
            layout: plan.layout,
            vault: plan.vault,
            forced: plan.forced,
            entries: plan.entries,
            up_to_date: plan.up_to_date,
            layout_read: true,
            index: self.index,
            storage: self.storage,
        })
    }

    /// Resolves every part a sync works through, and makes the plan when the request has one.
    ///
    /// A plan and an apply both begin here rather than each reading the parts its own way: an apply
    /// re-reads them because the Workspace may have changed since the plan was made, and a second
    /// reading written apart would be a second set of rules to keep right.
    ///
    /// `fetch` is what a plan asks for and an apply does not: an apply compares the plan it was
    /// handed with the work as it is now, and the copy the plan was just read from is new enough
    /// for that.
    ///
    /// # Errors
    ///
    /// Returns what [`request_plan`](Self::request_plan) names, without the refusal about a request
    /// that leaves the Vault's Layout alone: `plan` is `None` for such a request rather than a
    /// failure, so an apply can carry it out. Adds [`WriteError::InvalidPath`] when a rewind names a
    /// path a Layout cannot hold.
    pub(crate) fn prepare(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
        fetch: bool,
    ) -> Result<Prepared, WriteError> {
        // A run asked to stop before it began reaches nothing and reads nothing.
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let workspace = self.common.workspace()?;
        let layout = self.common.layout(&workspace)?;
        let reached = self.common.vault(&workspace)?;

        // The copy a plan is read against is kept under the Vault's name, so an address alone
        // names no copy and there would be nothing to read.
        if reached.name.is_empty() {
            return Err(WriteError::Precondition {
                what: "the Vault the sync reaches for".to_owned(),
                reason: "its Layout is kept under the Vault's name, and an address is not one"
                    .to_owned(),
            });
        }

        let account = self.common.account(&workspace)?;
        let candidates = self.common.candidates(&workspace)?;
        let index = self.common.index(&workspace)?;
        let store = self.common.store(&workspace).ok();
        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        let plan = if self.layout {
            // The fetch and the plan are the two steps a reader watches here, and the bar opens
            // before the exchange rather than after it, so it is on screen while the slow half is.
            let mut step = (fetch && !self.common.offline)
                .then(|| progress.begin(self.common.labels.fetching.clone(), Some(2)));

            if let Some(step) = &mut step {
                action_fetch_layout(
                    &workspace,
                    &account,
                    reached.address.to_string(),
                    &FetchLayoutRequest {
                        name: reached.name.clone(),
                    },
                )
                .map_err(|error| WriteError::Action {
                    reason: error.to_string(),
                })?;
                step.advance_by(1);
            }

            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled);
            }

            // The copy is the one the fetch left. A run that fetched nothing reads what is here,
            // and one that has none is told so rather than planned against nothing.
            let copy = cached_copy(&workspace, &reached.name)
                .map_err(|error| WriteError::Layout {
                    reason: error.to_string(),
                })?
                .ok_or(WriteError::NotCached)?;

            let mut planned = runtime.block_on(plan(
                &workspace,
                &layout,
                &copy,
                &index,
                store.as_ref(),
                &account.name(),
                self.direction,
                self.forced,
                self.rewind()?,
                cancellation,
            ))?;
            planned.vault.clone_from(&reached.name);

            if let Some(step) = &mut step {
                step.advance_by(1);
            }

            Some(planned)
        } else {
            None
        };

        Ok(Prepared {
            workspace,
            layout,
            reached,
            account,
            candidates,
            index,
            store,
            runtime,
            plan,
        })
    }
}

/// Builds a sync plan from a request a C caller fills.
///
/// # FFI
///
/// `request` is a `RolaWriteSyncRequest` the caller fills and keeps; every `const char *` in it is
/// borrowed for the call and released by the caller. A `RolaWriteSyncPlan *` the caller releases
/// with `free_rola_write_sync_plan` answers it: `_layout`, `_vault`, `_forced`, `_up_to_date`,
/// `_layout_read`, `_index`, `_storage`, and each entry through `_entry_count` and `_entry_at`.
/// `progress` is the handle the caller polls with `rola_progress_next`, and `cancellation` is
/// the flag it sets with `rola_cancellation_cancel`.
///
/// # Errors
///
/// Returns a `RolaWriteError *` the caller releases with `free_rola_write_error`, with the tag
/// [`WriteError`]'s: every failure [`SyncRequest::request_plan`] names when the plan cannot be
/// made.
#[lazyffi(export = rola_write_sync_plan)]
pub fn sync_plan_at(
    request: &SyncInput,
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteSyncPlan, WriteError> {
    let request: SyncRequest = request.clone().into();
    let watched = crate::write::progress::watching(progress);
    let plan = request.request_plan(&watched, cancellation)?;

    Ok(WriteSyncPlan::of(&plan))
}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    use rorolala_layout::{EntryKind as LayoutEntryKind, Layout, MutableData};
    use uuid::Uuid;

    use crate::layout::LayoutPath;
    use crate::storage::{Codec, Key, RorolalaStorage, StorageSet};
    use crate::tree::{EntryRecord, FileMode, TreeEntry, TreeNodes, TreeReader, TreeStructure};
    use crate::vcs::{VCSIndex, Variant, Version};
    use crate::write::{Cancellation, WriteError};
    use rorolala_utils_location::Locate as _;
    use rorolala_workspace::Workspace;

    use super::{
        Direction, Kind, PositionKind, Relation, Relations, Rewind, SyncInput, SyncRequest,
        WriteSyncEntry, chain_store_keys, create_remote_path, decide, kept, plan, split_extension,
        store_of,
    };

    const UUID: &str = "1a2b3c4d-0000-0000-0000-000000000000";

    /// An index of its own, in a directory of its own that is emptied first.
    fn index(label: &str) -> VCSIndex {
        let path =
            std::env::temp_dir().join(format!("rola-sync-chain-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);

        VCSIndex::create(path)
    }

    /// Writes `variant` and the version made of it down, and answers both.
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

    /// The digest a version is named by, read back out of its hex.
    fn digest(hex: &str) -> [u8; 32] {
        *Key::from_str(hex)
            .expect("a version reads as a key")
            .digest()
    }

    /// Every version a chain stands on names content, not just the version at the top: what a run
    /// carries for a version is the whole chain, because a version below it is what a pointer moved
    /// back reaches for.
    #[test]
    fn a_chain_names_the_content_of_every_version_it_stands_on() {
        let index = index("every");
        let first = [1_u8; 32];
        let second = [2_u8; 32];
        let third = [3_u8; 32];

        let (_, one) = record(
            &index,
            &Version::root().new_variant(first, [0; 32], [0; 32]),
        );
        let (_, two) = record(&index, &one.new_variant(second, [0; 32], [0; 32]));
        let (three, _) = record(&index, &two.new_variant(third, [0; 32], [0; 32]));

        let keys = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(chain_store_keys(&index, &digest(&three), None, false))
            .expect("the index reads");

        assert_eq!(
            keys,
            vec![Key::new(third), Key::new(second), Key::new(first)],
            "the version, then every version it stands on"
        );
    }

    /// A chain that is one version long names that version's content and stops at the root.
    #[test]
    fn a_chain_of_one_stops_at_the_root() {
        let index = index("one");
        let only = [7_u8; 32];

        let (one, _) = record(&index, &Version::root().new_variant(only, [0; 32], [0; 32]));

        let keys = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(chain_store_keys(&index, &digest(&one), None, false))
            .expect("the index reads");

        assert_eq!(keys, vec![Key::new(only)]);
    }

    /// A tree version names its files through its structure. An upload carries every version of the
    /// chain, so every structure's files are carried too; a Workspace that moves a pointer back to an
    /// older version must find what that version held and not only its structure.
    #[test]
    fn a_chain_expands_the_inside_of_every_tree_version_it_stands_on() {
        let store_dir =
            std::env::temp_dir().join(format!("rola-sync-tree-chain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store_dir);

        let store = RorolalaStorage::create(&store_dir);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let index = index("tree-chain");

        let first = tree_version(&runtime, &store, [1_u8; 32]);
        let second = tree_version(&runtime, &store, [2_u8; 32]);
        let third = tree_version(&runtime, &store, [3_u8; 32]);

        let (_, one) = record(
            &index,
            &Version::root().new_variant(first, [0; 32], [0; 32]),
        );
        let (_, two) = record(&index, &one.new_variant(second, [0; 32], [0; 32]));
        let (three, _) = record(&index, &two.new_variant(third, [0; 32], [0; 32]));

        let keys = runtime
            .block_on(chain_store_keys(
                &index,
                &digest(&three),
                Some(&StorageSet::sole(store)),
                true,
            ))
            .expect("the index reads");

        for seed in [1_u8, 2, 3] {
            assert!(
                keys.contains(&Key::new([seed; 32])),
                "the content of a tree version below the head is carried"
            );
        }
    }

    /// A tree structure naming one file, written into the store as the nodes it is made of, and the
    /// key its root node is stored under.
    fn tree_version(
        runtime: &tokio::runtime::Runtime,
        store: &RorolalaStorage,
        content: [u8; 32],
    ) -> [u8; 32] {
        let structure = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new(content),
            )],
        )
        .expect("a tree structure");
        let nodes = TreeNodes::from_structure(&structure).expect("the nodes of a structure");

        for (_, bytes) in nodes.encoded() {
            runtime
                .block_on(store.write_tree(&bytes))
                .expect("a node is written");
        }

        *nodes.root().digest()
    }

    #[test]
    fn a_new_file_is_named_by_the_path_it_is_tracked_at() {
        let free = |_: &LayoutPath| false;

        assert_eq!(
            create_remote_path(&LayoutPath::new("art/hero.psd").unwrap(), UUID, free).as_deref(),
            Some("art/hero.psd")
        );
    }

    #[test]
    fn a_taken_path_takes_the_short_uuid_before_the_extension() {
        let taken = |candidate: &LayoutPath| candidate.as_str() == "art/hero.psd";

        assert_eq!(
            create_remote_path(&LayoutPath::new("art/hero.psd").unwrap(), UUID, taken).as_deref(),
            Some("art/hero@1a2b3c4.psd")
        );

        // A dotted name keeps everything before the last dot as the stem: `a.pkg.tar.zst` is
        // `a.pkg.tar` and `.zst`.
        let taken = |candidate: &LayoutPath| candidate.as_str() == "a.pkg.tar.zst";

        assert_eq!(
            create_remote_path(&LayoutPath::new("a.pkg.tar.zst").unwrap(), UUID, taken).as_deref(),
            Some("a.pkg.tar@1a2b3c4.zst")
        );
    }

    #[test]
    fn a_taken_short_uuid_grows_a_character_at_a_time() {
        let taken =
            |candidate: &LayoutPath| matches!(candidate.as_str(), "hero.psd" | "hero@1a2b3c4.psd");

        assert_eq!(
            create_remote_path(&LayoutPath::new("hero.psd").unwrap(), UUID, taken).as_deref(),
            Some("hero@1a2b3c4d.psd")
        );
    }

    #[test]
    fn an_extension_is_what_follows_the_last_dot() {
        assert_eq!(split_extension("a.png"), ("a", ".png"));
        assert_eq!(split_extension("a.pkg.tar.zst"), ("a.pkg.tar", ".zst"));
        assert_eq!(split_extension("a"), ("a", ""));
        assert_eq!(split_extension(".gitignore"), (".gitignore", ""));
    }

    #[test]
    fn a_path_is_named_by_the_selector_that_names_it() {
        let path = LayoutPath::new("art/hero.psd").unwrap();
        let root = LayoutPath::root();

        // A run that said nothing names no entry, whatever the Layout holds.
        assert!(!Rewind::Off.names(Some(&path)));
        assert!(!Rewind::Off.names(Some(&root)));

        // Every entry is every entry, root included: a root tree has no path of its own.
        assert!(Rewind::Every.names(Some(&path)));
        assert!(Rewind::Every.names(Some(&root)));

        // One path is that path, and nothing an entry does not name.
        assert!(Rewind::Only(path.clone()).names(Some(&path)));
        assert!(!Rewind::Only(path.clone()).names(Some(&root)));
        assert!(!Rewind::Only(path).names(None));
    }

    #[test]
    fn which_side_is_ahead_decides_what_an_entry_is() {
        let local = [1; 32];
        let remote = [2; 32];

        // The same version is nothing to do, whatever either side is at.
        assert_eq!(
            decide(
                &local,
                &local,
                Some("alice"),
                "alice",
                Relation::Apart,
                false
            ),
            Kind::UpToDate
        );

        // Ahead or apart, only the holder may send; behind, anyone may take it down.
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("alice"),
                "alice",
                Relation::LocalAhead,
                false
            ),
            Kind::Send
        );
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("bob"),
                "alice",
                Relation::LocalAhead,
                false
            ),
            Kind::Refused
        );
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("bob"),
                "alice",
                Relation::RemoteAhead,
                false
            ),
            Kind::Receive
        );
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("alice"),
                "alice",
                Relation::Apart,
                false
            ),
            Kind::Diverged
        );
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("bob"),
                "alice",
                Relation::Apart,
                false
            ),
            Kind::Refused
        );
    }

    #[test]
    fn only_a_proven_holder_moves_an_entry_back() {
        let local = [1; 32];
        let remote = [2; 32];

        // Proven below and held here: the run may publish what this side is at.
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("alice"),
                "alice",
                Relation::RemoteAhead,
                true
            ),
            Kind::Rewind
        );

        // Proven below, but held by someone else: it comes down as it would have anyway. A run that
        // named every entry is not about this one, and refusing the whole run because a Vault is
        // shared is not what the run asked for.
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("bob"),
                "alice",
                Relation::RemoteAhead,
                true
            ),
            Kind::Receive
        );

        // Not proven below, which is an entry whose relation could not be read: it comes down as it
        // always did, since overwriting a version this side cannot compare is not a rewind.
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("alice"),
                "alice",
                Relation::RemoteAhead,
                false
            ),
            Kind::Receive
        );

        // A version this side is ahead on is sent, never moved back.
        assert_eq!(
            decide(
                &local,
                &remote,
                Some("alice"),
                "alice",
                Relation::LocalAhead,
                true
            ),
            Kind::Send
        );
    }

    #[test]
    fn a_sync_request_without_a_vault_is_refused_and_a_cancelled_one_stops() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-sync-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();

        let text = serde_json::json!({"workspace": dir.display().to_string()}).to_string();
        let request: super::SyncRequest = serde_json::from_str(&text).unwrap();

        // A request that said nothing moves every side and both directions, and moves nothing back.
        assert_eq!(request.direction, Direction::Both);
        assert!(request.storage && request.index && request.layout);
        assert!(!request.forced);
        assert!(!request.rewind_all && request.rewind_path.is_none());

        let progress = rorolala_utils_progress::Progress::silent();
        let live = crate::write::Cancellation::new();
        let error = request.request_plan(&progress, &live).unwrap_err();
        assert!(matches!(error, WriteError::NoTrack));

        // The apply half reads the same parts, so a Workspace with no Vault fails it the same way.
        let error = request
            .request_apply(Some(&[]), &progress, &live)
            .unwrap_err();
        assert!(matches!(error, WriteError::NoTrack));

        // A run asked to stop before it began stops before it reads anything, whichever half asked.
        let cancelled = crate::write::Cancellation::new();
        cancelled.cancel();
        let error = request.request_plan(&progress, &cancelled).unwrap_err();
        assert!(matches!(error, WriteError::Cancelled));
        let error = request
            .request_apply(Some(&[]), &progress, &cancelled)
            .unwrap_err();
        assert!(matches!(error, WriteError::Cancelled));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A C caller's request carries the rewind-all switch, while naming one path stays the
    /// command line's alone.
    #[test]
    fn a_c_request_carries_rewind_all() {
        let input = SyncInput {
            common: crate::write::request::WriteCommon::default(),
            direction: Direction::Up,
            forced: false,
            storage: true,
            index: true,
            layout: true,
            rewind_all: true,
        };

        let request: SyncRequest = input.into();

        assert_eq!(request.direction, Direction::Up);
        assert!(request.rewind_all);
        assert!(request.rewind_path.is_none());
        assert!(!request.forced);
    }

    /// A Workspace that knows a Vault can plan against the copy it has and apply the plan it made:
    /// the two halves read the same parts, so the plan a caller previewed is the one carried out.
    #[test]
    fn a_sync_plan_and_its_apply_read_the_same_parts() {
        use rorolala_utils_configure::Configure as _;
        use rorolala_utils_location::Locate as _;

        let dir =
            std::env::temp_dir().join(format!("rola-write-sync-round-trip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        // The Vault a request names has to be one the Workspace bound, and the key it signs as has
        // to be one its scopes hold.
        let mut config = rorolala_workspace::Config::read_from(&workspace.config_path()).unwrap();
        config.vaults_mut().bind("vault", "rola://127.0.0.1/");
        config.write_to(&workspace.config_path()).unwrap();
        let keys = dir.join(".rola").join("auth");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join("alice.pem"), "a key this test never signs with").unwrap();

        // A fetch is what leaves the copy a plan is read against, so a copy is made here: the plan
        // then reads the shape a run that fetched would have left.
        let copy =
            workspace.readonly_layouts_dir("vault", rorolala_utils_constants::VAULT_LAYOUT_NAME);
        std::fs::create_dir_all(&copy).unwrap();
        rorolala_layout::Layout::open(&copy).unwrap();

        let text = serde_json::json!({
            "workspace": dir.display().to_string(),
            "account": "alice",
            "target": {"kind": "named", "name": "vault"},
            // The copy is the one made above, so the plan is read from it rather than fetched; a
            // run that fetched would need a Vault answering.
            "offline": true,
            "storage": false,
            "index": false,
        })
        .to_string();
        let request: super::SyncRequest = serde_json::from_str(&text).unwrap();

        let progress = rorolala_utils_progress::Progress::silent();
        let live = crate::write::Cancellation::new();
        let plan = request.request_plan(&progress, &live).unwrap();

        assert_eq!(plan.vault, "vault");
        assert_eq!(
            plan.layout,
            workspace
                .layout()
                .unwrap()
                .dir()
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap()
        );
        assert!(plan.layout_read);
        assert!(!plan.index && !plan.storage);
        assert!(plan.entries.is_empty());

        // An apply reads only what a plan promised to move, and this plan promises nothing, so the
        // empty slice is the one a caller of an empty plan sends.
        let report = request.request_apply(Some(&[]), &progress, &live).unwrap();

        assert_eq!(report.layout, plan.layout);
        assert_eq!(report.vault, "vault");
        assert!(report.layout_read);
        assert_eq!(report.applied, 0);
        assert_eq!(report.received, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_direction_keeps_only_the_actions_it_names() {
        for up in [
            Kind::Create,
            Kind::Send,
            Kind::Rewind,
            Kind::Diverged,
            Kind::Refused,
        ] {
            assert!(kept(up, Direction::Up), "{up:?}");
            assert!(!kept(up, Direction::Down), "{up:?}");
        }

        for down in [Kind::Receive, Kind::Blocked, Kind::RemoteOnly] {
            assert!(kept(down, Direction::Down), "{down:?}");
            assert!(!kept(down, Direction::Up), "{down:?}");
        }

        for any in [Kind::Create, Kind::Send, Kind::Receive, Kind::Diverged] {
            assert!(kept(any, Direction::Both), "{any:?}");
        }
    }

    #[test]
    fn every_word_a_plan_reports_an_entry_by_is_read_back() {
        for kind in [
            Kind::Create,
            Kind::Send,
            Kind::Receive,
            Kind::Rewind,
            Kind::Diverged,
            Kind::Refused,
            Kind::Blocked,
            Kind::RemoteOnly,
            Kind::Mismatched,
            Kind::UpToDate,
        ] {
            assert_eq!(Kind::from_word(kind.word()), Some(kind), "{kind:?}");
        }

        assert_eq!(Kind::from_word("none of these"), None);
    }

    #[test]
    fn a_path_no_uuid_leaves_free_is_named_by_nothing() {
        assert_eq!(
            create_remote_path(&LayoutPath::new("hero.psd").unwrap(), UUID, |_| true),
            None
        );
    }

    /// The relations are read off the chain the index keeps: a version below another is behind it,
    /// and two chains that only share the root have moved apart.
    #[test]
    fn the_relations_follow_the_chain_the_index_keeps() {
        let index = index("relations");
        let (one_hex, one) = record(
            &index,
            &Version::root().new_variant([1_u8; 32], [0; 32], [0; 32]),
        );
        let (two_hex, _) = record(&index, &one.new_variant([2_u8; 32], [0; 32], [0; 32]));
        let (side_hex, _) = record(
            &index,
            &Version::root().new_variant([3_u8; 32], [0; 32], [0; 32]),
        );
        let first = digest(&one_hex);
        let second = digest(&two_hex);
        let sideways = digest(&side_hex);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let live = Cancellation::new();
        let mut relations = Relations::new(&index, &live);

        assert!(matches!(
            runtime
                .block_on(relations.relation(&second, &first))
                .unwrap(),
            Relation::LocalAhead
        ));
        // The second read of the same pair comes out of what the first remembered.
        assert!(matches!(
            runtime
                .block_on(relations.relation(&second, &first))
                .unwrap(),
            Relation::LocalAhead
        ));
        assert!(matches!(
            runtime
                .block_on(relations.relation(&first, &second))
                .unwrap(),
            Relation::RemoteAhead
        ));
        assert!(matches!(
            runtime
                .block_on(relations.relation(&first, &sideways))
                .unwrap(),
            Relation::Apart
        ));

        // A version the index does not hold is one this side never had.
        assert!(matches!(
            runtime
                .block_on(relations.relation(&[9_u8; 32], &first))
                .unwrap(),
            Relation::Apart
        ));
        assert!(matches!(
            runtime
                .block_on(relations.relation(&first, &[9_u8; 32]))
                .unwrap(),
            Relation::RemoteAhead
        ));

        let stopped = Cancellation::new();
        stopped.cancel();
        let mut halted = Relations::new(&index, &stopped);
        assert!(matches!(
            runtime.block_on(halted.relation(&second, &first)),
            Err(WriteError::Cancelled)
        ));
    }

    /// A tree version names the nodes it is made of and the content they hold, and a version whose
    /// storage key is an object names nothing.
    #[test]
    fn a_tree_version_names_its_nodes_and_what_they_hold() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let store_dir =
            std::env::temp_dir().join(format!("rola-cov-sync-tree-inside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store_dir);
        let set = StorageSet::sole(RorolalaStorage::create(&store_dir));
        let index = index("tree-inside");

        let structure = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([5_u8; 32]),
            )],
        )
        .unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(set.write_tree(&bytes)).unwrap();
        }
        let root = nodes.root();

        let (version_hex, _) = record(
            &index,
            &Version::root().new_variant(*root.digest(), [0; 32], [0; 32]),
        );
        let keys = runtime
            .block_on(chain_store_keys(
                &index,
                &digest(&version_hex),
                Some(&set),
                true,
            ))
            .unwrap();

        // The root is what the version stores, and the nodes and the files the tree names travel
        // with it: a Vault holding one without the others holds a version it cannot put back.
        assert!(keys.contains(&root));
        assert!(keys.contains(&Key::new([5_u8; 32])));

        // A key that names an object rather than a tree names no node, and a reader that asks for
        // one is answered with nothing rather than refused.
        let junk = runtime
            .block_on(set.write_object(b"not a node", Codec::Raw))
            .unwrap();
        assert!(
            runtime
                .block_on(TreeReader::new(&set, junk).node_keys())
                .is_err(),
            "an object is not a node"
        );

        let _ = std::fs::remove_dir_all(&store_dir);
    }

    /// A position pinning the version `hex` stands at, projecting to `projection`.
    fn pin(id: u128, kind: LayoutEntryKind, hex: &str, projection: Key) -> EntryRecord {
        let data = MutableData::new(None, digest(hex), String::new()).with_kind(kind);

        EntryRecord::of(Uuid::from_u128(id), &data, projection).expect("a position record")
    }

    /// A tree naming positions carries what they pin: the chain of each pin, the content a file pin
    /// projects to, and the nodes and the content of a tree pin. A pin that names what the walk
    /// already reached names nothing new.
    #[test]
    fn a_chain_carries_what_the_positions_inside_a_tree_pin() {
        let store_dir = std::env::temp_dir().join(format!("rola-sync-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store_dir);
        let store = RorolalaStorage::create(&store_dir);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let index = index("pins");

        // The content a file position pins, with a chain of its own below it.
        let file_below = [10_u8; 32];
        let file_content = [11_u8; 32];
        let (_, below) = record(
            &index,
            &Version::root().new_variant(file_below, [0; 32], [0; 32]),
        );
        let (file_hex, _) = record(&index, &below.new_variant(file_content, [0; 32], [0; 32]));

        // The tree a tree position pins: its nodes, and the file inside it.
        let inner_file = [12_u8; 32];
        let inner_root = tree_version(&runtime, &store, inner_file);
        let (inner_hex, _) = record(
            &index,
            &Version::root().new_variant(inner_root, [0; 32], [0; 32]),
        );

        // The tree that holds both kinds of position, a file of its own, and a second position
        // pinning the same file version the first one does.
        let own = [13_u8; 32];
        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, Key::new(own)),
                TreeEntry::entry(
                    "held-again.psd",
                    pin(1, LayoutEntryKind::File, &file_hex, Key::new(file_content)),
                ),
                TreeEntry::entry(
                    "held.psd",
                    pin(2, LayoutEntryKind::File, &file_hex, Key::new(file_content)),
                ),
                TreeEntry::entry(
                    "pinned",
                    pin(3, LayoutEntryKind::Tree, &inner_hex, Key::new(inner_root)),
                ),
            ],
        )
        .unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }
        let (outer_hex, _) = record(
            &index,
            &Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
        );

        let keys = runtime
            .block_on(chain_store_keys(
                &index,
                &digest(&outer_hex),
                Some(&StorageSet::sole(store)),
                false,
            ))
            .expect("the index reads");

        // The tree's own shape and the files it holds outright.
        assert!(keys.contains(&nodes.root()), "the tree's own root node");
        assert!(keys.contains(&Key::new(own)), "the tree's own file");

        // What each position pins: the content a file pin projects to, once however many pins name
        // it, and the nodes and the files of a tree pin.
        assert_eq!(
            keys.iter()
                .filter(|key| **key == Key::new(file_content))
                .count(),
            1,
            "one content is asked for once"
        );
        assert!(
            keys.contains(&Key::new(inner_root)),
            "the nodes a tree pin projects to"
        );
        assert!(
            keys.contains(&Key::new(inner_file)),
            "the files inside what a tree pin projects to"
        );

        // The chain below a pin is carried like the chain below the tree itself.
        assert!(
            keys.contains(&Key::new(file_below)),
            "the version below a pin"
        );

        let _ = std::fs::remove_dir_all(&store_dir);
    }

    /// What a run carries for a tree naming positions is enough to put the whole tree back: the
    /// keys the chain names, copied into an empty store, answer every node and every file the work
    /// shows.
    #[test]
    fn a_carried_chain_puts_a_tree_of_positions_back_in_a_new_store() {
        let store_dir =
            std::env::temp_dir().join(format!("rola-sync-carry-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store_dir);
        let store = RorolalaStorage::create(store_dir.join("from"));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let index = index("carry-out");

        // A file the tree holds outright, one a position pins, and a tree position whose projection
        // holds a file of its own: each written down, so the key is the content's own name.
        let own: &[u8] = b"the tree's own file";
        let held: &[u8] = b"the pinned file";
        let inner_file: &[u8] = b"the inner tree's file";
        let own_key = runtime
            .block_on(store.write_object(own, Codec::Raw))
            .unwrap();
        let held_key = runtime
            .block_on(store.write_object(held, Codec::Raw))
            .unwrap();
        let inner_file_key = runtime
            .block_on(store.write_object(inner_file, Codec::Raw))
            .unwrap();

        let (file_hex, _) = record(
            &index,
            &Version::root().new_variant(*held_key.digest(), [0; 32], [0; 32]),
        );

        let inside = TreeStructure::build(
            None,
            [TreeEntry::file("in.psd", FileMode::Regular, inner_file_key)],
        )
        .unwrap();
        let inside_nodes = TreeNodes::from_structure(&inside).unwrap();
        for (_, bytes) in inside_nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }
        let (inner_hex, _) = record(
            &index,
            &Version::root().new_variant(*inside_nodes.root().digest(), [0; 32], [0; 32]),
        );

        let structure = TreeStructure::build(
            None,
            [
                TreeEntry::file("a.psd", FileMode::Regular, own_key),
                TreeEntry::entry(
                    "held.psd",
                    pin(1, LayoutEntryKind::File, &file_hex, held_key),
                ),
                TreeEntry::entry(
                    "pinned",
                    pin(2, LayoutEntryKind::Tree, &inner_hex, inside_nodes.root()),
                ),
            ],
        )
        .unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }
        let (outer_hex, _) = record(
            &index,
            &Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
        );

        let from = StorageSet::sole(store);
        let keys = runtime
            .block_on(chain_store_keys(
                &index,
                &digest(&outer_hex),
                Some(&from),
                true,
            ))
            .expect("the index reads");

        // A store that holds those keys and no other puts the tree back: every node reads, and the
        // work the structure names is written where it stands.
        let fresh = RorolalaStorage::create(store_dir.join("into"));
        let spill = store_dir.join("spill");
        std::fs::create_dir_all(&spill).unwrap();
        for (at, key) in keys.iter().enumerate() {
            if let Ok(bytes) = runtime.block_on(from.read_tree(key)) {
                runtime.block_on(fresh.write_tree(&bytes)).unwrap();

                continue;
            }

            let out = spill.join(at.to_string());
            runtime.block_on(from.extract_file(key, &out)).unwrap();
            let bytes = std::fs::read(&out).unwrap();
            runtime
                .block_on(fresh.write_object(&bytes, Codec::Raw))
                .unwrap();
        }

        let put_back = store_dir.join("work");
        crate::write::bring::write_worktree(
            &put_back,
            &structure,
            &StorageSet::sole(fresh),
            &runtime,
        )
        .expect("the tree is put back from what was carried");

        assert_eq!(std::fs::read(put_back.join("a.psd")).unwrap(), own);
        assert_eq!(std::fs::read(put_back.join("held.psd")).unwrap(), held);
        assert_eq!(
            std::fs::read(put_back.join("pinned/in.psd")).unwrap(),
            inner_file,
            "what a tree position projects to is written where it stands"
        );

        let _ = std::fs::remove_dir_all(&store_dir);
    }

    /// What a version stores is named only when the index holds the whole chain to it.
    #[test]
    fn a_store_key_is_answered_only_for_a_version_the_index_holds() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let index = index("store-of");

        assert_eq!(
            runtime.block_on(store_of(&index, &[9_u8; 32])).unwrap(),
            None,
            "a version the index does not hold names nothing"
        );

        // A variant with no version is no version at all.
        let variant = Version::root().new_variant([7_u8; 32], [0; 32], [0; 32]);
        let variant_hex = index.write_variant(&variant).unwrap();
        assert_eq!(
            runtime
                .block_on(store_of(&index, &digest(&variant_hex)))
                .unwrap(),
            None,
            "an object that is not a version names nothing"
        );

        // A version whose variant was never written names nothing either.
        let alone = Version::root()
            .new_variant([8_u8; 32], [0; 32], [0; 32])
            .new_version();
        let alone_hex = index.write_version(&alone).unwrap();
        assert_eq!(
            runtime
                .block_on(store_of(&index, &digest(&alone_hex)))
                .unwrap(),
            None
        );

        let _ = std::fs::remove_dir_all(
            std::env::temp_dir().join(format!("rola-sync-chain-{}-store-of", std::process::id())),
        );
    }

    /// A plan names what each side holds: what only this side has is a creation, what the Vault is
    /// behind on is a send, and what another account holds is refused.
    #[test]
    fn a_plan_names_what_each_side_holds() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-sync-plan-sides-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let local = workspace.layout().unwrap();
        let remote = Layout::open(dir.join("remote")).unwrap();
        let index = index("plan-sides");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (behind_hex, behind_version) = record(
            &index,
            &Version::root().new_variant([11_u8; 32], [0; 32], [0; 32]),
        );
        let (ahead_hex, _) = record(
            &index,
            &behind_version.new_variant([12_u8; 32], [0; 32], [0; 32]),
        );
        let behind = digest(&behind_hex);
        let ahead = digest(&ahead_hex);
        let same = [21_u8; 32];

        fill_sides(&local, &remote, &same, &behind, &ahead);

        let plan = runtime
            .block_on(plan(
                &workspace,
                &local,
                &remote,
                &index,
                None,
                "alice",
                Direction::Both,
                false,
                Rewind::Off,
                &Cancellation::new(),
            ))
            .unwrap();

        assert_eq!(
            plan.up_to_date, 1,
            "the entry both sides hold at once is done"
        );
        let kind_of = |id: u128| {
            plan.entries
                .iter()
                .find(|entry| entry.uuid == Uuid::from_u128(id).to_string())
                .map(|entry| entry.kind)
        };
        assert!(matches!(kind_of(2), Some(Kind::Create)));
        assert!(matches!(kind_of(3), Some(Kind::Send)));
        assert!(matches!(kind_of(4), Some(Kind::Refused)));
        assert!(matches!(kind_of(5), Some(Kind::Mismatched)));
        assert!(matches!(kind_of(6), Some(Kind::RemoteOnly)));
        assert!(matches!(kind_of(7), Some(Kind::Send)));
        assert!(
            plan.entries
                .iter()
                .any(|entry| entry.uuid == Uuid::from_u128(7).to_string() && entry.deprecated),
            "a path the Vault removed is reported as deprecated"
        );
        assert!(
            plan.entries
                .iter()
                .any(|entry| entry.uuid == Uuid::from_u128(2).to_string()
                    && entry.planned_path.as_deref() == Some("new.psd")),
            "a creation is planned at the path it is tracked at"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sync plan reads the tracked work whose stamp moved and marks it modified: a file changed
    /// here that the Vault is ahead on is blocked rather than pulled over.
    #[test]
    fn a_plan_marks_work_changed_here_against_a_vault_that_is_ahead() {
        let dir = std::env::temp_dir().join(format!(
            "rola-cov-sync-plan-modified-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let local = workspace.layout().unwrap();
        let remote = Layout::open(dir.join("remote")).unwrap();
        let index = index("plan-modified");
        let runtime = tokio::runtime::Runtime::new().unwrap();

        // The version this side holds is in the index and the Vault's is not, so the Vault is ahead.
        let (local_hex, _) = record(
            &index,
            &Version::root().new_variant([11_u8; 32], [0; 32], [0; 32]),
        );
        let local_version = digest(&local_hex);
        let remote_version = [12_u8; 32];
        let id = Uuid::from_u128(1);

        let mut mine = local.batch();
        mine.create_file(
            id,
            MutableData::new(Some("alice".to_owned()), local_version, String::new()),
            &LayoutPath::new("a.psd").unwrap(),
        )
        .unwrap();
        mine.commit().unwrap();
        let mut theirs = remote.batch();
        theirs
            .create_file(
                id,
                MutableData::new(Some("alice".to_owned()), remote_version, String::new()),
                &LayoutPath::new("a.psd").unwrap(),
            )
            .unwrap();
        theirs.commit().unwrap();

        // Read the unchanged file once so the cache remembers it, then change it on disk: the next
        // reading sees the stamp moved and reads that file alone.
        std::fs::write(dir.join("a.psd"), b"old").unwrap();
        crate::workspace_analyze::tree_diff_remembering(
            &local,
            &workspace,
            0.6,
            &crate::ignore::IgnoreRuleSet::empty(),
        )
        .unwrap();
        std::fs::write(dir.join("a.psd"), b"changed on disk").unwrap();

        let planned = runtime
            .block_on(plan(
                &workspace,
                &local,
                &remote,
                &index,
                None,
                "alice",
                Direction::Both,
                false,
                Rewind::Off,
                &Cancellation::new(),
            ))
            .unwrap();
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == id.to_string())
            .expect("the changed entry is planned");
        assert_eq!(entry.kind, Kind::Blocked);
        assert!(entry.modified);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A root tree is created under the name it waits under, and a root with no name has none.
    #[test]
    fn a_root_tree_is_planned_under_its_current_name() {
        let dir =
            std::env::temp_dir().join(format!("rola-cov-sync-root-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let local = workspace.layout().unwrap();
        let remote = Layout::open(dir.join("remote")).unwrap();
        let index = index("root-name");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let store = workspace.storage_set().unwrap();
        let id = Uuid::from_u128(9);

        // A real empty tree version, so the plan can ground it: a tree whose version the index
        // does not hold is refused as ungrounded rather than planned.
        runtime.block_on(index.write(Version::root())).unwrap();
        let structure = TreeStructure::build(None, Vec::new()).unwrap();
        let nodes = TreeNodes::from_structure(&structure).unwrap();
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }
        let (tree_hex, _) = record(
            &index,
            &Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
        );
        let tree_version = digest(&tree_hex);

        let mut batch = local.batch();
        batch
            .create_file(
                id,
                MutableData::new(None, tree_version, String::new())
                    .with_kind(LayoutEntryKind::Tree),
                &LayoutPath::root(),
            )
            .unwrap();
        batch.commit().unwrap();

        let planned = runtime
            .block_on(plan(
                &workspace,
                &local,
                &remote,
                &index,
                Some(&store),
                "alice",
                Direction::Both,
                false,
                Rewind::Off,
                &Cancellation::new(),
            ))
            .unwrap();
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == id.to_string())
            .unwrap();
        assert!(matches!(entry.kind, Kind::Create));
        assert!(entry.planned_path.is_none());

        crate::tree_refs::write_current(&dir, &crate::tree_refs::RefName::new("root").unwrap())
            .unwrap();
        let planned = runtime
            .block_on(plan(
                &workspace,
                &local,
                &remote,
                &index,
                Some(&store),
                "alice",
                Direction::Both,
                false,
                Rewind::Off,
                &Cancellation::new(),
            ))
            .unwrap();
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == id.to_string())
            .unwrap();
        assert_eq!(entry.planned_path.as_deref(), Some("root"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Writes `structure` as a tree version in `index` and `store`, based on `base` when one is
    /// named, and answers its hex and version.
    fn write_tree_version(
        runtime: &tokio::runtime::Runtime,
        store: &StorageSet,
        index: &VCSIndex,
        structure: &TreeStructure,
        base: Option<&Version>,
    ) -> (String, Version) {
        let nodes = TreeNodes::from_structure(structure).expect("the nodes of the structure");
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).expect("a node");
        }

        let variant = base.map_or_else(
            || Version::root().new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
            |base| base.new_variant(*nodes.root().digest(), [0; 32], [0; 32]),
        );

        record(index, &variant)
    }

    /// Records a file version holding `content` on the chain below `base`, answering its hex and
    /// version.
    fn file_version(index: &VCSIndex, content: Key, base: Option<&Version>) -> (String, Version) {
        let variant = base.map_or_else(
            || Version::root().new_variant(*content.digest(), [0; 32], [0; 32]),
            |base| base.new_variant(*content.digest(), [0; 32], [0; 32]),
        );

        record(index, &variant)
    }

    /// A position record owned by `owner`, pinning the version `hex` and projecting to `projection`.
    fn pin_owned(id: u128, owner: &str, hex: &str, projection: Key) -> EntryRecord {
        let data = MutableData::new(Some(owner.to_owned()), digest(hex), String::new())
            .with_kind(LayoutEntryKind::File);

        EntryRecord::of(Uuid::from_u128(id), &data, projection).expect("a position record")
    }

    /// A Workspace with both Layouts, an index with its root version, and the store of the
    /// Workspace, for a plan that reads the positions inside a tree.
    struct PositionFixture {
        dir: std::path::PathBuf,
        workspace: Workspace,
        local: Layout,
        remote: Layout,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
    }

    impl PositionFixture {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "rola-cov-sync-position-{label}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Workspace::create(&dir).unwrap();
            let workspace = Workspace::locate(&dir).unwrap();
            let local = workspace.layout().unwrap();
            let remote = Layout::open(dir.join("remote")).unwrap();
            let index = index(label);
            let store = workspace.storage_set().unwrap();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(index.write(Version::root())).unwrap();

            Self {
                dir,
                workspace,
                local,
                remote,
                index,
                store,
                runtime,
            }
        }

        fn plan(&self, me: &str, forced: bool) -> super::Plan {
            self.runtime
                .block_on(plan(
                    &self.workspace,
                    &self.local,
                    &self.remote,
                    &self.index,
                    Some(&self.store),
                    me,
                    Direction::Both,
                    forced,
                    Rewind::Off,
                    &Cancellation::new(),
                ))
                .unwrap()
        }

        /// Puts the tree entry `id` at `pos-tree`, held by `owner`, at `version` in `layout`.
        fn add_tree(layout: &Layout, id: u128, owner: &str, version: [u8; 32]) {
            let mut batch = layout.batch();
            batch
                .create_file(
                    Uuid::from_u128(id),
                    MutableData::new(Some(owner.to_owned()), version, String::new())
                        .with_kind(LayoutEntryKind::Tree),
                    &LayoutPath::new("pos-tree").unwrap(),
                )
                .unwrap();
            batch.commit().unwrap();
        }
    }

    impl Drop for PositionFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A tree whose position pins a newer file version names the position as an advance, and the
    /// FFI plan hands the same move over.
    #[test]
    fn a_plan_names_an_advanced_position_inside_a_sent_tree() {
        let fixture = PositionFixture::new("advance");
        let first = fixture
            .runtime
            .block_on(fixture.store.write_object(b"first", Codec::Raw))
            .unwrap();
        let second = fixture
            .runtime
            .block_on(fixture.store.write_object(b"second", Codec::Raw))
            .unwrap();
        let (old_hex, old_version) = file_version(&fixture.index, first, None);
        let (new_hex, _) = file_version(&fixture.index, second, Some(&old_version));

        let tree_id = 20_u128;
        let position_id = 21_u128;
        let old_tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(position_id, LayoutEntryKind::File, &old_hex, first),
            )],
        )
        .unwrap();
        let new_tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(position_id, LayoutEntryKind::File, &new_hex, second),
            )],
        )
        .unwrap();
        let (old_tree_hex, old_tree_version) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &old_tree,
            None,
        );
        let (new_tree_hex, _new_tree_version) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &new_tree,
            Some(&old_tree_version),
        );

        PositionFixture::add_tree(&fixture.local, tree_id, "alice", digest(&new_tree_hex));
        PositionFixture::add_tree(&fixture.remote, tree_id, "alice", digest(&old_tree_hex));

        let planned = fixture.plan("alice", false);
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == Uuid::from_u128(tree_id).to_string())
            .expect("the tree is planned");
        let old_plain = Key::new(digest(&old_hex)).hex();
        let new_plain = Key::new(digest(&new_hex)).hex();
        assert_eq!(entry.kind, Kind::Send);
        assert_eq!(entry.positions.len(), 1);
        let position = &entry.positions[0];
        assert_eq!(position.path, "held.psd");
        assert_eq!(position.uuid, Uuid::from_u128(position_id).to_string());
        assert_eq!(position.kind, PositionKind::Advance);
        assert_eq!(position.local_version.as_deref(), Some(new_plain.as_str()));
        assert_eq!(position.remote_version.as_deref(), Some(old_plain.as_str()));

        let wire = WriteSyncEntry::of(entry);
        assert_eq!(wire.position_count(), 1);
        let at = wire.position_at(0).expect("the position is there");
        assert_eq!(at.path(), "held.psd");
        assert_eq!(at.uuid(), Uuid::from_u128(position_id).to_string());
        assert_eq!(at.local_version(), new_plain);
        assert_eq!(at.remote_version(), old_plain);
        assert_eq!(at.kind(), "advance");
        assert!(wire.position_at(1).is_none());
    }

    /// A position whose content the local store does not hold leaves the tree ungrounded, and
    /// names the position.
    #[test]
    fn a_plan_names_a_position_whose_content_is_missing_as_ungrounded() {
        let fixture = PositionFixture::new("ungrounded");
        let absent = Key::new([77_u8; 32]);
        let (position_hex, _) = file_version(&fixture.index, absent, None);
        let tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(31, LayoutEntryKind::File, &position_hex, absent),
            )],
        )
        .unwrap();
        let (tree_hex, _) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &tree,
            None,
        );
        PositionFixture::add_tree(&fixture.local, 30, "alice", digest(&tree_hex));

        let planned = fixture.plan("alice", false);
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == Uuid::from_u128(30).to_string())
            .expect("the tree is planned");
        assert_eq!(entry.kind, Kind::Ungrounded);
        assert_eq!(entry.positions.len(), 1);
        assert_eq!(entry.positions[0].kind, PositionKind::Ungrounded);
        assert_eq!(entry.positions[0].path, "held.psd");
    }

    /// A position recorded as another account's is refused even when the tree is this account's.
    #[test]
    fn a_plan_refuses_a_position_another_account_holds() {
        let fixture = PositionFixture::new("refused");
        let content = fixture
            .runtime
            .block_on(fixture.store.write_object(b"theirs", Codec::Raw))
            .unwrap();
        let (position_hex, _) = file_version(&fixture.index, content, None);
        let tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin_owned(41, "bob", &position_hex, content),
            )],
        )
        .unwrap();
        let (tree_hex, _) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &tree,
            None,
        );
        PositionFixture::add_tree(&fixture.local, 40, "alice", digest(&tree_hex));

        let planned = fixture.plan("alice", false);
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == Uuid::from_u128(40).to_string())
            .expect("the tree is planned");
        assert_eq!(entry.kind, Kind::Refused);
        assert_eq!(entry.positions[0].kind, PositionKind::Refused);
    }

    /// A position pinning a version that moved apart from the Vault's pin names the position as
    /// diverged, and the tree needs `--force` as well.
    #[test]
    fn a_plan_names_a_diverged_position_inside_a_sent_tree() {
        let fixture = PositionFixture::new("diverged");
        let first = fixture
            .runtime
            .block_on(fixture.store.write_object(b"first", Codec::Raw))
            .unwrap();
        let second = fixture
            .runtime
            .block_on(fixture.store.write_object(b"second", Codec::Raw))
            .unwrap();
        let (old_hex, _) = file_version(&fixture.index, first, None);
        let (new_hex, _) = file_version(&fixture.index, second, None);

        let old_tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(51, LayoutEntryKind::File, &old_hex, first),
            )],
        )
        .unwrap();
        let new_tree = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "held.psd",
                pin(51, LayoutEntryKind::File, &new_hex, second),
            )],
        )
        .unwrap();
        let (old_tree_hex, old_tree_version) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &old_tree,
            None,
        );
        let (new_tree_hex, _) = write_tree_version(
            &fixture.runtime,
            &fixture.store,
            &fixture.index,
            &new_tree,
            Some(&old_tree_version),
        );
        PositionFixture::add_tree(&fixture.local, 50, "alice", digest(&new_tree_hex));
        PositionFixture::add_tree(&fixture.remote, 50, "alice", digest(&old_tree_hex));

        let planned = fixture.plan("alice", false);
        let entry = planned
            .entries
            .iter()
            .find(|entry| entry.uuid == Uuid::from_u128(50).to_string())
            .expect("the tree is planned");
        assert_eq!(entry.kind, Kind::Diverged);
        assert_eq!(entry.positions[0].kind, PositionKind::Diverged);
    }

    /// Fills `local` and `remote` with the entries the plan test reads.
    fn fill_sides(
        local: &Layout,
        remote: &Layout,
        same: &[u8; 32],
        behind: &[u8; 32],
        ahead: &[u8; 32],
    ) {
        let data = |version: &[u8; 32], owner: &str| {
            MutableData::new(Some(owner.to_owned()), *version, String::new())
        };
        let tree_data = MutableData::new(Some("alice".to_owned()), *same, String::new())
            .with_kind(LayoutEntryKind::Tree);
        let mut mine = local.batch();
        for (id, version, owner, path) in [
            (1_u128, same, "alice", "same.psd"),
            (2, &[22_u8; 32], "alice", "new.psd"),
            (3, ahead, "alice", "ahead.psd"),
            (4, ahead, "alice", "refused.psd"),
            (5, same, "alice", "shape.psd"),
            (7, ahead, "alice", "old.psd"),
        ] {
            mine.create_file(
                Uuid::from_u128(id),
                data(version, owner),
                &LayoutPath::new(path).unwrap(),
            )
            .unwrap();
        }
        mine.commit().unwrap();

        let mut theirs = remote.batch();
        for (id, version, owner, path) in [
            (1_u128, same, "alice", "same.psd"),
            (3, behind, "alice", "ahead.psd"),
            (4, behind, "bob", "refused.psd"),
            (6, behind, "alice", "theirs.psd"),
            (7, behind, "alice", "@/removed/old.psd"),
        ] {
            theirs
                .create_file(
                    Uuid::from_u128(id),
                    data(version, owner),
                    &LayoutPath::new(path).unwrap(),
                )
                .unwrap();
        }
        theirs
            .create_file(
                Uuid::from_u128(5),
                tree_data,
                &LayoutPath::new("shape.psd").unwrap(),
            )
            .unwrap();
        theirs.commit().unwrap();
    }
}
