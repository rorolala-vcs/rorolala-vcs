//! Reading the gates a hold or a giveup has to pass before any ownership moves.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rorolala_auth::Account;
use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
use rorolala_protocol::VaultAddress;
use rorolala_storage::{Blake3Hash, Key};
use rorolala_tree::{
    EntryRecord, Tree, TreeEntry, TreeReader, TreeRules, TreeStructure, pinned_positions,
    scan_positions,
};
use rorolala_utils_constants::WORKSPACE_IGNORE_RULES_DIR;
use rorolala_utils_lazyffi::{StrSpan, lazyffi};
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_utils_progress::Progress;
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use rorolala_workspace_analyze::{Cache, TreeDiff, fingerprint, tree_diff, walk};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::daemon::{
    Ownership, OwnershipChange, action_fetch_layout, action_giveup_ownership_async,
    action_request_ownership_async,
};
use crate::write::entry::{self, Position};
use crate::write::layout::{cached_copy, set_cached_owners};
use crate::write::request::{Common, WriteCommon};
use crate::write::{Cancellation, WriteError, WriteProgress};

/// How alike two text files have to be to count as the same file moved.
///
/// The reading is consulted for a giveup, where work the Layout does not name may not be handed
/// over, and it is the same likeness a command reads a tree with, so a plan made through a request
/// and one made by a command agree.
const ALIKE: f32 = 0.6;

/// Which way an entry's ownership is to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Take the entry for this account.
    Hold,
    /// Let the entry go.
    Giveup,
}

/// What a run may do beside taking or letting go.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Go past a version the Vault no longer names.
    pub force: bool,
}

/// One path a run named, and whether it named it outright.
#[derive(Debug, Clone)]
pub struct Named {
    /// Where it sits in the Layout.
    pub path: LayoutPath,
    /// Whether the run named this path itself rather than a directory over it.
    pub direct: bool,
}

/// One place a `Uuid` sits in the Workspace.
///
/// A `Uuid` the Layout names sits at one path of its own, and one a tree holds may sit at any
/// position, of any tree, the positions inside a pinned tree included. What each says about the
/// version it pins is read where it sits: the Layout entry for a Layout place, and the record the
/// tree's staging holds, or what it records when nothing is staged, for a position.
#[derive(Debug, Clone)]
pub struct Occurrence {
    /// Where it sits, as the Workspace names it: a Layout path, or a tree's path with the
    /// position's path inside the tree joined under it.
    pub path: String,
    /// Where the place is.
    pub position: Position,
    /// The version this place pins.
    pub version: Blake3Hash,
    /// What a position records. Only a position of a tree has one.
    pub record: Option<EntryRecord>,
}

/// One entry a run is about to move.
#[derive(Debug, Clone)]
pub struct Wanted {
    /// Where the run named it.
    pub path: LayoutPath,
    /// The `Uuid` ownership is about.
    pub id: Uuid,
    /// Every place the `Uuid` sits: the Layout path and every position of every tree, the ones
    /// inside a pinned tree included.
    pub occurrences: Vec<Occurrence>,
    /// The places the run named outright, which is what a claim reads the version against.
    pub named: Vec<Occurrence>,
}

/// Why an entry's ownership may not be moved.
///
/// The serde shape is stable for the C ABI: an externally tagged object whose tag is the variant in
/// `snake_case`, so a path refusal is `{"path":"a/b.psd"}` and a taken one is
/// `{"taken":{"path":"a/b.psd","owner":"bob"}}`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The Layout names nothing at the path.
    Path(String),
    /// The Vault's Layout names nothing for the `Uuid`.
    Upstream(String),
    /// What is here is not the version the Vault names.
    Version(String),
    /// What is here has changes the Layout does not name.
    Changed(String),
    /// The entry is held by another account.
    Taken {
        /// The path.
        path: String,
        /// The account that holds it.
        owner: String,
    },
    /// The entry is not this account's to let go of.
    NotHeld {
        /// The path.
        path: String,
        /// The account that holds it, if any.
        owner: Option<String>,
    },
    /// The exchange could not be made.
    Failed(String),
}

/// One entry whose ownership the Vault agreed to move.
///
/// Its serde shape is what a C caller reads: `{"path":"a/b.psd","uuid":"...","owner":"bob"}`,
/// with `owner` null when nobody holds the entry, and `occurrences` naming every place the `Uuid`
/// sat at the time of the move.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// The path the entry is named at.
    pub path: String,
    /// The entry's `Uuid`.
    pub uuid: String,
    /// The owner the Vault answered with.
    pub owner: Option<String>,
    /// Every place the `Uuid` sat, in the order the run read them.
    pub occurrences: Vec<String>,
}

/// What a moving run came to.
///
/// Its serde shape is what a C caller reads: `entries` is an array of [`Item`] and `failed` is an
/// array of [`Refusal`], both in the order the run read them.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Outcome {
    /// The entries the Vault moved.
    pub entries: Vec<Item>,
    /// What was refused.
    pub failed: Vec<Refusal>,
}

/// Moves the ownership of everything the gates allowed.
///
/// The whole batch is one exchange, over one connection. What the Vault agreed to is written into
/// `copy` in one batch afterwards. `name` is what the exchange's progress bar is drawn under, in the
/// caller's language: the Vault's side has no words of its own.
///
/// # Errors
///
/// Returns [`WriteError::Cancelled`] when `cancellation` was set before the exchange began. The
/// exchange itself is one handshake and is not interrupted between entries: stopping partway through
/// would leave the Vault's answer and this side's copy disagreeing.
#[allow(
    clippy::too_many_arguments,
    reason = "the run needs both Layouts, the account it signs as, the Vault it reaches and the watching"
)]
pub fn apply(
    kind: Kind,
    wanted: Vec<Wanted>,
    workspace: &Workspace,
    copy: &Layout,
    account: &Account,
    target: &VaultAddress,
    name: &str,
    progress: &Progress,
    cancellation: &Cancellation,
) -> Result<Outcome, WriteError> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    if wanted.is_empty() {
        return Ok(Outcome::default());
    }

    let local_owner = match kind {
        Kind::Hold => Some(account.name()),
        Kind::Giveup => None,
    };

    // The Vault's Layout names only Layout entries, so a `Uuid` that only tree positions hold
    // cannot move through the Vault: its owner is written into the local structures alone.
    let remote: Vec<Uuid> = wanted
        .iter()
        .filter(|item| copy.entry(item.id).is_some())
        .map(|item| item.id)
        .collect();
    let remote_outcomes: Vec<Ownership> = if remote.is_empty() {
        Vec::new()
    } else {
        match exchange(kind, &remote, workspace, account, target, name, progress) {
            Ok(outcomes) => outcomes,
            Err(refusal) => {
                return Ok(Outcome {
                    entries: Vec::new(),
                    failed: vec![refusal],
                });
            }
        }
    };
    let mut remote_outcomes = remote_outcomes.into_iter();

    let mut entries = Vec::with_capacity(wanted.len());
    let mut failed = Vec::new();
    let mut changes = Vec::with_capacity(wanted.len());
    let mut moved = Vec::with_capacity(wanted.len());

    for item in wanted {
        let outcome = if copy.entry(item.id).is_some() {
            let Some(outcome) = remote_outcomes.next() else {
                failed.push(Refusal::Failed(
                    "the Vault answered fewer entries than were asked".to_owned(),
                ));

                continue;
            };
            outcome
        } else {
            Ownership::Owner(local_owner.clone())
        };
        let shown = item
            .occurrences
            .iter()
            .map(|place| place.path.clone())
            .collect::<Vec<_>>();
        match outcome {
            Ownership::Owner(owner) => {
                changes.push((item.id, owner.clone()));
                moved.push((item.id, owner.clone(), item.occurrences));
                entries.push(Item {
                    path: item.path.as_str().to_owned(),
                    uuid: item.id.to_string(),
                    owner,
                    occurrences: shown,
                });
            }
            Ownership::Missing => failed.push(Refusal::Upstream(item.path.as_str().to_owned())),
            Ownership::HeldBy(owner) => failed.push(Refusal::Taken {
                path: item.path.as_str().to_owned(),
                owner,
            }),
        }
    }

    let mut batch = copy.batch();
    if let Err(error) = set_cached_owners(&mut batch, &changes).and_then(|()| batch.commit()) {
        failed.push(Refusal::Failed(error.to_string()));
    }

    // Every place the `Uuid` sits is told the new owner, so a reading of the work agrees with the
    // Vault without a refresh: the Layout copy above, and the staging of every tree that holds a
    // position. The version of a tree is still one the run that names its root commits.
    failed.extend(write_owners(workspace, kind, &moved, account));

    Ok(Outcome { entries, failed })
}

/// The Vault's answer for the entries its Layout copy names, in the order asked for.
fn exchange(
    kind: Kind,
    remote: &[Uuid],
    workspace: &Workspace,
    account: &Account,
    target: &VaultAddress,
    name: &str,
    progress: &Progress,
) -> Result<Vec<Ownership>, Refusal> {
    let ids: Vec<String> = remote.iter().map(Uuid::to_string).collect();
    let change = OwnershipChange {
        name: name.to_owned(),
        uuids: ids,
    };
    let target = target.to_string();
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|_| Refusal::Failed("the runtime could not be made".to_owned()))?;

    let answer = runtime.block_on(async {
        match kind {
            Kind::Hold => {
                action_request_ownership_async(
                    workspace,
                    account,
                    target.clone(),
                    change.clone(),
                    progress.clone(),
                )
                .await
            }
            Kind::Giveup => {
                action_giveup_ownership_async(
                    workspace,
                    account,
                    target.clone(),
                    change.clone(),
                    progress.clone(),
                )
                .await
            }
        }
    });

    answer
        .map_err(|error| Refusal::Failed(error.to_string()))
        .map(|answer| answer.outcomes())
}

/// Writes the owner each move came to into every position it names, in each tree's staging.
///
/// A position held inside a tree that is itself pinned is written as a version of that structure,
/// which takes the run's account and words. What could not be written is answered as a refusal of
/// its own: the Vault agreed to the move, and a write that did not land is said rather than hidden.
fn write_owners(
    workspace: &Workspace,
    kind: Kind,
    moved: &[(Uuid, Option<String>, Vec<Occurrence>)],
    account: &Account,
) -> Vec<Refusal> {
    let Ok(Some(layout)) = workspace.layout_if_there() else {
        return Vec::new();
    };
    let Some(index) = VCSIndex::locate(workspace.get_root()) else {
        return Vec::new();
    };
    let Ok(store) = workspace.storage_set() else {
        return Vec::new();
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return Vec::new();
    };
    let scope = entry::Scope {
        workspace,
        layout: &layout,
        index: &index,
        store: &store,
        runtime: &runtime,
    };
    let creator = account.name();
    let message = match kind {
        Kind::Hold => "hold entry",
        Kind::Giveup => "giveup entry",
    };

    let mut failed = Vec::new();
    for (id, owner, occurrences) in moved {
        for occurrence in occurrences {
            let Position::Entry { tree, path } = &occurrence.position else {
                continue;
            };
            let Some(record) = &occurrence.record else {
                continue;
            };
            let data = record.data().renewed(owner.clone(), record.version());
            if let Err(error) =
                entry::write_position(&scope, tree, path, *id, &data, &creator, message)
            {
                failed.push(Refusal::Failed(error.to_string()));
            }
        }
    }

    failed
}

