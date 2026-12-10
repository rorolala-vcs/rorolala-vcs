//! `tree-bumper`: the trees a version before nodes wrote as one flat structure.
//!
//! A tree version used to name one object holding every path of the tree, written `RLTR`. This build
//! names nodes instead, one per directory, written `RLTN`, and it reads nothing else, so a Layout
//! entry recorded before that change points at a version whose storage this build cannot read.
//!
//! What is rebuilt is the whole chain rather than the version at the top of it. A Version names a
//! Variant, a Variant names the storage it points at and the Version it is based on, and both are
//! hashed by content: converting one tree moves its Variant's hash, which moves its Version's hash,
//! and the Version above it names that hash as its base. A chain rebuilt only at the top would point
//! its base at a Version written in a shape this build refuses, so every Version of it is rebuilt,
//! joined variants included.
//!
//! What is written is written in the order a reader can follow it: the nodes first, which nothing
//! names yet, then the Variants and Versions as one index pack, and the Layout entry last. A run
//! that stops before the entry is written leaves the old entry standing and a few objects nothing
//! names, which the collecting grace takes away; a run that is made again finds the entry migrated
//! and moves only the baseline that was left behind, so a migration interrupted anywhere is finished
//! by making it again.

use std::collections::{HashMap, HashSet};
use std::env;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;

use arg_picker::consts::UNMATCHED;
use arg_picker::value::Flag;
use arg_picker::{Picker, PickerArg};
use librorolala::errors::Failure as _;
use librorolala::layout::{EntryKind, Layout, LayoutPath, MutableData};
use librorolala::storage::{Blake3Hash, Key, Lockable as _, StorageSet};
use librorolala::tree::{Baseline, Staging, TreeNodes, TreeStructure, marked};
use librorolala::vault::Vault;
use librorolala::vcs::{VCSIndex, VCSIndexBatch, Variant, Version};
use librorolala::workspace::Workspace;
use rorolala_utils_constants::WORKSPACE_READONLY_LAYOUTS_DIR;
use rorolala_utils_location::Locate as _;
use rust_i18n::t;
use uuid::Uuid;

use crate::{FAILURE, SUCCESS, USAGE};

/// The Workspace or Vault to migrate, or the directory the run stands in.
const AT_ARG: PickerArg<'static, Option<PathBuf>> = PickerArg::new(&["at"], None, false);

/// Say what would change, without writing anything.
const DRY_RUN_ARG: PickerArg<'static, Flag> = PickerArg::new(&["dry-run"], None, false);

/// What this tool takes, printed when it is asked for.
const HELP_ARG: PickerArg<'static, Flag> = PickerArg::new(&["help"], Some('h'), false);

/// A Version pointing at no Variant: what the oldest Version of a chain is based on.
const ROOT: Blake3Hash = [0; 32];

/// Migrates a tree written as one flat structure into the nodes this build reads.
///
/// Every tree entry of the place the run stands in is rebuilt, the entries of a fetched Layout copy
/// included, and the tree's baseline is moved with it. `--dry-run` says what would change without
/// writing anything, and `--at` names the Workspace or Vault from outside it.
#[must_use = "the exit code says whether the migration ran"]
pub fn migrate_tool_entry(args: &[String]) -> ExitCode {
    let (help, dry_run, at, rest) = Picker::<'_, ()>::from(args.to_vec())
        .pick_or_default(HELP_ARG)
        .pick_or_default(DRY_RUN_ARG)
        .pick_or_default(AT_ARG)
        .pick(&UNMATCHED)
        // UNWRAP: every pick before the last has a default and the last takes what is left, so the
        // four are answered for every run.
        .unwrap();

    if !rest.is_empty() {
        eprintln!("{}", t!("migrate.tree_bumper.unknown").trim());
        eprintln!("{}", t!("migrate.tree_bumper.unknown_help").trim());

        return ExitCode::from(USAGE);
    }

    if matches!(help, Flag::Active) {
        println!("{}", t!("migrate.tree_bumper.help").trim_end());

        return ExitCode::from(SUCCESS);
    }

    let at = at.unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    match run(&at, matches!(dry_run, Flag::Active)) {
        Ok(()) => ExitCode::from(SUCCESS),
        Err(refusal) => refusal.report(),
    }
}

/// Migrates the place `at` names, saying what was done.
///
/// # Errors
///
/// Returns [`Refusal::NoPlace`] when `at` is in neither a Workspace nor a Vault, and
/// [`Refusal::Reason`] when the place cannot be read or an entry was left behind. An entry that
/// cannot be rebuilt does not stop the others: it is reported as it fails, and the run says so once
/// the rest is done.
fn run(at: &Path, dry: bool) -> Result<(), Refusal> {
    let runtime =
        tokio::runtime::Runtime::new().map_err(|error| Refusal::Reason(error.to_string()))?;

    runtime.block_on(migrate_at(at, dry))
}

/// Migrates whichever of the Workspace and the Vault `at` is in, the deeper of the two.
async fn migrate_at(at: &Path, dry: bool) -> Result<(), Refusal> {
    let workspace = Workspace::locate(at);
    let vault = Vault::locate(at);

    match (workspace, vault) {
        (Some(workspace), Some(vault)) => {
            if depth(vault.get_root()) > depth(workspace.get_root()) {
                migrate_vault(vault, dry).await
            } else {
                migrate_workspace(workspace, dry).await
            }
        }
        (Some(workspace), None) => migrate_workspace(workspace, dry).await,
        (None, Some(vault)) => migrate_vault(vault, dry).await,
        (None, None) => Err(Refusal::NoPlace),
    }
}

/// Migrates the Workspace's own Layout, and the fetched copies it keeps.
async fn migrate_workspace(workspace: Workspace, dry: bool) -> Result<(), Refusal> {
    // The lock is the one `rola` takes to change the Workspace, so a record made while this runs
    // waits rather than racing the Layout entry this is about to move.
    let _held = workspace
        .lock()
        .await
        .map_err(|error| Refusal::Reason(error.to_string()))?;

    let index = index_of(workspace.get_root())?;
    let store = workspace
        .storage_set()
        .map_err(|error| Refusal::Reason(error.to_string()))?;

    let mut rebuilder = Rebuilder::new(&index, &store, dry);
    let mut report = Report::default();
    let mut places = Vec::new();

    // The Workspace's own Layout is the one whose trees are work on disk, so it is the one whose
    // baselines are written.
    if let Some(layout) = workspace
        .layout_if_there()
        .map_err(|error| Refusal::Reason(error.to_string()))?
    {
        let root = workspace.get_root().to_path_buf();
        let moves = collect(&layout, &mut rebuilder, &mut report).await;

        places.push((layout, moves, Some(root)));
    }

    for copy in readonly_copies(&workspace) {
        // A copy that does not open is one a fetch is about to replace, and it is not this run's to
        // report as broken.
        let Ok(layout) = Layout::open_existing(&copy) else {
            continue;
        };
        let moves = collect(&layout, &mut rebuilder, &mut report).await;

        places.push((layout, moves, None));
    }

    report.versions = rebuilder.rebuilt;
    rebuilder.publish().await?;

    for (layout, moves, work) in places {
        apply(&layout, &moves, work.as_deref(), dry, &mut report)?;
    }

    report.say(dry)
}

/// Migrates the Layout a Vault keeps.
async fn migrate_vault(vault: Vault, dry: bool) -> Result<(), Refusal> {
    let _held = vault
        .lock()
        .await
        .map_err(|error| Refusal::Reason(error.to_string()))?;

    let index = index_of(vault.get_root())?;
    let store = vault
        .storage_set()
        .map_err(|error| Refusal::Reason(error.to_string()))?;

    let mut rebuilder = Rebuilder::new(&index, &store, dry);
    let mut report = Report::default();

    let mut places = Vec::new();
    if let Some(layout) = vault
        .layout_if_there()
        .map_err(|error| Refusal::Reason(error.to_string()))?
    {
        // A Vault keeps no work on disk, so there is no baseline to move with its trees.
        let moves = collect(&layout, &mut rebuilder, &mut report).await;

        places.push((layout, moves, None));
    }

    report.versions = rebuilder.rebuilt;
    rebuilder.publish().await?;

    for (layout, moves, work) in places {
        apply(&layout, &moves, work, dry, &mut report)?;
    }

    report.say(dry)
}