/// Reads every gate for every path, and says what may move and what may not.
///
/// Nothing is moved here: a batch is judged whole before any of it is done. What a name stands for
/// is the `Uuid` it names: a path of the Layout, a position of a tree, or a plain path of a tree,
/// which stands for the tree itself. A name that is a directory brings in the positions under it
/// as well, each of them its own `Uuid`. Every `Uuid` is judged over every place it sits at, the
/// positions inside a pinned tree included.
///
/// # Errors
///
/// Returns [`WriteError::Cancelled`] when `cancellation` was set before or between the paths.
#[allow(
    clippy::too_many_arguments,
    reason = "every gate the run reads is a value it has to be handed: both Layouts, the tree reading, the rules and the watching"
)]
pub fn plan(
    kind: Kind,
    options: Options,
    workspace: &Workspace,
    layout: &Layout,
    copy: &Layout,
    me: &str,
    named: &[Named],
    diff: Option<&TreeDiff>,
    rules: &IgnoreRuleSet,
    cancellation: &Cancellation,
) -> Result<(Vec<Wanted>, Vec<Refusal>, usize), WriteError> {
    if cancellation.is_cancelled() {
        return Err(WriteError::Cancelled);
    }

    let root = normalize(workspace.get_root());
    let index = VCSIndex::locate(workspace.get_root());
    let store = workspace.storage_set().ok();
    let runtime = tokio::runtime::Runtime::new().ok();
    let scope = match (&index, &store, &runtime) {
        (Some(index), Some(store), Some(runtime)) => Some(entry::Scope {
            workspace,
            layout,
            index,
            store,
            runtime,
        }),
        _ => None,
    };

    let mut wanted = Vec::new();
    let mut failed = Vec::new();
    let mut skipped = 0;

    // The entries the run is about to move: one per `Uuid`, in the order the names named them,
    // with every place the run named it at.
    let mut order: Vec<Uuid> = Vec::new();
    let mut grouped: BTreeMap<Uuid, Vec<Occurrence>> = BTreeMap::new();

    for Named { path, direct } in named {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        match target_of(scope.as_ref(), layout, &root, path)? {
            Some((id, place)) => push_named(&mut order, &mut grouped, id, place),
            None => {
                if *direct {
                    failed.push(Refusal::Path(path.as_str().to_owned()));
                } else {
                    skipped += 1;
                }
            }
        }

        // A name that is a directory brings in every position under it, each its own `Uuid`.
        if root.join(path.to_path_buf()).is_dir() {
            for (id, place) in beneath(scope.as_ref(), layout, &root, path)? {
                push_named(&mut order, &mut grouped, id, place);
            }
        }
    }

    for id in order {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let Some(named_places) = grouped.remove(&id) else {
            continue;
        };
        let Some(first) = named_places.first() else {
            continue;
        };
        let first_path = first.path.clone();
        let places = occurrences_of(scope.as_ref(), layout, workspace, id)?;
        let upstream = match copy.entry(id) {
            Some(upstream) => Some(upstream),
            None if layout.entry(id).is_none() => position_upstream(&places),
            None => None,
        };
        let Some(upstream) = upstream else {
            failed.push(Refusal::Upstream(first_path));

            continue;
        };

        let settled = if options.force {
            Ok(())
        } else {
            settled(
                kind,
                scope.as_ref(),
                workspace,
                layout,
                diff,
                rules,
                &named_places,
                &places,
                &upstream,
            )
        };

        match settled.and_then(|()| free(kind, &first_path, &upstream, me)) {
            Ok(()) => wanted.push(Wanted {
                path: LayoutPath::new(&first_path).unwrap_or_else(|_| LayoutPath::root()),
                id,
                occurrences: places,
                named: named_places,
            }),
            Err(refusal) => failed.push(refusal),
        }
    }

    Ok((wanted, failed, skipped))
}

/// Adds one place the run named to the entry of its `Uuid`, keeping the order the names named in.
fn push_named(
    order: &mut Vec<Uuid>,
    grouped: &mut BTreeMap<Uuid, Vec<Occurrence>>,
    id: Uuid,
    place: Occurrence,
) {
    let seen = grouped.entry(id).or_default();
    if seen.iter().any(|held| held.path == place.path) {
        return;
    }

    if seen.is_empty() {
        order.push(id);
    }

    seen.push(place);
}

/// What a name stands for: the `Uuid` it names and the place it named it at.
///
/// The Layout is read first, because a path it names is an entry of its own even when a tree stands
/// over the directory. A position of a tree is that position, and a plain path a tree holds has no
/// `Uuid` of its own and stands for the tree.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] or [`WriteError::Storage`] when a structure cannot be read.
fn target_of(
    scope: Option<&entry::Scope<'_>>,
    layout: &Layout,
    root: &Path,
    path: &LayoutPath,
) -> Result<Option<(Uuid, Occurrence)>, WriteError> {
    if let Some(scope) = scope
        && let Some(located) = entry::locate(scope, path)?
    {
        let place = Occurrence {
            path: place_of(&located.position),
            position: located.position,
            version: located.data.version(),
            record: None,
        };

        return Ok(Some((located.id, place)));
    }

    if let Some(id) = layout.id_of(path)
        && let Some(data) = layout.entry(id)
    {
        return Ok(Some((
            id,
            Occurrence {
                path: path.as_str().to_owned(),
                position: Position::Layout(path.clone()),
                version: data.version(),
                record: None,
            },
        )));
    }

    // A plain path of a tree holds no `Uuid` of its own and stands for the tree, but only when
    // the work is there: a missing path is refused rather than folded into the whole tree.
    if root.join(path.to_path_buf()).exists()
        && let Some(inside) = entry::tree_of(root, path)
        && let Some(at) = inside.tree.layout_path().ok()
        && let Some(id) = layout.id_of(&at)
        && let Some(data) = layout.entry(id)
    {
        return Ok(Some((
            id,
            Occurrence {
                path: at.as_str().to_owned(),
                position: Position::Layout(at),
                version: data.version(),
                record: None,
            },
        )));
    }

    Ok(None)
}

/// The positions under `prefix`, each as the `Uuid` it names and the place it sits at.
///
/// They are read from the trees the Layout names: a position of any of them under the prefix is
/// one the run named, the ones inside a pinned tree included.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] or [`WriteError::Storage`] when a structure cannot be read.
fn beneath(
    scope: Option<&entry::Scope<'_>>,
    layout: &Layout,
    root: &Path,
    prefix: &LayoutPath,
) -> Result<Vec<(Uuid, Occurrence)>, WriteError> {
    let mut found = Vec::new();
    let Some(scope) = scope else {
        return Ok(found);
    };

    for (id, data) in layout.entries() {
        if data.kind() != EntryKind::Tree {
            continue;
        }

        let Some(at) = layout.path_of(id) else {
            continue;
        };
        let disk = root.join(at.to_path_buf());
        let Ok(tree) = Tree::open(root, &disk) else {
            continue;
        };
        let Ok(structure) = entry::base_structure(scope, &tree) else {
            continue;
        };

        for place in entry::occurrences(scope, &structure)? {
            let shown = beside(&at, &place.path);
            if !under_shown(prefix.as_str(), &shown) {
                continue;
            }

            found.push((
                place.record.id(),
                Occurrence {
                    path: shown,
                    position: Position::Entry {
                        tree: tree.clone(),
                        path: place.path,
                    },
                    version: place.record.version(),
                    record: Some(place.record),
                },
            ));
        }
    }

    Ok(found)
}

/// The record a `Uuid` without a Layout entry uses as its upstream, when only positions hold it.
///
/// The Vault's Layout keeps Layout entries only, so a `Uuid` created inside a tree never gets one
/// there, while the status reading already takes the record's owner when the local Layout does not
/// name it. The first position by tree path and then position path supplies the version and the
/// owner to judge against; no position carrying a record leaves the `Uuid` with no upstream.
fn position_upstream(places: &[Occurrence]) -> Option<MutableData> {
    let mut first: Option<((String, String), MutableData)> = None;
    for place in places {
        let Position::Entry { tree, path } = &place.position else {
            return None;
        };
        let record = place.record.as_ref()?;
        let tree_path = tree.layout_path().ok()?;
        let key = (tree_path.as_str().to_owned(), path.clone());
        if first.as_ref().is_none_or(|(seen, _)| key < *seen) {
            first = Some((key, record.data()));
        }
    }

    first.map(|(_, data)| data)
}

/// Every place `id` sits: the Layout path and every position of every tree, nested ones included.
///
/// # Errors
///
/// Returns [`WriteError::Tree`] or [`WriteError::Storage`] when a structure cannot be read.
fn occurrences_of(
    scope: Option<&entry::Scope<'_>>,
    layout: &Layout,
    workspace: &Workspace,
    id: Uuid,
) -> Result<Vec<Occurrence>, WriteError> {
    let mut found = Vec::new();

    if let Some(data) = layout.entry(id)
        && let Some(at) = layout.path_of(id)
    {
        found.push(Occurrence {
            path: at.as_str().to_owned(),
            position: Position::Layout(at),
            version: data.version(),
            record: None,
        });
    }

    let Some(scope) = scope else {
        return Ok(found);
    };

    let root = normalize(workspace.get_root());
    for (tree_id, data) in layout.entries() {
        if data.kind() != EntryKind::Tree {
            continue;
        }

        let Some(at) = layout.path_of(tree_id) else {
            continue;
        };
        let disk = root.join(at.to_path_buf());
        let Ok(tree) = Tree::open(&root, &disk) else {
            continue;
        };
        let Ok(structure) = entry::base_structure(scope, &tree) else {
            continue;
        };

        for place in entry::occurrences(scope, &structure)? {
            if place.record.id() != id {
                continue;
            }

            found.push(Occurrence {
                path: beside(&at, &place.path),
                position: Position::Entry {
                    tree: tree.clone(),
                    path: place.path,
                },
                version: place.record.version(),
                record: Some(place.record),
            });
        }
    }

    Ok(found)
}

/// The name a place is known by: a Layout path as it stands, a position under its tree's path.
fn place_of(position: &Position) -> String {
    match position {
        Position::Layout(at) => at.as_str().to_owned(),
        Position::Entry { tree, path: at } => tree
            .layout_path()
            .ok()
            .map_or_else(|| at.clone(), |tree| beside(&tree, at)),
    }
}

/// `relative` under `at`, or `relative` alone when `at` is the Workspace's own root.
fn beside(at: &LayoutPath, relative: &str) -> String {
    if at.is_root() {
        relative.to_owned()
    } else {
        format!("{}/{}", at.as_str(), relative)
    }
}