/// What one tree entry is to be given once its chain is rebuilt.
struct Move {
    /// The `Uuid` the entry is kept under.
    id: Uuid,
    /// Where the entry sits, when it sits anywhere.
    path: Option<LayoutPath>,
    /// The Version the entry named before.
    old: Blake3Hash,
    /// The Version it names now.
    version: Blake3Hash,
    /// The root node the new Version points at.
    root: Key,
    /// What the entry says about itself, which the migration keeps as it is.
    data: MutableData,
}

/// Rebuilds the chains of every tree entry `layout` holds, without writing the Layout.
fn collect<'a>(
    layout: &'a Layout,
    rebuilder: &'a mut Rebuilder<'_>,
    report: &'a mut Report,
) -> Pin<Box<dyn Future<Output = Vec<Move>> + Send + 'a>> {
    Box::pin(async move {
        let mut moves = Vec::new();

        for (id, data) in layout.entries() {
            if data.kind() != EntryKind::Tree {
                continue;
            }

            let path = layout.path_of(id);
            let named = path
                .as_ref()
                .map_or_else(|| id.to_string(), |path| path.as_str().to_owned());

            match rebuilder.rebuild(data.version()).await {
                Ok(change) => moves.push(Move {
                    id,
                    path,
                    old: data.version(),
                    version: change.version,
                    root: change.root,
                    data,
                }),
                Err(reason) => report.failed(&named, &reason),
            }
        }

        moves
    })
}

/// Writes the moves into `layout`, and the baselines of a Layout whose trees are work.
///
/// The Layout is written only after the objects its entries name are: a run that stopped between
/// the two leaves every entry at the Version it had.
fn apply(
    layout: &Layout,
    moves: &[Move],
    work: Option<&Path>,
    dry: bool,
    report: &mut Report,
) -> Result<(), Refusal> {
    let mut batch = layout.batch();
    let mut written = Vec::new();

    for moved in moves {
        if moved.version == moved.old || dry {
            written.push(moved);
            continue;
        }

        let data = MutableData::new(
            moved.data.owner().map(str::to_owned),
            moved.version,
            moved.data.description().to_owned(),
        )
        .with_kind(EntryKind::Tree)
        .with_preference(moved.data.preference().map(str::to_owned));

        match batch.update_entry(moved.id, data) {
            Ok(()) => written.push(moved),
            Err(error) => report.failed(&named(moved), &error.to_string()),
        }
    }

    if !dry {
        batch
            .commit()
            .map_err(|error| Refusal::Reason(error.to_string()))?;
    }

    for moved in written {
        let name = named(moved);

        if moved.version != moved.old {
            report.moved += 1;

            println!(
                "{name}  {}  {}",
                Key::new(moved.old).hex(),
                Key::new(moved.version).hex()
            );
        }

        // The baseline is what a reading meets first, and it holds the root key of the Version:
        // it is moved whether the entry itself was, so a run that stopped between the two is
        // finished by the next one.
        if let (Some(work), Some(path)) = (work, moved.path.as_ref()) {
            let at = work.join(path.as_str());
            if !marked(&at) {
                continue;
            }

            let baseline = Baseline::new(&at);
            let current = baseline.root().ok().flatten();
            let version = baseline.version();

            if current == Some(moved.root) && version == Some(*Key::new(moved.version).digest()) {
                continue;
            }

            if dry {
                report.repaired += 1;
                continue;
            }

            match baseline.write(moved.root, &moved.version) {
                Ok(()) => report.repaired += 1,
                Err(error) => report.failed(&name, &error.to_string()),
            }
        }

        // Work staged and never recorded is read by every reading of the tree, so an old staged
        // structure would keep failing after the entry moved.
        if let (Some(work), Some(path)) = (work, moved.path.as_ref()) {
            let at = work.join(path.as_str());
            if !marked(&at) {
                continue;
            }

            match convert_staged(&Staging::new(&at), dry) {
                Ok(true) => report.staged += 1,
                Ok(false) => {}
                Err(reason) => report.failed(&name, &reason),
            }
        }
    }

    Ok(())
}

/// Converts the structure staged for the tree at `staging`, answering whether one was there.
///
/// Staging is written in the same shape as a recorded tree, so a staged structure from before the
/// change is read and written by the same two steps the recorded one is.
fn convert_staged(staging: &Staging, dry: bool) -> Result<bool, String> {
    let bytes = match std::fs::read(staging.structure_path()) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.to_string()),
    };

    // A staged tree this build wrote is already nodes, and one that is not there is no staged work.
    if !bytes.starts_with(b"RLTR") {
        return Ok(false);
    }

    let (description, entries) = legacy::decode(&bytes)?;
    let structure =
        TreeStructure::build(description, entries).map_err(|error| error.to_string())?;

    if !dry {
        staging
            .write_structure(&structure)
            .map_err(|error| error.to_string())?;
    }

    Ok(true)
}

/// What a move is called in a line said about it.
fn named(moved: &Move) -> String {
    moved
        .path
        .as_ref()
        .map_or_else(|| moved.id.to_string(), |path| path.as_str().to_owned())
}

/// The copies of Vault Layouts this Workspace keeps.
fn readonly_copies(workspace: &Workspace) -> Vec<PathBuf> {
    let cache = workspace.get_root().join(WORKSPACE_READONLY_LAYOUTS_DIR);
    let mut copies = Vec::new();

    for (vault, at) in directories(&cache) {
        for (name, _) in directories(&at) {
            if let Some(copy) = workspace.readonly_layout_copy(&vault, &name) {
                copies.push(copy);
            }
        }
    }

    copies
}

/// The directories directly under `at`, with their names, in name order.
fn directories(at: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(at) else {
        return Vec::new();
    };

    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();

            Some((name, entry.path()))
        })
        .collect();
    found.sort();

    found
}

/// The version index of the place rooted at `root`.
fn index_of(root: &Path) -> Result<VCSIndex, Refusal> {
    VCSIndex::locate(root)
        .ok_or_else(|| Refusal::Reason(t!("migrate.tree_bumper.no_index").to_string()))
}

/// How many components a root has, which is how deep in the tree it sits.
fn depth(root: &Path) -> usize {
    root.components().count()
}

/// What a whole run failed with, before any entry was reached.
enum Refusal {
    /// The run stands in neither a Workspace nor a Vault.
    NoPlace,
    /// The place cannot be read, or an entry was left behind.
    Reason(String),
}

impl Refusal {
    /// Says what went wrong, and ends the run with the code a failure takes.
    fn report(self) -> ExitCode {
        match self {
            Self::NoPlace => {
                eprintln!("{}", t!("migrate.tree_bumper.no_place").trim());
                eprintln!("{}", t!("migrate.tree_bumper.no_place_help").trim());
            }
            Self::Reason(reason) => {
                eprintln!(
                    "{}",
                    t!("migrate.tree_bumper.failed", reason = reason).trim()
                );
            }
        }

        ExitCode::from(FAILURE)
    }
}

/// What one run came to.
#[derive(Default)]
struct Report {
    /// How many entries were moved to a Version this build reads.
    moved: usize,
    /// How many baselines were moved with them.
    repaired: usize,
    /// How many staged trees were converted.
    staged: usize,
    /// How many Versions were rebuilt, or would be.
    versions: usize,
    /// How many entries could not be moved.
    failures: usize,
}

impl Report {
    /// Counts one entry that could not be migrated, and says which and why.
    fn failed(&mut self, path: &str, reason: &str) {
        self.failures += 1;

        eprintln!(
            "{}",
            t!(
                "migrate.tree_bumper.entry_failed",
                path = path,
                reason = reason
            )
            .trim()
        );
    }