/// Whether `shown` sits strictly under `prefix`, or `prefix` names everything.
fn under_shown(prefix: &str, shown: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }

    shown
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The paths the names stand for.
///
/// A name that is a file is that file; one that is a directory is every file under it, read the way
/// the tree reading reads the tree, so what the Workspace keeps for itself is left out. A name
/// that is both is one path. A name inside a tree is kept as it stands rather than folded to the
/// tree: the plan reads it as a position of its own, or folds it to the tree when the work there is
/// a plain file.
///
/// # Errors
///
/// Returns the name that does not read, as it was given.
pub fn expand(workspace: &Workspace, cwd: &Path, names: &[String]) -> Result<Vec<Named>, String> {
    let root = normalize(workspace.get_root());
    let mut paths: BTreeMap<LayoutPath, bool> = BTreeMap::new();
    let mut walked = None;

    for given in names {
        let disk = normalize(&resolve(cwd, given));

        let relative = disk
            .strip_prefix(&root)
            .map_err(|_| given.clone())?
            .to_path_buf();
        let path = if relative.as_os_str().is_empty() {
            LayoutPath::root()
        } else {
            LayoutPath::from_relative(&relative).map_err(|_| given.clone())?
        };

        // A name that is a tree's root is the tree itself, named outright.
        if tree_under(&root, &disk).is_some_and(|tree| tree == path) {
            paths.insert(path, true);
            continue;
        }

        // A name inside a tree is one path of the work: what it stands for is the plan's to read,
        // and a name that is not on disk is refused the way a missing Layout path is.
        if entry::tree_of(&root, &path).is_some() {
            if !disk.exists() {
                return Err(given.clone());
            }
            paths.insert(path, true);
            continue;
        }

        if disk.is_file() {
            paths.insert(path, true);
            continue;
        }

        if !disk.is_dir() {
            return Err(given.clone());
        }

        let found = walked.get_or_insert_with(|| walk(&root).0);
        let prefix = if relative.as_os_str().is_empty() {
            String::new()
        } else {
            path.as_str().to_owned()
        };

        for file in found.iter() {
            if !matches!(file.kind, EntryKind::File | EntryKind::Tree) {
                continue;
            }

            if under(&prefix, &file.path) {
                paths.entry(file.path.clone()).or_insert(false);
            }
        }
    }

    Ok(paths
        .into_iter()
        .map(|(path, direct)| Named { path, direct })
        .collect())
}

/// The tree a path is in, when it is in one.
fn tree_under(root: &Path, disk: &Path) -> Option<LayoutPath> {
    let tree = Tree::locate(root, disk).ok()?;

    tree.layout_path().ok()
}

/// Which way an ownership request moves.
///
/// It is the request layer's spelling of [`Kind`]: the fields a C caller fills carry the kind the
/// library writes, while the plan and the apply take the same value.
///
/// # FFI
///
/// A `RolaWriteOwnershipKind` the caller fills, one `tag` naming which way the ownership moves.
#[lazyffi(export = RolaWriteOwnershipKind)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipKind {
    /// Take the entry for this account.
    Hold,
    /// Let the entry go.
    Giveup,
}

impl From<OwnershipKind> for Kind {
    fn from(kind: OwnershipKind) -> Self {
        match kind {
            OwnershipKind::Hold => Self::Hold,
            OwnershipKind::Giveup => Self::Giveup,
        }
    }
}

/// A request to move ownership, as JSON names it.
///
/// It is everything the request layer reads: the fields every write request carries, which way the
/// ownership moves, the names to move it for, and whether a batch that cannot be done whole is done
/// in part. The order it resolves them in is the command line's order, so a C caller and a Rust
/// caller meet the same gates.
#[derive(Debug, Clone, Deserialize)]
pub struct OwnershipRequest {
    /// The Workspace, the account, the Vault and the words every write request carries.
    #[serde(flatten)]
    pub common: Common,
    /// Which way the ownership moves.
    pub kind: OwnershipKind,
    /// The names to move the ownership for.
    ///
    /// A name is read from the Workspace's root, since a request has no directory of its own the
    /// way a command has a working directory: a relative name is work inside the Workspace, and an
    /// absolute one is taken as it stands. A file is itself, a directory is every file under it,
    /// and a request that names none plans nothing.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Whether what can be moved is moved when not every name passes its gates.
    #[serde(default)]
    pub allow_partial: bool,
}

/// An ownership request a C caller fills.
///
/// # FFI
///
/// A `RolaWriteOwnershipRequest` the caller fills. Every `const char *` is borrowed for the call
/// and released by the caller, so nothing here is freed when the call returns. `paths` is a
/// `RolaStrSpan` of the names to move the ownership for, each read from the Workspace root.
#[lazyffi(export = RolaWriteOwnershipRequest, input)]
#[derive(Debug, Clone)]
pub struct OwnershipInput {
    /// The Workspace, the account, the Vault and the words every write request carries.
    pub common: WriteCommon,
    /// Which way the ownership moves.
    pub kind: OwnershipKind,
    /// The names to move the ownership for.
    pub paths: StrSpan,
    /// Whether what can be moved is moved when not every name passes its gates.
    pub allow_partial: bool,
}

impl From<OwnershipInput> for OwnershipRequest {
    fn from(input: OwnershipInput) -> Self {
        Self {
            common: input.common.into(),
            kind: input.kind,
            paths: input.paths.into_vec(),
            allow_partial: input.allow_partial,
        }
    }
}

/// One entry a plan promised to move, as an apply is handed it back.
///
/// # FFI
///
/// A `RolaWriteOwnershipAgreed` the caller fills from what a plan answered. Both strings are
/// borrowed for the call and released by the caller.
#[lazyffi(export = RolaWriteOwnershipAgreed, input)]
#[derive(Debug, Clone)]
pub struct OwnershipAgreed {
    /// Where the entry sits in the Layout.
    pub path: String,
    /// The `Uuid` ownership is about, as text.
    pub uuid: String,
}

impl From<OwnershipAgreed> for WantedView {
    fn from(input: OwnershipAgreed) -> Self {
        Self {
            path: input.path,
            uuid: input.uuid,
        }
    }
}

/// One entry a plan means to move, as JSON names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WantedView {
    /// Where the entry sits in the Layout.
    pub path: String,
    /// The `Uuid` ownership is about, as text.
    pub uuid: String,
}

impl From<Wanted> for WantedView {
    fn from(wanted: Wanted) -> Self {
        Self {
            path: wanted.path.as_str().to_owned(),
            uuid: wanted.id.to_string(),
        }
    }
}

/// What a plan would move, what it refused, and what a directory left out.
///
/// The serde shape is what a C caller reads: `wanted` is an array of
/// `{"path":"a/b.psd","uuid":"..."}`, `refused` is the shape [`Refusal`] writes, and `skipped` is
/// how many files a name that is a directory brought in that the Layout does not name.
#[derive(Debug, Clone, Serialize)]
pub struct OwnershipPlanReport {
    /// The entries a move would act on, in the plan's path order.
    pub wanted: Vec<WantedView>,
    /// Why the gates refuse an entry, in path order.
    pub refused: Vec<Refusal>,
    /// How many files a name that is a directory brought in that the Layout does not name.
    pub skipped: usize,
}

/// What a request resolved to, and what a plan made of it.
struct Prepared {
    /// The Workspace the request names.
    workspace: Workspace,
    /// The copy of the Vault's Layout the fetch left behind.
    copy: Layout,
    /// The account the request acts as.
    account: Account,
    /// Where the Vault answers.
    target: VaultAddress,
    /// The entries a move would act on.
    wanted: Vec<Wanted>,
    /// What the gates refused.
    refused: Vec<Refusal>,
    /// How many files a directory brought in that the Layout does not name.
    skipped: usize,
}