    /// Says what the run came to, and refuses it when an entry was left behind.
    fn say(&self, dry: bool) -> Result<(), Refusal> {
        if self.moved == 0 && self.repaired == 0 && self.staged == 0 && self.failures == 0 {
            println!("{}", t!("migrate.tree_bumper.nothing").trim());
        } else if dry {
            println!(
                "{}",
                t!(
                    "migrate.tree_bumper.would",
                    moved = self.moved,
                    repaired = self.repaired,
                    staged = self.staged,
                    versions = self.versions
                )
                .trim()
            );
        } else {
            println!(
                "{}",
                t!(
                    "migrate.tree_bumper.summary",
                    moved = self.moved,
                    repaired = self.repaired,
                    staged = self.staged,
                    versions = self.versions
                )
                .trim()
            );
        }

        if self.failures > 0 {
            return Err(Refusal::Reason(
                t!("migrate.tree_bumper.left_behind", count = self.failures).to_string(),
            ));
        }

        Ok(())
    }
}

/// A Version or Variant being rebuilt: the future it is walked by, which awaits itself.
///
/// A chain is followed by a future awaiting the same future further along it, and a plain `async fn`
/// cannot name its own type, so what a step answers is boxed once here rather than at each call.
type Rebuilding<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// The tree a rebuilt Version names: the Version's own hash, and the root node it points at.
struct Chain {
    /// The hash of the Version this build reads.
    version: Blake3Hash,
    /// The key of the tree's root node.
    root: Key,
}

/// Rebuilds chains of Versions and Variants, writing what it makes as it goes.
///
/// The maps are what keeps a chain from being rebuilt twice: versions share a base, a merge joins a
/// Variant, and a tree nobody changed between two versions is the object both of them name.
struct Rebuilder<'a> {
    /// The index the Versions and Variants are read from and written to.
    index: &'a VCSIndex,
    /// The store the trees are read from and written to.
    store: &'a StorageSet,
    /// What this run makes, written as one pack once every Layout is read.
    batch: VCSIndexBatch,
    /// Whether nothing is to be written, only counted.
    dry: bool,
    /// The Versions already rebuilt, by the hash they had.
    versions: HashMap<Blake3Hash, Chain>,
    /// The Variants already rebuilt, by the hash they had: the hash they have, and their root.
    variants: HashMap<Blake3Hash, (Blake3Hash, Key)>,
    /// The trees already converted, by the key they had.
    trees: HashMap<Blake3Hash, Key>,
    /// The Versions being rebuilt right now, so a chain that names itself is refused rather than
    /// followed forever.
    inside_versions: HashSet<Blake3Hash>,
    /// The Variants being rebuilt right now, for the same reason.
    inside_variants: HashSet<Blake3Hash>,
    /// How many Versions this run wrote, or would write.
    rebuilt: usize,
}

impl<'a> Rebuilder<'a> {
    /// A rebuild of everything `index` and `store` hold.
    fn new(index: &'a VCSIndex, store: &'a StorageSet, dry: bool) -> Self {
        Self {
            index,
            store,
            batch: index.batch(),
            dry,
            versions: HashMap::new(),
            variants: HashMap::new(),
            trees: HashMap::new(),
            inside_versions: HashSet::new(),
            inside_variants: HashSet::new(),
            rebuilt: 0,
        }
    }

    /// Writes the Versions and Variants this run made, as one pack.
    async fn publish(self) -> Result<(), Refusal> {
        if self.dry {
            return Ok(());
        }

        self.batch
            .publish()
            .await
            .map(|_| ())
            .map_err(|error| Refusal::Reason(error.to_string()))
    }

    /// Rebuilds the Version `tip` names, answering what a tree entry is to name now.
    async fn rebuild(&mut self, tip: Blake3Hash) -> Result<Chain, String> {
        self.version(tip).await
    }

    /// Rebuilds the Version `hash` names, and the chain under it.
    fn version(&mut self, hash: Blake3Hash) -> Rebuilding<'_, Chain> {
        Box::pin(async move {
            if let Some(chain) = self.versions.get(&hash) {
                return Ok(Chain {
                    version: chain.version,
                    root: chain.root,
                });
            }

            if !self.inside_versions.insert(hash) {
                return Err(
                    t!("migrate.tree_bumper.looped", hash = Key::new(hash).hex()).to_string(),
                );
            }

            let read = self
                .index
                .read(Key::new(hash))
                .await
                .map_err(|error| error.reason())?;
            let read = read.expect_version().map_err(|error| error.to_string())?;

            // The root of every chain points at no Variant, so there is nothing under it to
            // rebuild, and its own hash is what it keeps.
            if read.is_root() {
                self.inside_versions.remove(&hash);

                let chain = Chain {
                    version: hash,
                    root: Key::new(ROOT),
                };
                self.versions.insert(
                    hash,
                    Chain {
                        version: hash,
                        root: Key::new(ROOT),
                    },
                );

                return Ok(chain);
            }

            let (variant, root) = self.variant(*read.variant()).await?;

            let version = if variant == *read.variant() {
                // Nothing under this Version moved, so this Version is the one that was there.
                hash
            } else {
                let rebuilt = Version::new_bare_version(variant, read.version_num());

                self.rebuilt += 1;

                *self.batch.add(&rebuilt).digest()
            };

            self.inside_versions.remove(&hash);
            self.versions.insert(hash, Chain { version, root });

            Ok(Chain { version, root })
        })
    }

    /// Rebuilds the Variant `hash` names, and the Version it is based on and the one it joins.
    fn variant(&mut self, hash: Blake3Hash) -> Rebuilding<'_, (Blake3Hash, Key)> {
        Box::pin(async move {
            if let Some((made, root)) = self.variants.get(&hash) {
                return Ok((*made, *root));
            }

            if !self.inside_variants.insert(hash) {
                return Err(
                    t!("migrate.tree_bumper.looped", hash = Key::new(hash).hex()).to_string(),
                );
            }

            let read = self
                .index
                .read(Key::new(hash))
                .await
                .map_err(|error| error.reason())?;
            let read = read.expect_variant().map_err(|error| error.to_string())?;

            let base = self.version(*read.base_version()).await?;
            let joined = match read.join() {
                Some(join) => Some(self.variant(*join).await?.0),
                None => None,
            };
            let root = self.tree(*read.storage_hash()).await?;
            let storage = *root.digest();

            let unmoved = match (read.join(), joined) {
                (None, None) => true,
                (Some(before), Some(after)) => *before == after,
                _ => false,
            };

            let made = if base.version == *read.base_version()
                && unmoved
                && storage == *read.storage_hash()
            {
                hash
            } else {
                let rebuilt = Variant::new_bare_variant(
                    storage,
                    base.version,
                    joined,
                    *read.creator(),
                    *read.message(),
                    read.base_version_num(),
                );

                *self.batch.add(&rebuilt).digest()
            };

            self.inside_variants.remove(&hash);
            self.variants.insert(hash, (made, root));

            Ok((made, root))
        })
    }

    /// Converts the tree stored under `key`, answering the root node it is named by now.
    async fn tree(&mut self, key: Blake3Hash) -> Result<Key, String> {
        if let Some(root) = self.trees.get(&key) {
            return Ok(*root);
        }

        // A key the tree store answers by is one this build wrote: the old object was kept with the
        // content, and a node is kept apart from it.
        if self
            .store
            .holds_tree(&Key::new(key))
            .await
            .map_err(|error| error.to_string())?
        {
            self.trees.insert(key, Key::new(key));

            return Ok(Key::new(key));
        }

        let bytes = self
            .store
            .read_object(&Key::new(key))
            .await
            .map_err(|error| {
                t!(
                    "migrate.tree_bumper.no_tree",
                    key = Key::new(key).hex(),
                    reason = error.to_string()
                )
                .to_string()
            })?;

        let (description, entries) = legacy::decode(&bytes)?;
        let structure =
            TreeStructure::build(description, entries).map_err(|error| error.to_string())?;
        let nodes = TreeNodes::from_structure(&structure).map_err(|error| error.to_string())?;

        if !self.dry {
            for (_, encoded) in nodes.encoded() {
                self.store
                    .write_tree(&encoded)
                    .await
                    .map_err(|error| error.to_string())?;
            }
        }

        let root = nodes.root();
        self.trees.insert(key, root);

        Ok(root)
    }
}

/// The flat tree structure an earlier version wrote, frozen as it was written.
///
/// It is the old shape read the old way, and it is not to be corrected to a newer shape: what it
/// reads is what a version before this one put in a store, so a reading that drifted would miss the
/// trees it exists to find.
mod legacy {
    use librorolala::storage::{Blake3Hash, Key};
    use librorolala::tree::{EntryKind, FileMode, TreeEntry};