/// The plan an apply was handed, read only for what it promised to move.
///
/// The rest of the report is not read: what this run has to agree with is the entries, and the
/// words a refusal is told in are the caller's to keep.
impl OwnershipRequest {
    /// Reads every gate the request names, and says what may move and what may not.
    ///
    /// The Vault's Layout is fetched first, since every gate is read against what it holds now, and
    /// the copy the fetch leaves here is what ownership is judged against. Nothing is moved here: a
    /// batch is judged whole before any of it is done, and what this answers is the judgment.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Offline`] when the request is offline, since no plan can be made
    /// without the fetch; [`WriteError::NoWorkspace`], [`WriteError::NoLayout`],
    /// [`WriteError::NoAccount`], [`WriteError::NoTrack`] or [`WriteError::Precondition`] when the
    /// request does not resolve; [`WriteError::Action`] when the fetch fails;
    /// [`WriteError::NotCached`] when the fetch left no copy; [`WriteError::InvalidPath`] when a
    /// name is not a file or a directory inside the Workspace; [`WriteError::Layout`] when the
    /// reading does not resolve; and [`WriteError::Cancelled`] when `cancellation` was set.
    pub fn request_plan(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<OwnershipPlanReport, WriteError> {
        let prepared = self.prepare(progress, cancellation)?;

        Ok(OwnershipPlanReport {
            wanted: prepared.wanted.into_iter().map(WantedView::from).collect(),
            refused: prepared.refused,
            skipped: prepared.skipped,
        })
    }

    /// Moves the ownership a plan named, once every gate has been read again.
    ///
    /// The gates are read exactly as [`request_plan`](Self::request_plan) reads them, because the
    /// Workspace may have changed since the plan was made: when `plan_json` is given, the entries
    /// this run would move are compared with the ones it names, and a difference is refused rather
    /// than applied. When `allow_partial` is not set and a gate refused anything, nothing moves and
    /// the refusals are the answer, since a batch that cannot be done whole is not half done. What
    /// the Vault agrees to is written into the fetched copy afterwards, so a reading next shows the
    /// ownership as it now is.
    ///
    /// # Errors
    ///
    /// Returns what [`request_plan`](Self::request_plan) returns, [`WriteError::Precondition`] when
    /// `wanted` names entries this run would not move, and [`WriteError::Cancelled`] when
    /// `cancellation` was set.
    pub fn request_apply(
        &self,
        wanted: Option<&[WantedView]>,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Outcome, WriteError> {
        let prepared = self.prepare(progress, cancellation)?;

        if let Some(wanted) = wanted.filter(|wanted| !wanted.is_empty())
            && !same_entries(&prepared.wanted, wanted)
        {
            return Err(WriteError::Precondition {
                what: "the ownership plan".to_owned(),
                reason: "the entries to move are not the ones it names".to_owned(),
            });
        }

        if !self.allow_partial && !prepared.refused.is_empty() {
            return Ok(Outcome {
                entries: Vec::new(),
                failed: prepared.refused,
            });
        }

        let Prepared {
            workspace,
            copy,
            account,
            target,
            wanted,
            mut refused,
            ..
        } = prepared;
        let mut outcome = apply(
            Kind::from(self.kind),
            wanted,
            &workspace,
            &copy,
            &account,
            &target,
            &self.common.labels.applying,
            progress,
            cancellation,
        )?;

        refused.append(&mut outcome.failed);
        outcome.failed = refused;

        Ok(outcome)
    }

    /// Reads every gate once, in the order a command reads them.
    ///
    /// A plan and an apply both begin here rather than each reading the gates its own way: an apply
    /// re-reads them because the Workspace may have changed since the plan was made, and a second
    /// reading written apart would be a second set of rules to keep right.
    fn prepare(
        &self,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Prepared, WriteError> {
        // Every gate is read against what the Vault holds now, so the fetch is not a step a plan
        // can skip: a run told to stay offline has no plan to make.
        if self.common.offline {
            return Err(WriteError::Offline);
        }
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled);
        }

        let workspace = self.common.workspace()?;
        let layout = self.common.layout(&workspace)?;
        let account = self.common.account(&workspace)?;
        let vault = self.common.vault(&workspace)?;

        // The fetch is the wait a reader watches here, and the gates after it are read on this
        // side: the bar covers both, so a reader is not shown a bar that appeared once the slow
        // half was over.
        let mut step = progress.begin(&self.common.labels.fetching, Some(2));

        action_fetch_layout(
            &workspace,
            &account,
            vault.address.to_string(),
            &crate::daemon::FetchLayoutRequest {
                name: vault.name.clone(),
            },
        )
        .map_err(|error| WriteError::Action {
            reason: error.to_string(),
        })?;
        step.advance_by(1);

        let copy = cached_copy(&workspace, &vault.name)
            .map_err(|error| WriteError::Layout {
                reason: error.to_string(),
            })?
            .ok_or(WriteError::NotCached)?;

        // A request has no working directory of its own the way a command has one, so a relative
        // name is read from the Workspace's root: work inside the Workspace is what a request can
        // name by definition, and a process directory would mean something different to every
        // caller. The root is normalized here so that the names and the tree reading agree on it.
        let root = normalize(workspace.get_root());
        let named =
            expand(&workspace, &root, &self.paths).map_err(|name| WriteError::InvalidPath {
                path: name,
                reason: "it is not a file or a directory inside the Workspace".to_owned(),
            })?;

        // The rules only govern paths the Layout does not name, and ownership is about entries it
        // does name; a rule set that cannot be read is answered as no rules, the way an empty
        // directory of them is.
        let rules = IgnoreRuleSet::load(&root.join(WORKSPACE_IGNORE_RULES_DIR), &root)
            .unwrap_or_else(|_| IgnoreRuleSet::empty());

        // A claim may be made over work written before it was locked, so only a giveup reads the
        // tree, and force moves past that reading, which is why it is not taken at all when forced.
        let diff = if self.common.force {
            None
        } else {
            Some(
                tree_diff(&layout, &workspace, ALIKE, &IgnoreRuleSet::empty()).map_err(
                    |error| WriteError::Layout {
                        reason: error.to_string(),
                    },
                )?,
            )
        };

        let (wanted, refused, skipped) = plan(
            Kind::from(self.kind),
            Options {
                force: self.common.force,
            },
            &workspace,
            &layout,
            &copy,
            &self.common.account,
            &named,
            diff.as_ref(),
            &rules,
            cancellation,
        )?;
        step.advance_by(1);

        Ok(Prepared {
            workspace,
            copy,
            account,
            target: vault.address,
            wanted,
            refused,
            skipped,
        })
    }
}

/// Whether a plan made now moves the entries `given` names.
///
/// The order is not compared, since it is the plan's own path order and a caller that reordered the
/// array still asked for the same entries. A `Uuid` is compared as a value rather than as text, so
/// the same entry written in another case is still the same entry.
fn same_entries(wanted: &[Wanted], given: &[WantedView]) -> bool {
    let now: BTreeSet<(String, Uuid)> = wanted
        .iter()
        .map(|item| (item.path.as_str().to_owned(), item.id))
        .collect();
    let then: BTreeSet<(String, Uuid)> = given
        .iter()
        .filter_map(|view| {
            Uuid::parse_str(&view.uuid)
                .ok()
                .map(|id| (view.path.clone(), id))
        })
        .collect();

    then.len() == given.len() && now == then
}

/// Plans the ownership moves a request names, without moving any.
///
/// # FFI
///
/// `request` is a `RolaWriteOwnershipRequest` the caller fills and keeps; every `const char *` in
/// it is borrowed for the call and released by the caller. A relative name in `paths` is read from
/// the Workspace's root, not from the process's working directory, and an absolute one is taken as
/// it stands.
///
/// A `RolaWriteOwnershipPlan *` the caller releases with `free_rola_write_ownership_plan` answers
/// it: `_wanted_count` and `_wanted_at` name each entry the move would act on, `_refused_count` and
/// `_refused_at` name why the gates refuse one, and `_skipped` is how many files a directory
/// brought in that the Layout does not name.
///
/// # Errors
///
/// Returns a `RolaWriteError *` the caller releases with `free_rola_write_error`. The tag is
/// [`WriteError`]'s: `Offline` when the request is offline, `NoWorkspace`, `NoLayout`, `NoAccount`,
/// `NoTrack` or `Precondition` when it does not resolve, `Action` when the fetch fails, `NotCached`
/// when the fetch left no copy, `InvalidPath` when a name is not inside the Workspace, `Layout`
/// when the reading does not resolve, and `Cancelled` when `cancellation` was set.
#[lazyffi(export = rola_write_ownership_plan)]
pub fn ownership_plan_at(
    request: &OwnershipInput,
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteOwnershipPlan, WriteError> {
    let request: OwnershipRequest = request.clone().into();
    let watched = crate::write::progress::watching(progress);
    let report = request.request_plan(&watched, cancellation)?;

    Ok(WriteOwnershipPlan::of(&report))
}

/// Moves the ownership a request names and a plan agreed to.
///
/// # FFI
///
/// `request` is the `RolaWriteOwnershipRequest` [`ownership_plan_at`] reads, with the same rule for
/// a relative `paths` entry. `wanted` and `wanted_len` are the caller's array of the entries the
/// plan promised to move, borrowed for the call, and a length of zero asks for the plan to be made
/// again and applied without comparing.
///
/// A `RolaWriteOwnershipApply *` the caller releases with `free_rola_write_ownership_apply`
/// answers it: `_entry_count` and `_entry_at` name each entry the Vault moved, with `owner` empty
/// when nobody holds it, and `_failed_count` and `_failed_at` name what was refused.
///
/// # Errors
///
/// Returns a `RolaWriteError *` the caller releases with `free_rola_write_error`, with what
/// [`ownership_plan_at`] names, and `Precondition` when `wanted` names entries this run would not
/// move.
#[lazyffi(export = rola_write_ownership_apply)]
pub fn ownership_apply_at(
    request: &OwnershipInput,
    wanted: &[OwnershipAgreed],
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteOwnershipApply, WriteError> {
    let request: OwnershipRequest = request.clone().into();
    let agreed: Vec<WantedView> = wanted.iter().cloned().map(WantedView::from).collect();
    let watched = crate::write::progress::watching(progress);
    let outcome = request.request_apply(
        (!agreed.is_empty()).then_some(agreed.as_slice()),
        &watched,
        cancellation,
    )?;

    Ok(WriteOwnershipApply::of(&outcome))
}

/// One entry an ownership plan means to move.
///
/// # FFI
///
/// A `RolaWriteOwnershipWanted *` the caller releases with `free_rola_write_ownership_wanted`.
/// `_path` and `_uuid` each return a `char *` the caller releases with `free_string`.
#[lazyffi(export = RolaWriteOwnershipWanted)]
#[derive(Debug, Clone, Default)]
pub struct WriteOwnershipWanted {
    /// Where the entry sits in the Layout.
    path: String,
    /// The `Uuid` ownership is about, as text.
    uuid: String,
}

impl WriteOwnershipWanted {
    /// One entry a plan names.
    fn of(wanted: &WantedView) -> Self {
        Self {
            path: wanted.path.clone(),
            uuid: wanted.uuid.clone(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteOwnershipWanted {
    /// Where the entry sits in the Layout.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The `Uuid` ownership is about, as text.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.uuid.clone()
    }
}

/// Why an entry's ownership may not be moved, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteOwnershipRefusal *` the caller releases with `free_rola_write_ownership_refusal`.
/// `_kind`, `_path`, `_owner` and `_cause` each return a `char *` the caller releases with
/// `free_string`; `_path` is empty when the refusal names no entry, `_owner` is empty when nobody
/// holds the entry, and `_cause` is empty unless the refusal carries a failure's words.
#[lazyffi(export = RolaWriteOwnershipRefusal)]
#[derive(Debug, Clone, Default)]
pub struct WriteOwnershipRefusal {
    /// The kind of refusal, as its word.
    kind: String,
    /// The path the refusal names, empty when it names none.
    path: String,
    /// The account that holds the entry, empty when it names none.
    owner: String,
    /// The failure's words, empty when the refusal carries none.
    cause: String,
}

impl WriteOwnershipRefusal {
    /// One refusal, as a C caller reads it.
    fn of(refusal: &Refusal) -> Self {
        let (kind, path, owner, cause) = match refusal {
            Refusal::Path(path) => ("path", path.clone(), String::new(), String::new()),
            Refusal::Upstream(path) => ("upstream", path.clone(), String::new(), String::new()),
            Refusal::Version(path) => ("version", path.clone(), String::new(), String::new()),
            Refusal::Changed(path) => ("changed", path.clone(), String::new(), String::new()),
            Refusal::Taken { path, owner } => ("taken", path.clone(), owner.clone(), String::new()),
            Refusal::NotHeld { path, owner } => (
                "not_held",
                path.clone(),
                owner.clone().unwrap_or_default(),
                String::new(),
            ),
            Refusal::Failed(cause) => ("failed", String::new(), String::new(), cause.clone()),
        };

        Self {
            kind: kind.to_owned(),
            path,
            owner,
            cause,
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteOwnershipRefusal {
    /// The kind of refusal, as its word.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// The path the refusal names, or an empty string when it names none.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The account that holds the entry, or an empty string when it names none.
    #[must_use]
    pub fn owner(&self) -> String {
        self.owner.clone()
    }

    /// The failure's words, or an empty string when the refusal carries none.
    #[must_use]
    pub fn cause(&self) -> String {
        self.cause.clone()
    }
}

/// What an ownership plan would move, what it refused, and what it skipped.
///
/// # FFI
///
/// A `RolaWriteOwnershipPlan *` the caller releases with `free_rola_write_ownership_plan`.
/// `_wanted_count` and `_wanted_at` answer the entries a move would act on, each a
/// `RolaWriteOwnershipWanted *` released with `free_rola_write_ownership_wanted`; `_refused_count`
/// and `_refused_at` answer the refusals, each a `RolaWriteOwnershipRefusal *` released with
/// `free_rola_write_ownership_refusal`; and `_skipped` is how many files a directory brought in
/// that the Layout does not name.
#[lazyffi(export = RolaWriteOwnershipPlan)]
#[derive(Debug, Clone, Default)]
pub struct WriteOwnershipPlan {
    /// The entries a move would act on, in the plan's path order.
    wanted: Vec<WriteOwnershipWanted>,
    /// Why the gates refuse an entry, in path order.
    refused: Vec<WriteOwnershipRefusal>,
    /// How many files a directory brought in that the Layout does not name.
    skipped: usize,
}

impl WriteOwnershipPlan {
    /// The answer a plan is handed over as.
    fn of(report: &OwnershipPlanReport) -> Self {
        Self {
            wanted: report.wanted.iter().map(WriteOwnershipWanted::of).collect(),
            refused: report
                .refused
                .iter()
                .map(WriteOwnershipRefusal::of)
                .collect(),
            skipped: report.skipped,
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteOwnershipPlan {
    /// How many entries a move would act on.
    #[must_use]
    pub const fn wanted_count(&self) -> usize {
        self.wanted.len()
    }

    /// One entry a move would act on, or null past the end.
    #[must_use]
    pub fn wanted_at(&self, index: usize) -> Option<WriteOwnershipWanted> {
        self.wanted.get(index).cloned()
    }

    /// How many entries the gates refuse.
    #[must_use]
    pub const fn refused_count(&self) -> usize {
        self.refused.len()
    }

    /// One refusal, or null past the end.
    #[must_use]
    pub fn refused_at(&self, index: usize) -> Option<WriteOwnershipRefusal> {
        self.refused.get(index).cloned()
    }

    /// How many files a directory brought in that the Layout does not name.
    #[must_use]
    pub const fn skipped(&self) -> usize {
        self.skipped
    }
}

/// One entry whose ownership the Vault agreed to move.
///
/// # FFI
///
/// A `RolaWriteOwnershipEntry *` the caller releases with `free_rola_write_ownership_entry`.
/// `_path`, `_uuid` and `_owner` each return a `char *` the caller releases with `free_string`;
/// `_owner` is empty when nobody holds the entry.
#[lazyffi(export = RolaWriteOwnershipEntry)]
#[derive(Debug, Clone, Default)]
pub struct WriteOwnershipEntry {
    /// The path the entry is named at.
    path: String,
    /// The entry's `Uuid`.
    uuid: String,
    /// The owner the Vault answered with, empty when nobody holds it.
    owner: String,
}

impl WriteOwnershipEntry {
    /// One moved entry, as a C caller reads it.
    fn of(item: &Item) -> Self {
        Self {
            path: item.path.clone(),
            uuid: item.uuid.clone(),
            owner: item.owner.clone().unwrap_or_default(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteOwnershipEntry {
    /// The path the entry is named at.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The entry's `Uuid`.
    #[must_use]
    pub fn uuid(&self) -> String {
        self.uuid.clone()
    }

    /// The owner the Vault answered with, or an empty string when nobody holds it.
    #[must_use]
    pub fn owner(&self) -> String {
        self.owner.clone()
    }
}

/// What an ownership move came to.
///
/// # FFI
///
/// A `RolaWriteOwnershipApply *` the caller releases with `free_rola_write_ownership_apply`.
/// `_entry_count` and `_entry_at` answer the entries the Vault moved, each a
/// `RolaWriteOwnershipEntry *` released with `free_rola_write_ownership_entry`; `_failed_count`
/// and `_failed_at` answer the refusals, each a `RolaWriteOwnershipRefusal *` released with
/// `free_rola_write_ownership_refusal`.
#[lazyffi(export = RolaWriteOwnershipApply)]
#[derive(Debug, Clone, Default)]
pub struct WriteOwnershipApply {
    /// The entries the Vault moved.
    entries: Vec<WriteOwnershipEntry>,
    /// What was refused.
    failed: Vec<WriteOwnershipRefusal>,
}

impl WriteOwnershipApply {
    /// The answer a move is handed over as.
    fn of(outcome: &Outcome) -> Self {
        Self {
            entries: outcome
                .entries
                .iter()
                .map(WriteOwnershipEntry::of)
                .collect(),
            failed: outcome
                .failed
                .iter()
                .map(WriteOwnershipRefusal::of)
                .collect(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteOwnershipApply {
    /// How many entries the Vault moved.
    #[must_use]
    pub const fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// One entry the Vault moved, or null past the end.
    #[must_use]
    pub fn entry_at(&self, index: usize) -> Option<WriteOwnershipEntry> {
        self.entries.get(index).cloned()
    }

    /// How many entries were refused.
    #[must_use]
    pub const fn failed_count(&self) -> usize {
        self.failed.len()
    }

    /// One refusal, or null past the end.
    #[must_use]
    pub fn failed_at(&self, index: usize) -> Option<WriteOwnershipRefusal> {
        self.failed.get(index).cloned()
    }
}

/// Reads the versions and, for a giveup, the work, of every place the entry is at.
///
/// A claim is made over work written before it was locked, so a hold reads only the version of the
/// places the run named. Letting go insists every place of the entry agrees with what is being
/// handed over: each is at the Vault's version, and the work at each is what it records.
#[allow(
    clippy::too_many_arguments,
    reason = "the run reads the gates of every place against the one version being handed over"
)]
fn settled(
    kind: Kind,
    scope: Option<&entry::Scope<'_>>,
    workspace: &Workspace,
    layout: &Layout,
    diff: Option<&TreeDiff>,
    rules: &IgnoreRuleSet,
    named: &[Occurrence],
    places: &[Occurrence],
    upstream: &MutableData,
) -> Result<(), Refusal> {
    let read = match kind {
        Kind::Hold => named,
        Kind::Giveup => places,
    };

    for place in read {
        if place.version != upstream.version() {
            return Err(Refusal::Version(place.path.clone()));
        }
    }

    if kind == Kind::Hold {
        return Ok(());
    }

    for place in places {
        if !clean(workspace, layout, scope, place, diff, rules) {
            return Err(Refusal::Changed(place.path.clone()));
        }
    }

    Ok(())
}

/// Whether the work at one place of an entry is what that place records.
fn clean(
    workspace: &Workspace,
    layout: &Layout,
    scope: Option<&entry::Scope<'_>>,
    place: &Occurrence,
    diff: Option<&TreeDiff>,
    rules: &IgnoreRuleSet,
) -> bool {
    match &place.position {
        Position::Layout(path) => {
            !diff.is_some_and(|diff| diff.modified.contains(path))
                && !tree_changed(workspace, layout, path, rules)
        }
        Position::Entry { tree, path } => {
            let (Some(scope), Some(record)) = (scope, &place.record) else {
                return false;
            };
            let Ok(at) = LayoutPath::new(path) else {
                return false;
            };

            content_matches(scope, record, &tree.root().join(at.to_path_buf()), rules)
        }
    }
}

/// Whether the work at `disk` is the content `record` pins.
///
/// A position pinning a file is the bytes of the file, and one pinning a tree is the structure the
/// work under the path builds. What is not that content is work of one's own and is left alone.
fn content_matches(
    scope: &entry::Scope<'_>,
    record: &EntryRecord,
    disk: &Path,
    rules: &IgnoreRuleSet,
) -> bool {
    if record.is_tree() {
        let Ok(inner) = scope
            .runtime
            .block_on(TreeReader::new(scope.store, *record.projection()).structure())
        else {
            return false;
        };
        let rules = TreeRules::workspace(disk, rules.clone());
        let positions = scope
            .runtime
            .block_on(pinned_positions(scope.store, &inner));
        let Ok(scanned) = scan_positions(disk, &rules, &Cache::empty(), &positions, false) else {
            return false;
        };

        return scanned.structure.entries() == inner.entries();
    }

    fingerprint::read(disk).is_ok_and(|found| Key::new(found.digest()) == *record.projection())
}

/// Whether a tree's work is not what the Layout records.
fn tree_changed(
    workspace: &Workspace,
    layout: &Layout,
    path: &LayoutPath,
    rules: &IgnoreRuleSet,
) -> bool {
    if !layout
        .id_of(path)
        .and_then(|id| layout.entry(id))
        .is_some_and(|data| data.kind() == EntryKind::Tree)
    {
        return false;
    }

    let root = workspace.get_root();
    let disk = root.join(path.to_path_buf());
    let Ok(tree) = Tree::open(root, &disk) else {
        return true;
    };

    let staging = tree.staging();
    if staging.description().unwrap_or(None).is_some() {
        return true;
    }
    if !staging.conflicts().unwrap_or_default().is_empty() {
        return true;
    }

    let Ok(store) = workspace.storage_set() else {
        return false;
    };
    let Ok(runtime) = tokio::runtime::Runtime::new() else {
        return false;
    };
    let Ok(Some(recorded)) = runtime.block_on(tree.baseline().structure(&store)) else {
        return false;
    };

    // What the staging holds on top of the recorded version is unrecorded work, save for who holds
    // each position: ownership is written to the staging of the tree and is a cache of the Vault's
    // own answer, so a handover of one's own does not make the tree one that disagrees.
    if let Ok(Some(staged)) = staging.structure()
        && beyond_owners(&recorded, &staged)
    {
        return true;
    }

    let Ok(rules) = tree.rules(rules.clone()) else {
        return true;
    };
    let positions = runtime.block_on(pinned_positions(&store, &recorded));
    let Ok(scanned) = tree.scan_positions(&positions, &rules, false) else {
        return true;
    };

    !crate::tree::diff(&recorded, &scanned.structure).is_empty()
}

/// Whether the two structures differ in more than who holds each position.
fn beyond_owners(recorded: &TreeStructure, staged: &TreeStructure) -> bool {
    crate::tree::diff(recorded, staged)
        .into_iter()
        .any(|change| {
            let was = recorded.entry(&change.path).and_then(TreeEntry::record);
            let now = staged.entry(&change.path).and_then(TreeEntry::record);

            match (was, now) {
                (Some(was), Some(now)) => !same_but_owner(was, now),
                _ => true,
            }
        })
}

/// Whether the two records say the same, save for who holds the position.
fn same_but_owner(was: &EntryRecord, now: &EntryRecord) -> bool {
    was.id() == now.id()
        && was.kind() == now.kind()
        && was.version() == now.version()
        && was.description() == now.description()
        && was.preference() == now.preference()
        && was.projection() == now.projection()
        && was.pinned_description() == now.pinned_description()
}

/// Reads who holds it, which is the gate force does not move.
fn free(kind: Kind, path: &str, upstream: &MutableData, me: &str) -> Result<(), Refusal> {
    let named = path.to_owned();

    match (kind, upstream.owner()) {
        (Kind::Hold, None) => Ok(()),
        (Kind::Hold, Some(owner)) => Err(Refusal::Taken {
            path: named,
            owner: owner.to_owned(),
        }),
        (Kind::Giveup, Some(owner)) if owner == me => Ok(()),
        (Kind::Giveup, owner) => Err(Refusal::NotHeld {
            path: named,
            owner: owner.map(str::to_owned),
        }),
    }
}

/// The path `name` names, made absolute against the directory the run was made in.
fn resolve(cwd: &Path, name: &str) -> PathBuf {
    if Path::new(name).is_absolute() {
        PathBuf::from(name)
    } else {
        cwd.join(name)
    }
}

/// Whether `path` sits under the directory whose prefix is `prefix`.
fn under(prefix: &str, path: &LayoutPath) -> bool {
    if prefix.is_empty() {
        return true;
    }

    path.as_str()
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::Key;
    use rorolala_tree::{EntryRecord, FileMode, Staging, TreeEntry, TreeStructure};
    use rorolala_utils_location::Locate as _;
    use rorolala_utils_progress::Progress;
    use rorolala_vcs::{ComputeBlake3, Creator, Message, VCSIndex, Version};
    use rorolala_workspace::Workspace;
    use rorolala_workspace_analyze::{TreeDiff, fingerprint};
    use uuid::Uuid;

    use super::{
        Kind, Named, Options, OwnershipKind, OwnershipRequest, Refusal, Wanted, WantedView, apply,
        expand, plan, resolve, same_entries, under,
    };
    use crate::write::request::Common;
    use crate::write::{Cancellation, WriteError};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-ownership-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a scratch directory");

        dir
    }

    /// A Layout holding one entry at `path`, held by `owner` when one is named.
    fn lay(
        layout: &Layout,
        id: Uuid,
        path: &str,
        version: [u8; 32],
        owner: Option<&str>,
        kind: EntryKind,
    ) {
        layout
            .create_entry(
                id,
                MutableData::new(owner.map(str::to_owned), version, String::new()).with_kind(kind),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(path).unwrap(), id)
            .unwrap();
    }

    /// The path `text` names.
    fn at(text: &str) -> LayoutPath {
        LayoutPath::new(text).unwrap()
    }

    /// The names a run is given, each with whether it named the path outright.
    fn naming(words: &[(&str, bool)]) -> Vec<Named> {
        words
            .iter()
            .map(|(word, direct)| Named {
                path: at(word),
                direct: *direct,
            })
            .collect()
    }

    #[test]
    fn a_hold_reads_every_gate_before_it_moves_anything() {
        let root = scratch("hold");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        lay(
            &layout,
            Uuid::from_u128(101),
            "a.psd",
            [1; 32],
            None,
            EntryKind::File,
        );
        lay(
            &layout,
            Uuid::from_u128(102),
            "b.psd",
            [2; 32],
            None,
            EntryKind::File,
        );
        lay(
            &layout,
            Uuid::from_u128(104),
            "d.psd",
            [4; 32],
            None,
            EntryKind::File,
        );
        lay(
            &layout,
            Uuid::from_u128(105),
            "e.psd",
            [5; 32],
            None,
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(101),
            "a.psd",
            [1; 32],
            None,
            EntryKind::File,
        );
        // The copy names another version than the one that is here.
        lay(
            &copy,
            Uuid::from_u128(102),
            "b.psd",
            [20; 32],
            None,
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(105),
            "e.psd",
            [5; 32],
            Some("bob"),
            EntryKind::File,
        );
        let named = naming(&[
            ("a.psd", true),
            ("b.psd", true),
            ("missing.psd", true),
            ("plain", false),
            ("d.psd", true),
            ("e.psd", true),
        ]);

        let (wanted, refused, skipped) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].path.as_str(), "a.psd");
        assert_eq!(skipped, 1);
        assert!(refused.iter().any(|r| matches!(r, Refusal::Version(_))));
        assert!(refused.iter().any(|r| matches!(r, Refusal::Path(_))));
        assert!(refused.iter().any(|r| matches!(r, Refusal::Upstream(_))));
        assert!(refused.iter().any(|r| matches!(r, Refusal::Taken { .. })));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_giveup_reads_the_tree_and_who_holds_it() {
        let root = scratch("giveup");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        lay(
            &layout,
            Uuid::from_u128(201),
            "f.psd",
            [6; 32],
            Some("me"),
            EntryKind::File,
        );
        lay(
            &layout,
            Uuid::from_u128(202),
            "g.psd",
            [7; 32],
            Some("bob"),
            EntryKind::File,
        );
        lay(
            &layout,
            Uuid::from_u128(203),
            "h.psd",
            [8; 32],
            Some("me"),
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(201),
            "f.psd",
            [6; 32],
            Some("me"),
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(202),
            "g.psd",
            [7; 32],
            Some("bob"),
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(203),
            "h.psd",
            [8; 32],
            Some("me"),
            EntryKind::File,
        );
        // A tree on disk with no baseline: the tree reading cannot say it is unchanged.
        lay(
            &layout,
            Uuid::from_u128(204),
            "grove",
            [9; 32],
            Some("me"),
            EntryKind::Tree,
        );
        lay(
            &copy,
            Uuid::from_u128(204),
            "grove",
            [9; 32],
            Some("me"),
            EntryKind::Tree,
        );
        fs::create_dir_all(root.join("grove")).unwrap();
        Staging::new(&root.join("grove")).ensure_store().unwrap();
        let mut diff = TreeDiff::default();
        diff.modified.push(at("h.psd"));
        let named = naming(&[
            ("f.psd", true),
            ("g.psd", true),
            ("h.psd", true),
            ("grove", true),
        ]);

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&diff),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert!(wanted.iter().any(|item| item.path.as_str() == "f.psd"));
        assert!(refused.iter().any(|r| matches!(r, Refusal::Changed(_))));
        assert!(refused.iter().any(|r| matches!(r, Refusal::NotHeld { .. })));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_forced_run_past_a_missing_version_still_reads_the_holder() {
        let root = scratch("force");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        lay(
            &layout,
            Uuid::from_u128(301),
            "a.psd",
            [1; 32],
            None,
            EntryKind::File,
        );
        lay(
            &copy,
            Uuid::from_u128(301),
            "a.psd",
            [2; 32],
            None,
            EntryKind::File,
        );
        let named = vec![Named {
            path: at("a.psd"),
            direct: true,
        }];

        let (wanted, refused, _) = plan(
            Kind::Hold,
            Options { force: true },
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert_eq!(wanted.len(), 1);
        assert_eq!(refused.len(), 0);

        let cancellation = Cancellation::new();
        cancellation.cancel();
        assert!(matches!(
            plan(
                Kind::Hold,
                Options::default(),
                &workspace,
                &layout,
                &copy,
                "me",
                &named,
                None,
                &rorolala_ignore::IgnoreRuleSet::empty(),
                &cancellation,
            ),
            Err(crate::write::WriteError::Cancelled)
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_name_brings_in_every_file_under_it() {
        let root = scratch("dir");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        fs::create_dir_all(root.join("plain/sub")).unwrap();
        fs::write(root.join("plain/sub/one.psd"), b"x").unwrap();

        let named = expand(&workspace, &root, &["plain".to_owned()]).unwrap();
        let found = named
            .iter()
            .find(|named| named.path.as_str() == "plain/sub/one.psd")
            .expect("the file under the directory");

        assert!(!found.direct);

        // The root itself is every file under the Workspace.
        let all = expand(&workspace, &root, &[String::new()]).unwrap();
        assert_ne!(all.len(), 0);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_name_reads_against_the_run_and_only_under_its_prefix() {
        let cwd = std::path::Path::new("base");
        let absolute = std::env::temp_dir();

        assert_eq!(resolve(cwd, "a"), cwd.join("a"));
        assert_eq!(resolve(cwd, absolute.to_str().unwrap()), absolute);
        assert!(under("", &at("any/where")));
        assert!(under("a", &at("a/b")));
        assert!(!under("a", &at("a")));
        assert!(!under("a", &at("ab")));
        assert!(!under("a/b", &at("a")));
    }

    #[test]
    fn a_request_that_may_not_reach_a_vault_plans_nothing() {
        let offline = OwnershipRequest {
            common: Common {
                offline: true,
                ..Default::default()
            },
            kind: OwnershipKind::Hold,
            paths: Vec::new(),
            allow_partial: false,
        };

        assert!(matches!(
            offline.request_plan(&Progress::silent(), &Cancellation::new()),
            Err(WriteError::Offline)
        ));
        assert!(matches!(
            offline.request_apply(None, &Progress::silent(), &Cancellation::new()),
            Err(WriteError::Offline)
        ));

        let cancellation = Cancellation::new();
        cancellation.cancel();
        let stopped = OwnershipRequest {
            common: Common::default(),
            kind: OwnershipKind::Giveup,
            paths: Vec::new(),
            allow_partial: false,
        };
        assert!(matches!(
            stopped.request_plan(&Progress::silent(), &cancellation),
            Err(WriteError::Cancelled)
        ));
    }

    /// A name outside or under a tree that is not there is refused, while an existing plain path
    /// under a tree is kept.
    #[test]
    fn a_name_outside_or_missing_is_refused() {
        let root = scratch("outside");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let outside = std::env::temp_dir().join(format!("rola-cov-outside-{}.psd", Uuid::new_v4()));
        fs::write(&outside, b"x").unwrap();

        assert!(expand(&workspace, &root, &[outside.to_str().unwrap().to_owned()]).is_err());
        let missing = root.join("missing.psd");
        assert!(expand(&workspace, &root, &[missing.to_str().unwrap().to_owned()]).is_err());

        let tree = root.join("main");
        fs::create_dir_all(tree.join("plain-dir")).unwrap();
        Staging::new(&tree).ensure_store().unwrap();
        assert!(expand(&workspace, &root, &["main/missing.psd".to_owned()]).is_err());
        let named = expand(&workspace, &root, &["main/plain-dir".to_owned()]).unwrap();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].path.as_str(), "main/plain-dir");

        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(601),
                "main",
                [0; 32],
                None,
                EntryKind::Tree,
            );
        }
        let (wanted, refused, _) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &naming(&[("main/missing.psd", true)]),
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(wanted.is_empty());
        assert!(
            refused.iter().any(
                |refusal| matches!(refusal, Refusal::Path(path) if path == "main/missing.psd")
            )
        );

        let _ = fs::remove_file(&outside);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_apply_with_nothing_to_move_or_one_that_stopped_moves_nothing() {
        let root = scratch("apply");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        let account = rorolala_auth::Account::from_key_path("me", root.join("key.pem"));
        let target =
            rorolala_protocol::VaultAddress::from(std::net::SocketAddr::from(([127, 0, 0, 1], 1)));
        let progress = Progress::silent();

        let none = apply(
            Kind::Hold,
            Vec::new(),
            &workspace,
            &copy,
            &account,
            &target,
            "an apply",
            &progress,
            &Cancellation::new(),
        )
        .unwrap();
        assert_eq!(none.entries.len(), 0);

        let cancellation = Cancellation::new();
        cancellation.cancel();
        assert!(matches!(
            apply(
                Kind::Giveup,
                vec![Wanted {
                    path: at("a.psd"),
                    id: Uuid::from_u128(1),
                    occurrences: Vec::new(),
                    named: Vec::new(),
                }],
                &workspace,
                &copy,
                &account,
                &target,
                "an apply",
                &progress,
                &cancellation,
            ),
            Err(WriteError::Cancelled)
        ));

        let _ = fs::remove_dir_all(&root);
    }

    /// A tree's root is named outright, and a name under it is kept for the plan to read as a
    /// position of its own or fold to the tree.
    #[test]
    fn a_tree_root_is_named_and_a_name_under_it_is_kept() {
        let root = scratch("tree");
        Workspace::create(&root).expect("a Workspace");
        let workspace = Workspace::locate(&root).expect("the Workspace is there");
        let tree = root.join("main");
        fs::create_dir_all(tree.join("sub")).expect("a tree's directory");
        Staging::new(&tree).ensure_store().expect("a tree's mark");
        fs::write(root.join("beside.psd"), b"x").expect("a file beside the tree");

        let named = |name: &str| {
            expand(&workspace, &root, &[name.to_owned()])
                .expect("the name reads")
                .into_iter()
                .map(|named| (named.path.as_str().to_owned(), named.direct))
                .collect::<Vec<_>>()
        };

        assert_eq!(named("main"), vec![("main".to_owned(), true)]);
        assert_eq!(named("main/sub"), vec![("main/sub".to_owned(), true)]);
        assert_eq!(named("beside.psd"), vec![("beside.psd".to_owned(), true)]);

        let _ = fs::remove_dir_all(&root);
    }

    /// A plan names entries rather than text: the order and the `Uuid` case are not part of what it
    /// agrees to, while an entry it does not name is not the plan.
    #[test]
    fn a_plan_is_the_entries_it_names() {
        let first = Uuid::from_u128(7);
        let second = Uuid::from_u128(8);
        let wanted = vec![
            Wanted {
                path: LayoutPath::new("a/b.psd").expect("a path"),
                id: first,
                occurrences: Vec::new(),
                named: Vec::new(),
            },
            Wanted {
                path: LayoutPath::new("c/d.psd").expect("a path"),
                id: second,
                occurrences: Vec::new(),
                named: Vec::new(),
            },
        ];
        let view = |path: &str, uuid: &str| WantedView {
            path: path.to_owned(),
            uuid: uuid.to_owned(),
        };

        assert!(same_entries(
            &wanted,
            &[
                view("c/d.psd", &second.to_string()),
                view("a/b.psd", &first.to_string()),
            ]
        ));
        assert!(same_entries(
            &wanted,
            &[
                view("c/d.psd", &second.to_string().to_uppercase()),
                view("a/b.psd", &first.to_string().to_uppercase()),
            ]
        ));
        assert!(!same_entries(
            &wanted,
            &[
                view("c/d.psd", &second.to_string()),
                view("a/b.psd", &Uuid::from_u128(9).to_string()),
            ]
        ));
        assert!(!same_entries(
            &wanted,
            &[view("c/d.psd", &second.to_string())]
        ));
        assert!(!same_entries(&wanted, &[]));
    }

    /// A tree at `at` with `entries` staged, the work already written where the paths name it.
    fn tree_holding(root: &Path, at: &str, entries: Vec<(String, EntryRecord)>) {
        let disk = root.join(at);
        fs::create_dir_all(&disk).expect("a tree's directory");
        Staging::new(&disk).ensure_store().expect("a tree's mark");
        let structure = TreeStructure::build(
            None,
            entries
                .into_iter()
                .map(|(path, record)| TreeEntry::entry(path, record)),
        )
        .expect("a structure");
        Staging::new(&disk)
            .write_structure(&structure)
            .expect("a staged structure");
    }

    /// The key `content` projects to, written down beside the work for a reading to hash.
    fn projects(root: &Path, name: &str, content: &[u8]) -> Key {
        let at = root.join(name);
        fs::write(&at, content).expect("the pinned content");

        Key::new(fingerprint::read(&at).expect("the content reads").digest())
    }

    /// The record of `id` at `version`, projecting to what `key` names.
    fn pinning(id: u128, version: [u8; 32], key: Key) -> EntryRecord {
        EntryRecord::of(
            Uuid::from_u128(id),
            &MutableData::new(None, version, String::new()),
            key,
        )
        .expect("a record")
    }

    /// The record of `id` at `version`, held by `owner` and projecting to what `key` names.
    fn owned_pin(id: u128, version: [u8; 32], owner: Option<&str>, key: Key) -> EntryRecord {
        EntryRecord::of(
            Uuid::from_u128(id),
            &MutableData::new(owner.map(str::to_owned), version, String::new()),
            key,
        )
        .expect("a record")
    }

    /// A version whose variant names `storage` as what the version holds.
    fn version_of(root: &Path, storage: [u8; 32]) -> [u8; 32] {
        let index = VCSIndex::create(root.join(".rola/index"));
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let creator = Creator::try_from("me").expect("a creator");
        let message = Message::try_from("did").expect("a message");
        runtime
            .block_on(index.write(Version::root()))
            .expect("the root version");
        let variant = Version::root().new_variant(
            storage,
            creator.compute_blake3(),
            message.compute_blake3(),
        );
        runtime.block_on(index.write(creator)).expect("the creator");
        runtime.block_on(index.write(message)).expect("the message");
        runtime
            .block_on(index.write(variant.clone()))
            .expect("the variant");
        let version = variant.new_version();
        let key = runtime.block_on(index.write(version)).expect("the version");

        *key.digest()
    }

    /// The same `Uuid` at the Layout and at two trees: a giveup judges every place it sits.
    #[test]
    fn a_giveup_reads_every_place_an_entry_sits_and_refuses_the_modified_one() {
        let root = scratch("places");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(1),
                "doc.psd",
                [1; 32],
                Some("me"),
                EntryKind::File,
            );
        }
        fs::write(root.join("doc.psd"), b"one").unwrap();
        let pinned = projects(&root, "pinned-one", b"one");
        for (at, number, work) in [
            ("ta", 20_u128, b"one".as_slice()),
            ("tb", 21, b"the work here is not what it pins"),
        ] {
            fs::create_dir_all(root.join(at)).unwrap();
            fs::write(root.join(at).join("doc.psd"), work).unwrap();
            tree_holding(
                &root,
                at,
                vec![("doc.psd".to_owned(), pinning(1, [1; 32], pinned))],
            );
            for held in [&layout, &copy] {
                lay(
                    held,
                    Uuid::from_u128(number),
                    at,
                    [2; 32],
                    None,
                    EntryKind::Tree,
                );
            }
        }
        let named = naming(&[("doc.psd", true)]);

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert!(wanted.is_empty());
        assert!(
            refused
                .iter()
                .any(|refusal| matches!(refusal, Refusal::Changed(path) if path == "tb/doc.psd"))
        );

        // `--force` moves past the work, and a holder it does not move past.
        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options { force: true },
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].occurrences.len(), 3);
        assert!(refused.is_empty());

        copy.update_entry(
            Uuid::from_u128(1),
            MutableData::new(Some("bob".to_owned()), [1; 32], String::new())
                .with_kind(EntryKind::File),
        )
        .unwrap();
        let (_, refused, _) = plan(
            Kind::Giveup,
            Options { force: true },
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert!(
            refused
                .iter()
                .any(|refusal| matches!(refusal, Refusal::NotHeld { .. }))
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// A claim reads the version of the place it named, and nothing more; letting go reads them all.
    #[test]
    fn a_hold_reads_only_the_version_of_the_place_it_named() {
        let root = scratch("named");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(1),
                "doc.psd",
                [1; 32],
                None,
                EntryKind::File,
            );
        }
        fs::write(root.join("doc.psd"), b"one").unwrap();
        // The position of `ta` is at another version than the Vault names.
        let pinned = projects(&root, "pinned-one", b"one");
        fs::create_dir_all(root.join("ta")).unwrap();
        fs::write(root.join("ta").join("doc.psd"), b"one").unwrap();
        tree_holding(
            &root,
            "ta",
            vec![("doc.psd".to_owned(), pinning(1, [9; 32], pinned))],
        );
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(20),
                "ta",
                [2; 32],
                None,
                EntryKind::Tree,
            );
        }
        let named = naming(&[("doc.psd", true)]);

        let (wanted, refused, _) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert_eq!(wanted.len(), 1);
        assert!(refused.is_empty());

        // A giveup judges every place, so the one at another version refuses the move.
        let (_, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert!(
            refused
                .iter()
                .any(|refusal| matches!(refusal, Refusal::Version(path) if path == "ta/doc.psd"))
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// A `Uuid` only tree positions hold is held and given up without a Vault exchange, through the
    /// record its first position carries.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario: plan and apply a hold, then plan and apply a giveup"
    )]
    fn a_tree_only_position_is_held_and_given_up_without_the_vault() {
        let root = scratch("tree-only");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        fs::create_dir_all(root.join("t")).unwrap();
        let work = root.join("t").join("x.psd");
        fs::write(&work, b"x").unwrap();
        let key = Key::new(fingerprint::read(&work).unwrap().digest());
        let version = version_of(&root, *key.digest());
        let id = Uuid::from_u128(401);
        tree_holding(
            &root,
            "t",
            vec![("x.psd".to_owned(), owned_pin(401, version, None, key))],
        );
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(402),
                "t",
                [1; 32],
                None,
                EntryKind::Tree,
            );
        }
        let named = naming(&[("t/x.psd", true)]);

        let (wanted, refused, _) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].id, id);
        assert!(refused.is_empty(), "{refused:?}");

        let account = rorolala_auth::Account::from_key_path("me", root.join("key.pem"));
        let target =
            rorolala_protocol::VaultAddress::from(std::net::SocketAddr::from(([127, 0, 0, 1], 1)));
        let outcome = apply(
            Kind::Hold,
            wanted,
            &workspace,
            &copy,
            &account,
            &target,
            "hold",
            &Progress::silent(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(outcome.failed.is_empty(), "{:?}", outcome.failed);
        assert_eq!(outcome.entries.len(), 1);
        assert_eq!(outcome.entries[0].owner.as_deref(), Some("me"));
        let staged = Staging::new(&root.join("t")).structure().unwrap().unwrap();
        assert_eq!(
            staged
                .entry("x.psd")
                .unwrap()
                .record()
                .unwrap()
                .data()
                .owner(),
            Some("me")
        );

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert_eq!(wanted.len(), 1);
        assert!(refused.is_empty(), "{refused:?}");
        let outcome = apply(
            Kind::Giveup,
            wanted,
            &workspace,
            &copy,
            &account,
            &target,
            "giveup",
            &Progress::silent(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(outcome.failed.is_empty(), "{:?}", outcome.failed);
        assert_eq!(outcome.entries.len(), 1);
        assert_eq!(outcome.entries[0].owner, None);
        let staged = Staging::new(&root.join("t")).structure().unwrap().unwrap();
        assert_eq!(
            staged
                .entry("x.psd")
                .unwrap()
                .record()
                .unwrap()
                .data()
                .owner(),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// A `Uuid` only positions hold still reads its holder from the record: another account blocks a
    /// claim and refuses a release.
    #[test]
    fn a_tree_only_position_reads_another_holder() {
        let root = scratch("tree-holder");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        fs::create_dir_all(root.join("t")).unwrap();
        let work = root.join("t").join("x.psd");
        fs::write(&work, b"x").unwrap();
        let key = Key::new(fingerprint::read(&work).unwrap().digest());
        let version = version_of(&root, *key.digest());
        tree_holding(
            &root,
            "t",
            vec![(
                "x.psd".to_owned(),
                owned_pin(401, version, Some("alice"), key),
            )],
        );
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(402),
                "t",
                [1; 32],
                None,
                EntryKind::Tree,
            );
        }
        let named = naming(&[("t/x.psd", true)]);

        let (wanted, refused, _) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(wanted.is_empty());
        assert!(matches!(
            refused.as_slice(),
            [Refusal::Taken { path, owner }] if path == "t/x.psd" && owner == "alice"
        ));

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(wanted.is_empty());
        assert!(matches!(
            refused.as_slice(),
            [Refusal::NotHeld { path, owner: Some(owner) }] if path == "t/x.psd" && owner == "alice"
        ));

        let _ = fs::remove_dir_all(&root);
    }

    /// Two positions of the same `Uuid` at different versions refuse a release that is not forced.
    #[test]
    fn a_tree_only_position_pinned_at_two_versions_refuses_a_release() {
        let root = scratch("tree-versions");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        let key_a = projects(&root, "pinned-a", b"a");
        let key_b = projects(&root, "pinned-b", b"b");
        let version_a = version_of(&root, *key_a.digest());
        let version_b = version_of(&root, *key_b.digest());
        for (at, tree_id, name, content, version, key) in [
            ("ta", 501_u128, "x.psd", b"a".as_slice(), version_a, key_a),
            ("tb", 502_u128, "y.psd", b"b".as_slice(), version_b, key_b),
        ] {
            fs::create_dir_all(root.join(at)).unwrap();
            fs::write(root.join(at).join(name), content).unwrap();
            tree_holding(
                &root,
                at,
                vec![(name.to_owned(), owned_pin(503, version, Some("me"), key))],
            );
            for held in [&layout, &copy] {
                lay(
                    held,
                    Uuid::from_u128(tree_id),
                    at,
                    [2; 32],
                    None,
                    EntryKind::Tree,
                );
            }
        }
        let named = naming(&[("ta/x.psd", true)]);

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        assert!(wanted.is_empty());
        assert!(
            refused
                .iter()
                .any(|refusal| matches!(refusal, Refusal::Version(path) if path == "tb/y.psd")),
            "{refused:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// Writes `structure` into the workspace's store and answers the key of its root node.
    fn hold_tree_nodes(workspace: &Workspace, structure: &TreeStructure) -> Key {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let store = workspace.storage_set().expect("a store");
        let nodes = rorolala_tree::TreeNodes::from_structure(structure).expect("nodes");
        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }

        nodes.root()
    }

    /// A tree target position is clean when the only work the tree's own rules leave out is a file
    /// it ignores, and the same file unignored is a change.
    #[test]
    fn a_tree_target_position_uses_the_tree_rules() {
        let root = scratch("tree-rules");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        fs::create_dir_all(root.join("grove").join("sub")).unwrap();
        let ignore = root.join("grove/sub/.rolaignore");
        fs::write(&ignore, "*.tmp\n").unwrap();
        let keep = root.join("grove/sub/keep.txt");
        fs::write(&keep, b"keep").unwrap();
        fs::write(root.join("grove/sub/extra.tmp"), b"extra").unwrap();
        let inner = TreeStructure::build(
            None,
            [
                TreeEntry::file(
                    ".rolaignore",
                    FileMode::Regular,
                    Key::new(fingerprint::read(&ignore).unwrap().digest()),
                ),
                TreeEntry::file(
                    "keep.txt",
                    FileMode::Regular,
                    Key::new(fingerprint::read(&keep).unwrap().digest()),
                ),
            ],
        )
        .unwrap();
        let projection = hold_tree_nodes(&workspace, &inner);
        let position = EntryRecord::of(
            Uuid::from_u128(701),
            &MutableData::new(Some("me".to_owned()), [7; 32], String::new())
                .with_kind(EntryKind::Tree),
            projection,
        )
        .unwrap();
        tree_holding(&root, "grove", vec![("sub".to_owned(), position)]);
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(702),
                "grove",
                [0; 32],
                Some("me"),
                EntryKind::Tree,
            );
        }
        let named = naming(&[("grove/sub", true)]);

        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].id, Uuid::from_u128(701));
        assert!(refused.is_empty(), "{refused:?}");

        fs::write(root.join("grove/sub/extra.txt"), b"kept").unwrap();
        let (wanted, refused, _) = plan(
            Kind::Giveup,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            Some(&TreeDiff::default()),
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();
        assert!(wanted.is_empty());
        assert!(
            refused
                .iter()
                .any(|refusal| matches!(refusal, Refusal::Changed(path) if path == "grove/sub")),
            "{refused:?}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    /// A name that is a directory brings in the positions under it, each of them its own `Uuid`.
    #[test]
    fn a_directory_name_brings_in_the_positions_under_it() {
        let root = scratch("sweep");
        Workspace::create(&root).unwrap();
        let workspace = Workspace::locate(&root).unwrap();
        let layout = Layout::open(root.join("layout")).unwrap();
        let copy = Layout::open(root.join("copy")).unwrap();
        for held in [&layout, &copy] {
            lay(
                held,
                Uuid::from_u128(10),
                "grove",
                [9; 32],
                None,
                EntryKind::Tree,
            );
        }
        let key_b = projects(&root, "pinned-b", b"b");
        let key_c = projects(&root, "pinned-c", b"c");
        fs::create_dir_all(root.join("grove")).unwrap();
        fs::write(root.join("grove").join("b"), b"b").unwrap();
        fs::write(root.join("grove").join("c"), b"c").unwrap();
        tree_holding(
            &root,
            "grove",
            vec![
                ("b".to_owned(), pinning(11, [1; 32], key_b)),
                ("c".to_owned(), pinning(12, [1; 32], key_c)),
            ],
        );
        for (id, at) in [(11_u128, "b-copy"), (12, "c-copy")] {
            lay(
                &copy,
                Uuid::from_u128(id),
                at,
                [1; 32],
                None,
                EntryKind::File,
            );
        }
        let named = naming(&[("grove", true)]);

        let (wanted, _, _) = plan(
            Kind::Hold,
            Options::default(),
            &workspace,
            &layout,
            &copy,
            "me",
            &named,
            None,
            &rorolala_ignore::IgnoreRuleSet::empty(),
            &Cancellation::new(),
        )
        .unwrap();

        let holds = |wanted: &[Wanted], id: u128| wanted.iter().any(|item| item.id.as_u128() == id);
        assert!(holds(&wanted, 10));
        assert!(holds(&wanted, 11));
        assert!(holds(&wanted, 12));
        let swept = wanted
            .iter()
            .find(|item| item.id.as_u128() == 11)
            .expect("the position under the directory");
        assert_eq!(swept.path.as_str(), "grove/b");
        assert_eq!(swept.named[0].path, "grove/b");

        let _ = fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod ffi_tests {
    use rorolala_layout::LayoutPath;
    use rorolala_utils_lazyffi::StrSpan;
    use uuid::Uuid;

    use super::{
        Item, Kind, Outcome, OwnershipAgreed, OwnershipInput, OwnershipKind, OwnershipPlanReport,
        OwnershipRequest, Refusal, Wanted, WantedView, WriteOwnershipApply, WriteOwnershipPlan,
        WriteOwnershipRefusal, WriteOwnershipWanted,
    };
    use crate::write::request::WriteCommon;

    #[test]
    fn a_kind_crosses_to_the_one_the_plan_reads() {
        assert_eq!(Kind::from(OwnershipKind::Hold), Kind::Hold);
        assert_eq!(Kind::from(OwnershipKind::Giveup), Kind::Giveup);
    }

    #[test]
    fn a_request_input_becomes_the_request() {
        let input = OwnershipInput {
            common: WriteCommon::default(),
            kind: OwnershipKind::Hold,
            paths: StrSpan::from(vec!["a".to_owned(), "b".to_owned()]),
            allow_partial: true,
        };

        let request = OwnershipRequest::from(input);

        assert_eq!(request.kind, OwnershipKind::Hold);
        assert_eq!(request.paths, vec!["a".to_owned(), "b".to_owned()]);
        assert!(request.allow_partial);
    }

    #[test]
    fn an_agreed_entry_and_a_wanted_entry_become_views() {
        let agreed = WantedView::from(OwnershipAgreed {
            path: "a".to_owned(),
            uuid: "u".to_owned(),
        });
        assert_eq!(
            agreed,
            WantedView {
                path: "a".to_owned(),
                uuid: "u".to_owned()
            }
        );

        let wanted = WantedView::from(Wanted {
            path: LayoutPath::new("a").unwrap(),
            id: Uuid::from_u128(7),
            occurrences: Vec::new(),
            named: Vec::new(),
        });
        assert_eq!(wanted.path, "a");
        assert_eq!(wanted.uuid, Uuid::from_u128(7).to_string());
    }

    #[test]
    fn every_refusal_crosses_with_its_words() {
        let cases = [
            (Refusal::Path("a".to_owned()), "path", "a", "", ""),
            (Refusal::Upstream("a".to_owned()), "upstream", "a", "", ""),
            (Refusal::Version("a".to_owned()), "version", "a", "", ""),
            (Refusal::Changed("a".to_owned()), "changed", "a", "", ""),
            (
                Refusal::Taken {
                    path: "a".to_owned(),
                    owner: "alice".to_owned(),
                },
                "taken",
                "a",
                "alice",
                "",
            ),
            (
                Refusal::NotHeld {
                    path: "a".to_owned(),
                    owner: None,
                },
                "not_held",
                "a",
                "",
                "",
            ),
            (Refusal::Failed("bad".to_owned()), "failed", "", "", "bad"),
        ];

        for (refusal, kind, path, owner, cause) in cases {
            let crossed = WriteOwnershipRefusal::of(&refusal);

            assert_eq!(crossed.kind(), kind);
            assert_eq!(crossed.path(), path);
            assert_eq!(crossed.owner(), owner);
            assert_eq!(crossed.cause(), cause);
        }
    }

    #[test]
    fn a_plan_crosses_every_entry_and_refusal() {
        let report = OwnershipPlanReport {
            wanted: vec![WantedView {
                path: "a".to_owned(),
                uuid: "u".to_owned(),
            }],
            refused: vec![Refusal::Path("b".to_owned())],
            skipped: 3,
        };

        let plan = WriteOwnershipPlan::of(&report);

        assert_eq!(plan.wanted_count(), 1);
        assert_eq!(plan.wanted_at(0).unwrap().path(), "a");
        assert_eq!(plan.wanted_at(0).unwrap().uuid(), "u");
        assert!(plan.wanted_at(1).is_none());
        assert_eq!(plan.refused_count(), 1);
        assert_eq!(plan.refused_at(0).unwrap().kind(), "path");
        assert!(plan.refused_at(1).is_none());
        assert_eq!(plan.skipped(), 3);
    }

    #[test]
    fn an_apply_crosses_entries_and_failures() {
        let outcome = Outcome {
            entries: vec![
                Item {
                    path: "a".to_owned(),
                    uuid: "u".to_owned(),
                    owner: Some("alice".to_owned()),
                    occurrences: vec!["a".to_owned()],
                },
                Item {
                    path: "b".to_owned(),
                    uuid: "v".to_owned(),
                    owner: None,
                    occurrences: vec!["b".to_owned(), "t/b".to_owned()],
                },
            ],
            failed: vec![Refusal::Failed("bad".to_owned())],
        };

        let apply = WriteOwnershipApply::of(&outcome);

        assert_eq!(apply.entry_count(), 2);
        assert_eq!(apply.entry_at(0).unwrap().path(), "a");
        assert_eq!(apply.entry_at(0).unwrap().uuid(), "u");
        assert_eq!(apply.entry_at(0).unwrap().owner(), "alice");
        assert_eq!(apply.entry_at(1).unwrap().owner(), "");
        assert!(apply.entry_at(2).is_none());
        assert_eq!(apply.failed_count(), 1);
        assert_eq!(apply.failed_at(0).unwrap().kind(), "failed");
        assert!(apply.failed_at(1).is_none());
    }

    #[test]
    fn a_wanted_entry_answers_its_path_and_uuid() {
        let wanted = WriteOwnershipWanted {
            path: "a".to_owned(),
            uuid: "u".to_owned(),
        };

        assert_eq!(wanted.path(), "a");
        assert_eq!(wanted.uuid(), "u");
    }
}