    /// What a structure object starts with.
    const MAGIC: &[u8; 4] = b"RLTR";

    /// The version of the structure format, which is the only one there was.
    const VERSION: u8 = 1;

    /// The bit of the flags byte that says a description key follows.
    const HAS_DESCRIPTION: u8 = 1;

    /// The description key and the paths `bytes` hold.
    ///
    /// # Errors
    ///
    /// Returns why the bytes are not a structure this earlier version wrote: a magic or a version
    /// another, a count or a length that does not fit, a path out of order, or a path whose parent
    /// is not a directory of its own.
    pub(super) fn decode(bytes: &[u8]) -> Result<(Option<Key>, Vec<TreeEntry>), String> {
        let mut rest = bytes;

        let (magic, after) = rest.split_at_checked(MAGIC.len()).ok_or_else(short)?;
        if magic != MAGIC {
            return Err(short());
        }
        rest = after;

        let (&version, after) = rest.split_first().ok_or_else(short)?;
        if version != VERSION {
            return Err(short());
        }
        rest = after;

        let (&flags, after) = rest.split_first().ok_or_else(short)?;
        if flags & !HAS_DESCRIPTION != 0 {
            return Err(short());
        }
        rest = after;

        let description = if flags & HAS_DESCRIPTION != 0 {
            let (digest, after) = rest.split_at_checked(32).ok_or_else(short)?;
            rest = after;

            Some(Key::new(digest.try_into().map_err(|_| short())?))
        } else {
            None
        };

        let (count, after) = rest.split_at_checked(8).ok_or_else(short)?;
        let count = usize::try_from(u64::from_be_bytes(count.try_into().map_err(|_| short())?))
            .map_err(|_| short())?;
        rest = after;

        let mut entries = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            let (entry, after) = entry(rest)?;
            entries.push(entry);
            rest = after;
        }

        if !rest.is_empty() {
            return Err(short());
        }

        canonical(&entries)?;

        Ok((description, entries))
    }

    /// One entry of a structure, and the bytes after it.
    fn entry(bytes: &[u8]) -> Result<(TreeEntry, &[u8]), String> {
        let (&kind, rest) = bytes.split_first().ok_or_else(short)?;
        let kind = EntryKind::from_id(kind).ok_or_else(short)?;

        let (path, rest) = text(rest)?;

        match kind {
            EntryKind::File => {
                let (&mode, rest) = rest.split_first().ok_or_else(short)?;
                let mode = FileMode::from_id(mode).ok_or_else(short)?;
                let (storage, rest) = rest.split_at_checked(32).ok_or_else(short)?;
                let storage: Blake3Hash = storage.try_into().map_err(|_| short())?;

                Ok((TreeEntry::file(path, mode, Key::new(storage)), rest))
            }
            EntryKind::Directory => Ok((TreeEntry::directory(path), rest)),
            EntryKind::Symlink => {
                let (target, rest) = text(rest)?;

                Ok((TreeEntry::symlink(path, target), rest))
            }
            // The earlier version this reading is for wrote no positions, so bytes naming one are
            // not a structure it wrote.
            EntryKind::Entry => Err(short()),
        }
    }

    /// A string: how long it is in four bytes, then its UTF-8.
    fn text(bytes: &[u8]) -> Result<(String, &[u8]), String> {
        let (length, after) = bytes.split_at_checked(4).ok_or_else(short)?;
        let length = usize::try_from(u32::from_be_bytes(length.try_into().map_err(|_| short())?))
            .map_err(|_| short())?;

        let (written, after) = after.split_at_checked(length).ok_or_else(short)?;

        Ok((
            String::from_utf8(written.to_vec()).map_err(|_| short())?,
            after,
        ))
    }

    /// Whether `entries` are the canonical structure a build writes: in path order, and with every
    /// directory a path is under named as one.
    ///
    /// Reading a structure that is not is reading two byte strings as one tree, which is what the
    /// old build refused and this one must refuse the same way.
    fn canonical(entries: &[TreeEntry]) -> Result<(), String> {
        let mut previous: Option<&str> = None;
        let mut by_path: std::collections::BTreeMap<&str, &TreeEntry> =
            std::collections::BTreeMap::new();

        for entry in entries {
            if previous.is_some_and(|before| before >= entry.path()) {
                return Err(short());
            }
            previous = Some(entry.path());
            by_path.insert(entry.path(), entry);
        }

        for entry in entries {
            let mut at = entry.path();
            while let Some((parent, _)) = at.rsplit_once('/') {
                if parent.is_empty() {
                    break;
                }

                match by_path.get(parent) {
                    Some(held) if held.kind() == EntryKind::Directory => {}
                    _ => return Err(short()),
                }

                at = parent;
            }
        }

        Ok(())
    }

    /// Why a reading stopped: these bytes are not a structure the earlier version wrote.
    fn short() -> String {
        "the flat tree is not one this earlier version wrote".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use librorolala::storage::Key;
    use librorolala::tree::{EntryKind, FileMode, TreeEntry};

    use super::legacy;

    /// The three paths a tree of one file, one directory and one link is made of, in path order.
    fn sample() -> Vec<TreeEntry> {
        vec![
            TreeEntry::file("a.psd", FileMode::Regular, Key::new([7; 32])),
            TreeEntry::symlink("latest", "a.psd"),
            TreeEntry::directory("rig"),
        ]
    }

    /// A structure as the old encoder wrote it.
    fn structure(entries: &[TreeEntry]) -> Vec<u8> {
        let mut bytes = b"RLTR".to_vec();
        bytes.push(1);
        bytes.push(0);
        bytes.extend_from_slice(&u64::try_from(entries.len()).unwrap().to_be_bytes());

        for entry in entries {
            bytes.push(entry.kind().id());
            text(&mut bytes, entry.path());

            match entry.kind() {
                EntryKind::File => {
                    bytes.push(entry.mode().unwrap_or(FileMode::Regular).id());
                    bytes.extend_from_slice(entry.storage().unwrap_or(&Key::new([0; 32])).digest());
                }
                EntryKind::Directory => {}
                EntryKind::Symlink => text(&mut bytes, entry.target().unwrap_or_default()),
                // PANIC: the format this test writes is the one the earlier version wrote, which
                // held no positions, and the sample it writes holds none either.
                EntryKind::Entry => unreachable!("the earlier format has no position"),
            }
        }

        bytes
    }

    /// A string as the old encoder wrote it.
    fn text(bytes: &mut Vec<u8>, written: &str) {
        bytes.extend_from_slice(
            &u32::try_from(written.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        bytes.extend_from_slice(written.as_bytes());
    }

    #[test]
    fn a_flat_tree_reads_back_as_the_paths_it_holds() {
        let (description, entries) = legacy::decode(&structure(&sample())).unwrap();

        assert_eq!(description, None);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path(), "a.psd");
        assert_eq!(entries[0].kind(), EntryKind::File);
        assert_eq!(entries[1].target(), Some("a.psd"));
        assert_eq!(entries[2].kind(), EntryKind::Directory);
    }

    #[test]
    fn a_structure_of_another_magic_or_version_is_refused() {
        let mut bytes = structure(&sample());
        bytes[..4].copy_from_slice(b"RLTN");
        assert!(legacy::decode(&bytes).is_err());

        let mut bytes = structure(&sample());
        bytes[4] = 2;
        assert!(legacy::decode(&bytes).is_err());
    }

    #[test]
    fn a_path_out_of_order_is_refused() {
        let mut entries = sample();
        entries.swap(1, 2);

        assert!(legacy::decode(&structure(&entries)).is_err());
    }

    #[test]
    fn a_path_whose_parent_is_not_named_is_refused() {
        let entries = vec![TreeEntry::file(
            "rig/arm.ma",
            FileMode::Regular,
            Key::new([3; 32]),
        )];

        assert!(legacy::decode(&structure(&entries)).is_err());
    }

    #[test]
    fn a_count_that_runs_past_the_bytes_is_refused() {
        let mut bytes = structure(&sample());
        bytes.pop();

        assert!(legacy::decode(&bytes).is_err());
    }
}
