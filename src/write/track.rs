//! Recording the content of files as versions, and naming them in the Layout.
//!
//! The one-file recording is [`track_file`]: a path, a store, an index and a Layout, and what comes
//! out is the version the Layout now names. The batch workflow is [`batch::plan`] and [`batch::apply`], and it is
//! what a command calls when a run names many paths, a directory, or a tree: a plan reads every file
//! and every tree the run named and says what changed, what did not and what it refuses, without
//! writing anything, and an apply records what the plan named once the caller has said what each
//! subject did.
//!
//! The split is what lets the message be asked for the files that will actually be recorded: the
//! plan reads the content and settles every gate before an editor is opened, so a run whose editor is
//! left empty has written nothing, and the list the editor shows is the list apply will write.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use self::batch::{
    Action, FileKind, Item, Outcome, Refusal, Subject, TrackAgreed, TrackInput, TrackMessage,
};
use crate::write::{
    Cancellation, WriteError, WriteProgress,
    index::write_file_version,
    layout::{create_path, write_entry},
    storage::put_file,
    workspace::rebuild_tree_cache,
};
use rorolala_layout::{EntryKind, Layout, LayoutPath};
use rorolala_storage::{Key, StorageSet};
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_vault::Vault;
use rorolala_vcs::VCSIndex;
use rorolala_workspace::Workspace;
use uuid::Uuid;

/// What tracking one file wrote.
#[derive(Debug, Clone)]
pub struct TrackedFile {
    /// The Layout entry the path names.
    pub id: Uuid,
    /// The content's key.
    pub storage: Key,
    /// The variant the version points at.
    pub variant: Key,
    /// The version the Layout records.
    pub version: Key,
}

/// What tracking one file wrote, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTrackedFile *` the caller releases with `free_rola_write_tracked_file`. `_id`,
/// `_storage`, `_variant` and `_version` each return a `char *` the caller releases with
/// `free_string`.
#[lazyffi(export = RolaWriteTrackedFile)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackedFile {
    /// The Layout entry the path names, as its `Uuid`.
    id: String,
    /// The content's key.
    storage: String,
    /// The variant the version points at.
    variant: String,
    /// The version the Layout records.
    version: String,
}

impl WriteTrackedFile {
    /// The answer a tracked file is handed over as.
    fn of(tracked: &TrackedFile) -> Self {
        Self {
            id: tracked.id.to_string(),
            storage: tracked.storage.to_string(),
            variant: tracked.variant.to_string(),
            version: tracked.version.to_string(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackedFile {
    /// The Layout entry the path names, as its `Uuid`.
    #[must_use]
    pub fn id(&self) -> String {
        self.id.clone()
    }

    /// The content's key.
    #[must_use]
    pub fn storage(&self) -> String {
        self.storage.clone()
    }

    /// The variant the version points at.
    #[must_use]
    pub fn variant(&self) -> String {
        self.variant.clone()
    }

    /// The version the Layout records.
    #[must_use]
    pub fn version(&self) -> String {
        self.version.clone()
    }
}

/// One subject a plan asks a message for, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTrackSubject *` the caller releases with `free_rola_write_track_subject`.
/// `_tree` says whether it is a tree's structure, and `_key`, `_path` and `_digest` each return
/// a `char *` the caller releases with `free_string`; `_digest` is empty for a tree.
#[lazyffi(export = RolaWriteTrackSubject)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackSubject {
    /// Whether the subject is a tree's structure rather than a file's content.
    tree: bool,
    /// The key the editing file names the subject's section by.
    key: String,
    /// The path as a person knows it.
    path: String,
    /// The digest of the content the subject was read from, as lowercase hex, or empty for a
    /// tree.
    digest: String,
}

impl From<&Subject> for WriteTrackSubject {
    fn from(subject: &Subject) -> Self {
        Self {
            tree: subject.tree,
            key: subject.key.clone(),
            path: subject.path.clone(),
            digest: subject.digest.clone(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackSubject {
    /// Whether the subject is a tree's structure rather than a file's content.
    #[must_use]
    pub const fn tree(&self) -> bool {
        self.tree
    }

    /// The key the editing file names the subject's section by.
    #[must_use]
    pub fn key(&self) -> String {
        self.key.clone()
    }

    /// The path as a person knows it.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// The content's digest in lowercase hex, or an empty string for a tree.
    #[must_use]
    pub fn digest(&self) -> String {
        self.digest.clone()
    }
}

/// One subject a run recorded, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTrackItem *` the caller releases with `free_rola_write_track_item`. `_path` and
/// `_action` each return a `char *` the caller releases with `free_string`; `_action` is
/// `added`, `updated` or `replaced`.
#[lazyffi(export = RolaWriteTrackItem)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackItem {
    /// Where it sits in the Layout.
    path: String,
    /// What happened to it.
    action: String,
}

impl From<&Item> for WriteTrackItem {
    fn from(item: &Item) -> Self {
        Self {
            path: item.path.clone(),
            action: action_word(item.action).to_owned(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackItem {
    /// Where it sits in the Layout.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// What happened to it.
    #[must_use]
    pub fn action(&self) -> String {
        self.action.clone()
    }
}

/// Why a plan or an apply refused, as the C ABI hands it over.
///
/// `kind` names the refusal, and the other fields say what that kind carries. A field a kind
/// does not use is empty or zero: `path` for every kind but the two that carry paths, `paths`
/// for `ignored`, `lost` and `unowned`, `name` for `preference`, `file_kind` for `file`, and
/// `cause` for `layout_failed`.
///
/// # FFI
///
/// A `RolaWriteTrackRefusal *` the caller releases with `free_rola_write_track_refusal`.
/// `_kind`, `_path`, `_name`, `_file_kind` and `_cause` each return a `char *` the caller
/// releases with `free_string`, and `_paths_count` and `_paths_at` answer the paths, each a
/// `char *` the caller releases with `free_string`.
#[lazyffi(export = RolaWriteTrackRefusal)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackRefusal {
    /// What the refusal is, as `snake_case`.
    kind: String,
    /// The path the refusal is about, empty when it names none.
    path: String,
    /// The paths the refusal is about, empty when it names none.
    paths: Vec<String>,
    /// The name a preference holds, empty for every other refusal.
    name: String,
    /// What is wrong with a name, for a `file` refusal.
    file_kind: String,
    /// What the Layout said, for a `layout_failed` refusal.
    cause: String,
}

impl From<&Refusal> for WriteTrackRefusal {
    fn from(refusal: &Refusal) -> Self {
        let mut answer = Self {
            kind: refusal_word(refusal).to_owned(),
            ..Self::default()
        };

        match refusal {
            Refusal::File { path, kind } => {
                answer.path.clone_from(path);
                file_kind_word(*kind).clone_into(&mut answer.file_kind);
            }
            Refusal::Ignored { paths } | Refusal::Lost { paths } | Refusal::Unowned { paths } => {
                answer.paths.clone_from(paths);
            }
            Refusal::Preference { path, name } => {
                answer.path.clone_from(path);
                answer.name.clone_from(name);
            }
            Refusal::Unrecorded { path }
            | Refusal::Merge { path }
            | Refusal::Merging { path }
            | Refusal::MergeChanged { path }
            | Refusal::TreeConflict { path } => answer.path.clone_from(path),
            Refusal::LayoutFailed { cause } => answer.cause.clone_from(cause),
            Refusal::TreeUnsupported | Refusal::LayoutExists | Refusal::LayoutMissing => {}
        }

        answer
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackRefusal {
    /// What the refusal is, as `snake_case`.
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    /// The path the refusal is about, or an empty string when it names none.
    #[must_use]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// How many paths the refusal names, which is zero for the kinds that name none.
    #[must_use]
    pub const fn paths_count(&self) -> usize {
        self.paths.len()
    }

    /// One path the refusal names, or an empty string past the end.
    #[must_use]
    pub fn paths_at(&self, index: usize) -> String {
        self.paths.get(index).cloned().unwrap_or_default()
    }

    /// The name a preference holds, or an empty string for every other refusal.
    #[must_use]
    pub fn name(&self) -> String {
        self.name.clone()
    }

    /// What is wrong with a name, or an empty string for every other refusal.
    #[must_use]
    pub fn file_kind(&self) -> String {
        self.file_kind.clone()
    }

    /// What the Layout said, or an empty string for every other refusal.
    #[must_use]
    pub fn cause(&self) -> String {
        self.cause.clone()
    }
}

/// The word the C ABI reports one action by.
const fn action_word(action: Action) -> &'static str {
    match action {
        Action::Added => "added",
        Action::Updated => "updated",
        Action::Replaced => "replaced",
    }
}

/// The word the C ABI reports one file's fault by.
const fn file_kind_word(kind: FileKind) -> &'static str {
    match kind {
        FileKind::NotAFile => "not_a_file",
        FileKind::OutsideWorkspace => "outside_workspace",
        FileKind::InsideData => "inside_data",
        FileKind::BadName => "bad_name",
    }
}

/// The word the C ABI reports one refusal by.
const fn refusal_word(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::File { .. } => "file",
        Refusal::Ignored { .. } => "ignored",
        Refusal::Preference { .. } => "preference",
        Refusal::Lost { .. } => "lost",
        Refusal::Unowned { .. } => "unowned",
        Refusal::Unrecorded { .. } => "unrecorded",
        Refusal::Merge { .. } => "merge",
        Refusal::Merging { .. } => "merging",
        Refusal::MergeChanged { .. } => "merge_changed",
        Refusal::TreeUnsupported => "tree_unsupported",
        Refusal::TreeConflict { .. } => "tree_conflict",
        Refusal::LayoutExists => "layout_exists",
        Refusal::LayoutMissing => "layout_missing",
        Refusal::LayoutFailed { .. } => "layout_failed",
    }
}

/// What a plan would record, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTrackPlan *` the caller releases with `free_rola_write_track_plan`.
/// `_subject_count` and `_subject_at` name the subjects, each a `RolaWriteTrackSubject *`
/// released with `free_rola_write_track_subject`; `_unchanged` is the count of files that hold
/// what the Layout already names; `_prefill_count` and `_prefill_at` answer the words each
/// subject is to be asked with; and `_refused` answers the refusal that stops the run with a
/// `RolaWriteTrackRefusal *` released with `free_rola_write_track_refusal`, or null when the
/// plan would go ahead.
#[lazyffi(export = RolaWriteTrackPlan)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackPlan {
    /// The subjects a message is asked for, in the order the run named them.
    subjects: Vec<WriteTrackSubject>,
    /// How many files hold what the Layout already names.
    unchanged: u64,
    /// What each subject is to be asked with, one per subject.
    prefill: Vec<String>,
    /// What stops the run before anything is written, when anything does.
    refused: Option<WriteTrackRefusal>,
}

impl WriteTrackPlan {
    /// The answer a plan is handed over as.
    pub(crate) fn of(
        subjects: &[Subject],
        unchanged: usize,
        prefill: &[String],
        refused: Option<&Refusal>,
    ) -> Self {
        Self {
            subjects: subjects.iter().map(WriteTrackSubject::from).collect(),
            unchanged: u64::try_from(unchanged).unwrap_or(u64::MAX),
            prefill: prefill.to_vec(),
            refused: refused.map(WriteTrackRefusal::from),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackPlan {
    /// How many subjects a message is asked for.
    #[must_use]
    pub const fn subject_count(&self) -> usize {
        self.subjects.len()
    }

    /// One subject a message is asked for, or null past the end.
    #[must_use]
    pub fn subject_at(&self, index: usize) -> Option<WriteTrackSubject> {
        self.subjects.get(index).cloned()
    }

    /// How many files hold what the Layout already names.
    #[must_use]
    pub const fn unchanged(&self) -> u64 {
        self.unchanged
    }

    /// How many words the plan prefills, one per subject.
    #[must_use]
    pub const fn prefill_count(&self) -> usize {
        self.prefill.len()
    }

    /// One word the plan prefills, or an empty string past the end.
    #[must_use]
    pub fn prefill_at(&self, index: usize) -> String {
        self.prefill.get(index).cloned().unwrap_or_default()
    }

    /// What stops the run before anything is written, or null when the plan goes ahead.
    #[must_use]
    pub fn refused(&self) -> Option<WriteTrackRefusal> {
        self.refused.clone()
    }
}

/// What carrying a plan out came to, as the C ABI hands it over.
///
/// # FFI
///
/// A `RolaWriteTrackApply *` the caller releases with `free_rola_write_track_apply`.
/// `_item_count` and `_item_at` name the subjects recorded, each a `RolaWriteTrackItem *`
/// released with `free_rola_write_track_item`; `_refused_count` and `_refused_at` answer what
/// stopped the run, each a `RolaWriteTrackRefusal *` released with
/// `free_rola_write_track_refusal`.
#[lazyffi(export = RolaWriteTrackApply)]
#[derive(Debug, Clone, Default)]
pub struct WriteTrackApply {
    /// One item per subject recorded, in the order the run named them.
    items: Vec<WriteTrackItem>,
    /// What stopped the run after the plan was made, one refusal at most.
    refused: Vec<WriteTrackRefusal>,
}

impl WriteTrackApply {
    /// The answer a carried-out plan is handed over as.
    pub(crate) fn of(outcome: &Outcome) -> Self {
        Self {
            items: outcome.items.iter().map(WriteTrackItem::from).collect(),
            refused: outcome
                .refused
                .iter()
                .map(WriteTrackRefusal::from)
                .collect(),
        }
    }
}

#[lazyffi(export = rola_)]
impl WriteTrackApply {
    /// How many subjects were recorded.
    #[must_use]
    pub const fn item_count(&self) -> usize {
        self.items.len()
    }

    /// One subject that was recorded, or null past the end.
    #[must_use]
    pub fn item_at(&self, index: usize) -> Option<WriteTrackItem> {
        self.items.get(index).cloned()
    }

    /// How many refusals stopped the run, which is at most one.
    #[must_use]
    pub const fn refused_count(&self) -> usize {
        self.refused.len()
    }

    /// One refusal that stopped the run, or null past the end.
    #[must_use]
    pub fn refused_at(&self, index: usize) -> Option<WriteTrackRefusal> {
        self.refused.get(index).cloned()
    }
}

/// How a file is to be tracked.
#[derive(Debug, Clone, Default)]
pub struct TrackOptions {
    /// The chunking policy to write with, or empty for the store's own choice.
    pub policy: String,
    /// The account that holds the entry, or nothing to keep the existing owner.
    pub owner: Option<String>,
    /// What the entry says about itself.
    pub description: String,
}

/// The batch workflow: read a plan, then carry it out, and record what the plan named.
pub mod batch {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Component, Path, PathBuf};

    use log::info;
    use rorolala_errors::Failure as _;
    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{Batch, EntryKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::{
        Blake3Hash, Chunking, Key, Lockable as _, StorageBackend as _, StorageSet, key_of_file,
    };
    use rorolala_tree::{Staging, Tree, TreeNodes};
    use rorolala_utils_constants::{WORKSPACE_IGNORE_RULES_DIR, WORKSPACE_LAYOUT_DIR};
    use rorolala_utils_lazyffi::{StrSpan, lazyffi};
    use rorolala_utils_location::{Locate as _, normalize};
    use rorolala_utils_progress::Progress;
    use rorolala_vcs::{Creator, Message, VCSIndex, VCSIndexBatch, Variant, Version};
    use rorolala_workspace::{DATA_DIR, Merging, Pending, Workspace};
    use rorolala_workspace_analyze::{
        Cache, Entry, PathRename, Stamp, cache_path, entry_of, tree_diff_entries, walk,
    };
    use serde::Deserialize;
    use uuid::Uuid;

    use super::{WriteTrackApply, WriteTrackPlan};

    use crate::tree_refs;
    use crate::write::entry::{self, Scope, locate};
    use crate::write::request::{Common, WriteCommon};
    use crate::write::{Cancellation, WriteError};

    /// How alike two text files have to be to count as the same file moved.
    const ALIKE: f32 = 0.6;

    /// How many loose objects a recording leaves before it packs the index.
    ///
    /// What a pack costs is a rewrite of every object the index holds, so packing after every run is a
    /// run whose cost grows with the index for a saving that does not. A few hundred loose objects is
    /// when one pack is worth the rewrite; until then they are valid loose objects a later run settles.
    const LOOSE_BEFORE_PACK: usize = 256;

    /// How many packs the index may hold before a recording gathers them into one.
    ///
    /// A run writes what it makes as one pack, so a run that never gathered would leave a pack per run
    /// behind, and every lookup walks every pack. A handful is what a run of them is worth; past that the
    /// walk is the reading rather than the lookup, and one rewrite is cheaper than it.
    const PACKS_BEFORE_REPACK: usize = 8;

    /// What a batch recording may do beside recording what changed.
    // The flags are independent answers a caller gave: whether another account's file is recorded
    // anyway, whether the record is amended rather than added to, whether an ignored file may be named,
    // and whether the words of the version being replaced are kept. Making each a two-variant enum would
    // say no more than the bool does while writing every use of it out twice.
    #[derive(Debug, Clone, Copy, Default)]
    #[allow(
        clippy::struct_excessive_bools,
        reason = "each flag is an independent choice a caller makes about one recording"
    )]
    pub struct Options {
        /// Record a file another account holds in the Vault's fetched copy anyway.
        pub force: bool,
        /// Replace each file's version rather than adding one after it.
        pub replace: bool,
        /// Record a file the ignore rules govern when the run names it.
        pub include_ignored: bool,
        /// Carry the words of the version being replaced, since the run gave none of its own.
        pub keep_words: bool,
        /// The cut every file this run writes is to be made with, by its registered name.
        pub policy: Option<&'static str>,
    }

    /// The words a batch recording draws itself with.
    ///
    /// The library names no progress of its own: what a bar says is the caller's language, and a bar the
    /// library titled would be the one place a command could not translate.
    #[derive(Debug, Clone)]
    pub struct Messages {
        /// What reading every candidate file is drawn under.
        pub enumerating: String,
        /// What writing their content is drawn under.
        pub writing: String,
        /// What making their versions is drawn under.
        pub recording: String,
    }

    impl Default for Messages {
        fn default() -> Self {
            Self {
                enumerating: "reading the files".to_owned(),
                writing: "writing the content".to_owned(),
                recording: "recording".to_owned(),
            }
        }
    }

    /// What one batch recording works over.
    pub struct Carry<'a> {
        /// The Workspace being worked in.
        pub workspace: &'a Workspace,
        /// The Layout being worked in.
        pub layout: &'a Layout,
        /// The stores a file's content is written to.
        pub store: &'a StorageSet,
        /// The index the versions are written to.
        pub index: &'a VCSIndex,
        /// The account the versions are made as.
        pub creator: &'a str,
        /// The ignore rules the tree is read with.
        pub rules: &'a IgnoreRuleSet,
        /// The words the run is drawn with.
        pub messages: &'a Messages,
    }

    /// Why a batch recording will not do what it was asked.
    ///
    /// A refusal is a decision, not a failure: the command turns one into its own words and exit code,
    /// while [`WriteError`] is what the library could not do at all.
    #[derive(Debug, Clone)]
    pub enum Refusal {
        /// A name is not a file or a directory inside the Workspace.
        File {
            /// The name as it was written.
            path: String,
            /// What is wrong with it.
            kind: FileKind,
        },
        /// The names are ones the ignore rules govern, so they cannot be selected.
        Ignored {
            /// What was named, as it was written.
            paths: Vec<String>,
        },
        /// A file's recorded chunking preference names a policy this build does not carry.
        Preference {
            /// The path whose preference it is.
            path: String,
            /// The name the preference holds.
            name: String,
        },
        /// The Layout names paths the tree does not hold.
        Lost {
            /// The paths the Layout names and the tree does not hold.
            paths: Vec<String>,
        },
        /// The changed files are ones the Vault's fetched copy says another account holds.
        Unowned {
            /// The paths that are not this account's to record.
            paths: Vec<String>,
        },
        /// A file `--replace` names has no version the Layout records.
        Unrecorded {
            /// The path named.
            path: String,
        },
        /// The version `--replace` names is a merge, and replacing it would drop what was joined in.
        Merge {
            /// The path named.
            path: String,
        },
        /// A variant is waiting to be joined into the file, and an amend would drop that join.
        Merging {
            /// The path named.
            path: String,
        },
        /// A variant file no longer holds the variant's own content.
        MergeChanged {
            /// The variant file that changed.
            path: String,
        },
        /// A tree cannot be recorded with `--replace` or `--policy`.
        TreeUnsupported,
        /// A tree has a conflict that was never settled.
        TreeConflict {
            /// The tree.
            path: String,
        },
        /// A Layout change names a path that is already there.
        LayoutExists,
        /// A Layout change names a path that is not there.
        LayoutMissing,
        /// The Layout failed for another reason.
        LayoutFailed {
            /// What the Layout said.
            cause: String,
        },
    }

    /// The ways a name is not a file a run may record.
    #[derive(Debug, Clone, Copy)]
    pub enum FileKind {
        /// It is not a file.
        NotAFile,
        /// It is not inside the Workspace.
        OutsideWorkspace,
        /// It is part of the Workspace's own data rather than its work.
        InsideData,
        /// A name component holds a backslash, which a tree path cannot carry as one name.
        BadName,
    }

    /// One thing a batch recording asks a message for: a file, or a tree taken as one file.
    #[derive(Debug, Clone)]
    pub struct Subject {
        /// Whether the subject is a tree's structure rather than a file's content.
        pub tree: bool,
        /// The key the editing file names the subject's section by.
        pub key: String,
        /// The path as a person knows it.
        pub path: String,
        /// The digest of the content the subject was read from, as lowercase hex, or empty for a
        /// tree.
        ///
        /// A file's digest is the content key its bytes hash to, so an apply can tell whether the
        /// content it planned is still the content on disk. A tree is not content a key names: what
        /// it records is its staged structure and the description waiting beside it, and there is
        /// no staging read here that would speak for both, so the field is empty rather than made
        /// to mean less than it looks.
        pub digest: String,
    }

    /// What happened to one subject a run recorded.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Action {
        /// It was not recorded before, and now is.
        Added,
        /// It was recorded, and its content changed.
        Updated,
        /// The version it was at was replaced by a new one.
        Replaced,
    }

    /// One subject a run recorded, as the command reports it.
    #[derive(Debug, Clone)]
    pub struct Item {
        /// Where it sits in the Layout.
        pub path: String,
        /// What happened to it.
        pub action: Action,
    }

    /// What carrying a plan out came to.
    #[derive(Debug, Clone, Default)]
    pub struct Outcome {
        /// One item per subject recorded, in the order the run named them.
        pub items: Vec<Item>,
        /// What stopped the run after the plan was made, one refusal at most.
        pub refused: Vec<Refusal>,
    }

    /// What a batch recording found and means to write.
    ///
    /// A plan is what a caller reads to say what each subject did: it lists the subjects a message is
    /// asked for, in the order the run named their paths, and the files behind them are only the plan's
    /// own business, which is why they are not exposed.
    pub struct Plan {
        /// The files whose content is to be recorded, in the order the run named their paths.
        files: Vec<Changed>,
        /// The trees whose staged work is to be recorded.
        trees: Vec<TreeChange>,
        /// The subjects a message is asked for, in the order the run named them.
        subjects: Vec<Subject>,
        /// The words a replacing run keeps, one per subject.
        prefill: Vec<String>,
        /// How many files hold what the Layout already names.
        unchanged: usize,
        /// What stops the run before anything is written, when anything does.
        refused: Option<Refusal>,
        /// What the plan's reading found for the paths the cache write remembers, and nothing else.
        ///
        /// A plan reads the whole tree to find what changed, and an apply writes down only what the
        /// reading reported as changed, gained, moved or lost: keeping the rest would make a plan of
        /// one file carry the reading of a whole Workspace.
        readings: BTreeMap<LayoutPath, Entry>,
    }

    impl Plan {
        /// A plan that stops before it read anything.
        const fn stopped(refusal: Refusal) -> Self {
            Self {
                files: Vec::new(),
                trees: Vec::new(),
                subjects: Vec::new(),
                prefill: Vec::new(),
                unchanged: 0,
                refused: Some(refusal),
                readings: BTreeMap::new(),
            }
        }

        /// What stops the run, when anything does.
        #[must_use]
        pub const fn refused(&self) -> Option<&Refusal> {
            self.refused.as_ref()
        }

        /// The subjects a message is asked for, in the order the run named them.
        #[must_use]
        pub fn subjects(&self) -> &[Subject] {
            &self.subjects
        }

        /// What each subject is to be asked with, one per subject.
        ///
        /// A replacing run that gave no words of its own opens on the words the version being replaced
        /// had; every other run opens on nothing, since it has nothing to keep.
        #[must_use]
        pub fn prefill(&self) -> &[String] {
            &self.prefill
        }

        /// How many files are to be recorded.
        #[must_use]
        pub const fn changed(&self) -> usize {
            self.files.len()
        }

        /// How many files hold what the Layout already names.
        #[must_use]
        pub const fn unchanged(&self) -> usize {
            self.unchanged
        }
    }

    /// One file whose content is to be recorded.
    struct Changed {
        /// Which of the run's names brought this file in, so messages are asked in the run's order.
        named_at: usize,
        /// Where it sits in the Layout.
        path: LayoutPath,
        /// Where it sits on disk.
        disk: PathBuf,
        /// The digest of its content as `enumerate` read it, as lowercase hex.
        ///
        /// The reading that says whether it changed is the reading that hashes it, so the digest is
        /// kept there rather than asked of the file a second time.
        digest: String,
        /// What the plan's reading found at this path, when the reading looked at it.
        ///
        /// The reading that says whether the file changed has already hashed it and worked out its
        /// spans, so they are kept here for the enumerating and the write to reuse instead of
        /// reading the same bytes again.
        reading: Option<Entry>,
        /// The `Uuid` it is known by: the one it holds, or the one it is about to be given.
        id: Uuid,
        /// What the Layout holds for it, when it holds anything.
        data: Option<MutableData>,
        /// The cut it is to be written with, by its registered name, when one was settled.
        policy: Option<&'static str>,
        /// Where the reading found it, when naming it confirmed a move.
        moved_from: Option<LayoutPath>,
        /// The version it is at now, when it was recorded before.
        recorded: Option<Recorded>,
        /// The tree it is inside, when it is a place of one rather than a path of the Layout.
        entry: Option<EntryPlace>,
    }

    /// Where a file inside a tree stands: the tree, and its path from that tree's root.
    ///
    /// A place of a tree is not a path of the Layout, so what records it is the tree's staging area
    /// rather than the Layout's own batch.
    #[derive(Debug, Clone)]
    struct EntryPlace {
        /// The tree holding the place.
        tree: Tree,
        /// The path, tree-root relative.
        path: String,
    }

    /// One tree whose staged work is to be recorded.
    struct TreeChange {
        /// Which of the run's names brought this tree in.
        named_at: usize,
        /// The tree itself.
        tree: Tree,
    }

    /// One candidate file, read and weighed before anything is asked or written.
    struct Enumerated {
        /// The file itself.
        file: Changed,
        /// Whether what it holds is a change from what the Layout names.
        changed: bool,
    }

    /// One file whose content has been put into the store, and what was found about it.
    struct Staged {
        /// The file itself.
        file: Changed,
        /// The key its content is stored under.
        storage: Key,
        /// What the cache is to write down for the file's recording, when its path is one the cache
        /// holds; a place of a tree is the tree's own reading and has no line here.
        entry: Option<Entry>,
    }

    /// A file's recorded version, and what its variant holds.
    ///
    /// The variant is kept whole rather than only the base hash because amending reads the base from it
    /// and writes a variant of its own without needing the version object it was made from.
    struct Recorded {
        /// The version the Layout names now.
        version: Version,
        /// The variant that version points at.
        variant: Variant,
        /// The key the version's content is stored under.
        storage: [u8; 32],
    }

    /// Why an internal step stopped: a refusal the command words, or a write that failed.
    #[derive(Debug)]
    pub(super) enum Stop {
        /// The run cannot be done as asked, for a reason the command words.
        Refused(Refusal),
        /// The run stopped for a reason the library reports.
        Failed(WriteError),
    }

    impl From<Refusal> for Stop {
        fn from(refusal: Refusal) -> Self {
            Self::Refused(refusal)
        }
    }

    impl From<WriteError> for Stop {
        fn from(error: WriteError) -> Self {
            Self::Failed(error)
        }
    }

    /// Reads what a plan is made of, and keeps the refusal the command is to word.
    fn plan_run(
        carry: &Carry<'_>,
        cwd: &Path,
        names: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Plan, WriteError> {
        match planned(carry, cwd, names, options, progress, cancellation) {
            Ok(plan) => Ok(plan),
            Err(Stop::Refused(refusal)) => Ok(Plan::stopped(refusal)),
            Err(Stop::Failed(error)) => Err(error),
        }
    }

    /// The order is the plan: the gates a run may refuse whole are read before any candidate is hashed,
    /// and the trees are read after the files because a tree is one unit of work recorded after them.
    #[allow(
        clippy::too_many_lines,
        reason = "the plan is one reading of every gate in the order the gates have to be read"
    )]
    fn planned(
        carry: &Carry<'_>,
        cwd: &Path,
        names: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Plan, Stop> {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }

        let root = normalize(carry.workspace.get_root());

        // A variant file is content waiting to be joined rather than work to record, so where it lies is
        // left out of every reading here, and a file waiting for one is recorded as the merge it is.
        let merging = Merging::read(&root);
        let ignored = merging.ignored(carry.layout);

        // The reading is the one that does not write: a plan is read before the editor is opened, so it
        // must leave the cache as it found it, and what the run does record is written down by `apply`.
        // It keeps what it read, so the candidates reuse those digests and spans instead of hashing
        // the same files again.
        let (diff, readings) = tree_diff_entries(carry.layout, carry.workspace, ALIKE, carry.rules)
            .map_err(|error| WriteError::Layout {
                reason: error.to_string(),
            })?;

        // Recording works on a tree that is settled: a path the Layout names and the tree does not hold
        // is something to settle first, with `rola align`, rather than something to record around. A
        // move is not one of these, naming a path where it is now is how a move is confirmed.
        if !diff.lost.is_empty() {
            return Err(Refusal::Lost {
                paths: diff
                    .lost
                    .iter()
                    .map(|path| path.as_str().to_owned())
                    .collect(),
            }
            .into());
        }

        // A path that is a tree, or inside one, is recorded as that tree rather than as the files under
        // it; what is left is what prepares as files.
        let file_names: Vec<(usize, String)> = names
            .iter()
            .enumerate()
            .filter(|(_, given)| !names_tree(&root, cwd, given))
            .map(|(at, given)| (at, given.clone()))
            .collect();

        let prepared = prepare(
            carry,
            cwd,
            &file_names,
            &diff.renamed,
            &readings,
            &ignored,
            options.include_ignored,
            options.policy,
            cancellation,
        )?;

        // A file the Vault's fetched copy says another account holds is not one to record: the version
        // made here is one this side cannot push, so recording it makes the conflict rather than
        // avoiding it. Only what the tree says changed is asked about, a file that did not change records
        // nothing, and a Vault that tracks nothing, a copy that is not there and a file the copy does not
        // name are all answered with nothing to refuse.
        if !options.force {
            let tracked = crate::status::tracked_vault(carry.workspace);
            let unowned = crate::status::unowned(
                carry.workspace,
                carry.layout,
                tracked.as_deref(),
                Some(carry.creator),
                &diff,
            )
            .map_err(|error| WriteError::Layout {
                reason: error.to_string(),
            })?;
            let selected: BTreeSet<&str> = prepared.iter().map(|file| file.path.as_str()).collect();
            let mut blocked: Vec<String> = unowned
                .into_iter()
                .filter(|path| selected.contains(path.as_str()))
                .collect();
            let copy = crate::status::vault_copy(carry.workspace);
            for file in &prepared {
                if file.entry.is_none() {
                    continue;
                }
                let record_owner = file.data.as_ref().and_then(|data| data.owner());
                if super::position_blocked(copy.as_ref(), file.id, record_owner, carry.creator) {
                    blocked.push(file.path.as_str().to_owned());
                }
            }

            if !blocked.is_empty() {
                return Err(Refusal::Unowned { paths: blocked }.into());
            }
        }

        // What is worth reading is what the tree says changed, plus what `--replace` names and what the
        // reading could not look at: a file the Layout agrees with holds content the store already has, so
        // it is not read at all.
        let recordable: BTreeSet<LayoutPath> = diff
            .modified
            .iter()
            .chain(diff.untagged.iter())
            .cloned()
            .collect();

        // A file the reading could not look at is not one it can say did not change, so it is read again
        // here rather than skipped: what it then finds is either its content recorded or the failure.
        let unreadable: BTreeSet<&str> = diff
            .failed
            .iter()
            .map(|failed| failed.path.as_str())
            .collect();

        let before = prepared.len();
        let candidates: Vec<Changed> = prepared
            .into_iter()
            .filter(|file| {
                // The workspace reading does not read inside a tree, so a place of one is never in
                // what it says changed; what `prepare` found there is the only word on it.
                options.replace
                    || file.entry.is_some()
                    || recordable.contains(&file.path)
                    || unreadable.contains(file.path.as_str())
            })
            .collect();
        let mut unchanged = before.saturating_sub(candidates.len());

        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        let enumerated = enumerate(
            carry.index,
            &runtime,
            progress,
            carry.messages,
            candidates,
            options.replace,
            cancellation,
        )?;

        let mut changing = Vec::new();
        for file in enumerated {
            if file.changed {
                changing.push(file.file);
            } else {
                unchanged += 1;
            }
        }

        // A tree named, or standing under a directory named, is one subject of the recording, taken as
        // one file: a file's own message and the group's cover it the same way. One with nothing a
        // commit would record is not a subject at all, the way a file that did not change is not.
        let mut trees = Vec::new();
        for tree in trees_named(names, carry.workspace, carry.layout, cwd, cancellation)? {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }
            if tree_needs_commit(&tree.tree, carry.layout, carry.index, carry.store, &runtime)? {
                trees.push(tree);
            }
        }

        // A tree another account holds is not one to record either, for the same reason a file is
        // not: the version made here is one this side cannot push, so recording it makes the
        // conflict rather than avoiding it. The check is on the trees this run would commit, not on
        // what the diff saw, since a tree's staged structure differs from its work.
        if !options.force && !trees.is_empty() {
            let held: Vec<(LayoutPath, Uuid)> = trees
                .iter()
                .filter_map(|change| {
                    let path = change.tree.layout_path().ok()?;
                    let id = carry.layout.id_of(&path)?;

                    Some((path, id))
                })
                .collect();
            let copy = crate::status::vault_copy(carry.workspace);
            let mut blocked = super::trees_held_elsewhere(&held, copy.as_ref(), carry.creator);
            for change in &trees {
                let Some(staged) =
                    change
                        .tree
                        .staging()
                        .structure()
                        .map_err(|error| WriteError::Tree {
                            reason: error.to_string(),
                        })?
                else {
                    continue;
                };
                let recorded = runtime
                    .block_on(change.tree.recorded_structure(
                        carry.layout,
                        carry.index,
                        carry.store,
                    ))
                    .map_err(|error| WriteError::Tree {
                        reason: error.to_string(),
                    })?;
                let Some(tree_path) = change.tree.layout_path().ok() else {
                    continue;
                };

                for entry in staged.entries() {
                    let Some(record) = entry.record() else {
                        continue;
                    };
                    let unchanged = recorded
                        .entry(entry.path())
                        .and_then(|recorded| recorded.record())
                        .is_some_and(|was| was == record);
                    if unchanged {
                        continue;
                    }
                    if super::position_blocked(
                        copy.as_ref(),
                        record.id(),
                        record.owner(),
                        carry.creator,
                    ) {
                        let shown = if tree_path.is_root() {
                            entry.path().to_owned()
                        } else {
                            format!("{}/{}", tree_path.as_str(), entry.path())
                        };
                        blocked.push(shown);
                    }
                }
            }

            if !blocked.is_empty() {
                return Err(Refusal::Unowned { paths: blocked }.into());
            }
        }

        // A tree has no content to cut and no version to amend, so the flags that act on those are not
        // a tree's to carry: a run naming one is told so before anything is asked or written.
        if (options.replace || options.policy.is_some()) && !trees.is_empty() {
            return Err(Refusal::TreeUnsupported.into());
        }

        let subjects = subjects_for(&changing, &trees, names.len());

        // An amend with no new words keeps the ones the replaced version said, so they are what the
        // editor opens on and what a run with no editor records as they stand. They are read from the
        // index only in that case, so a run that says what it wants never pays for them.
        let prefill = if options.replace && options.keep_words {
            replaced_messages(carry.index, &runtime, &changing, cancellation)?
        } else {
            vec![String::new(); subjects.len()]
        };

        // What the cache is told at the end of an apply is every reading the plan made that the cache
        // does not already hold: a path that changed, a move's target, an untracked file, or a
        // tracked file the cache has never described and whose move a later reading must still
        // recognise. A reading the cache already holds is not carried, so a plan of one file does
        // not carry a whole Workspace's readings, and a file the reading could not look at has
        // nothing to write down.
        let previous = Cache::read(&cache_path(&root, carry.layout));
        let kept: BTreeMap<LayoutPath, Entry> = readings
            .into_iter()
            .filter(|(path, entry)| previous.get(path) != Some(entry))
            .collect();

        Ok(Plan {
            files: changing,
            trees,
            subjects,
            prefill,
            unchanged,
            refused: None,
            readings: kept,
        })
    }

    /// Resolves each name against the Layout and the tree, or refuses.
    ///
    /// A name is written the way a shell writes one, relative to where the run was made or absolute, and
    /// what a Layout names is a path relative to the Workspace root, so one becomes the other here. A
    /// directory is taken recursively through the same walk the tree reading uses, so what the Workspace
    /// keeps for itself and what another Workspace holds are left out.
    ///
    /// Each file's cut is settled here as well: the run's `policy` if it named one, else the preference
    /// the entry already has, else nothing. Settling it before anything is asked or written is what lets
    /// a preference this build cannot honour stop the run with the Workspace untouched.
    ///
    /// Each file carries the reading the plan already made of it, when it made one, so the recording
    /// reuses the digests and spans it found rather than reading the file again.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "preparing a name needs the Layout, the readings it is judged by, the rules and the cut, and the steps are one pass over the names"
    )]
    fn prepare(
        carry: &Carry<'_>,
        cwd: &Path,
        names: &[(usize, String)],
        renames: &[PathRename],
        readings: &BTreeMap<LayoutPath, Entry>,
        ignored: &BTreeSet<LayoutPath>,
        include_ignored: bool,
        policy: Option<&'static str>,
        cancellation: &Cancellation,
    ) -> Result<Vec<Changed>, Stop> {
        let layout = carry.layout;
        let root = normalize(carry.workspace.get_root());

        // What each name stands for: a file, or a directory whose files are taken in its place.
        let mut standing = Vec::with_capacity(names.len());

        // What a name was refused for being the ignore rules' business, named as it was written.
        let mut refused = Vec::new();

        for &(at, ref given) in names {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            let disk = normalize(&resolve(cwd, given));

            if !disk.exists() {
                return Err(Refusal::File {
                    path: given.clone(),
                    kind: FileKind::NotAFile,
                }
                .into());
            }

            let Ok(relative) = disk.strip_prefix(&root) else {
                return Err(Refusal::File {
                    path: given.clone(),
                    kind: FileKind::OutsideWorkspace,
                }
                .into());
            };

            if disk.is_dir() {
                // A directory the rules ignore is not this run's to record either: what it holds is
                // reached by the same walk the tree reading uses, and the rules govern what that gains.
                if !include_ignored && ignored_by_rules(carry, &root, &disk, relative, true)? {
                    refused.push(given.clone());
                    continue;
                }

                // A directory is read where it is rather than by walking the whole Workspace and
                // filtering, so naming `src/` reads `src/` alone.
                check_directory(relative, given)?;
                standing.push(Named::Directory(disk, at));
            } else if disk.is_file() {
                // A variant file is content waiting to be joined rather than work to record, so a run
                // that names one is asking for nothing and is answered with nothing.
                let path = file_path(relative, given)?;
                if ignored.contains(&path) {
                    continue;
                }

                // An ignored file cannot be selected, but a move's destination is the work's own file
                // wearing a new place, and a rule is not written against that.
                let ignored_here = if include_ignored {
                    false
                } else {
                    ignored_by_rules(carry, &root, &disk, relative, false)?
                };
                if !selectable(ignored_here, &path, renames) {
                    refused.push(given.clone());
                    continue;
                }

                standing.push(Named::File(path, disk, at));
            } else {
                return Err(Refusal::File {
                    path: given.clone(),
                    kind: FileKind::NotAFile,
                }
                .into());
            }
        }

        if !refused.is_empty() {
            return Err(Refusal::Ignored { paths: refused }.into());
        }

        // A directory is read through the same walk the tree reading uses, so what it leaves out, the
        // Workspace's own `.rola`, a Workspace nested inside it, a symbolic link, is left out here too,
        // and so is every variant file among what it found.
        let mut files: Vec<(usize, LayoutPath, PathBuf)> = Vec::new();
        for name in standing {
            match name {
                Named::File(path, disk, at) => files.push((at, path, disk)),
                Named::Directory(disk, at) => {
                    // A walk started inside the tree does not see the directories above it, so whether
                    // the whole-tree walk would have descended into this one is told here; a directory
                    // it would not have reached holds work that is not this Workspace's.
                    if !reachable(root.as_path(), &disk) {
                        continue;
                    }

                    let mut under: Vec<(usize, LayoutPath, PathBuf)> = Vec::new();
                    for found in walk(&disk)
                        .0
                        .into_iter()
                        .filter(|found| found.kind == EntryKind::File)
                    {
                        let Some(relative) = found.disk.strip_prefix(&root).ok() else {
                            continue;
                        };
                        let path = LayoutPath::from_relative(relative).map_err(|error| {
                            Stop::Failed(WriteError::InvalidPath {
                                path: found.disk.display().to_string(),
                                reason: error.to_string(),
                            })
                        })?;

                        if ignored.contains(&path) {
                            continue;
                        }

                        // What the rules ignore is not selected by a directory's expansion either:
                        // it was never named, so there is nothing to refuse, it is simply left out.
                        let ignored_here = if include_ignored {
                            false
                        } else {
                            ignored_by_rules(carry, &root, &found.disk, relative, false)?
                        };
                        if !selectable(ignored_here, &path, renames) {
                            continue;
                        }

                        under.push((at, path, found.disk));
                    }
                    under.sort_by(|left, right| left.1.cmp(&right.1));
                    files.extend(under);
                }
            }
        }

        // The tree a place of a tree is read through wants one runtime for the whole preparation: a
        // runtime per name would be a thread pool per file.
        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        // A file named twice (under a directory that was named as well, or as itself) is one file, so it
        // is recorded once.
        let mut seen = BTreeSet::new();
        files.retain(|(_, path, _)| seen.insert(path.clone()));

        let mut prepared = Vec::with_capacity(files.len());

        for (named_at, path, disk) in files {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            // A path the tree moved still has its entry under where it was, so the entry is read there.
            // The move itself is made only as the file is recorded, a move the file did not change under
            // is not recorded at all, and is left to `rola align`, so a run that is refused before then,
            // for a message it could not be given, has changed nothing.
            let moved_from = renames
                .iter()
                .find(|rename| rename.to == path)
                .map(|rename| rename.from.clone());
            let source = moved_from.as_ref().unwrap_or(&path);

            // A path of the Layout is what the Layout says it is; a path inside a tree is a place of
            // that tree, whose record is read from the tree rather than from the Layout.
            let (id, data, entry) = match layout
                .id_of(source)
                .and_then(|id| layout.entry(id).map(|data| (id, data)))
            {
                Some((id, data)) => (id, Some(data), None),
                None => match Tree::locate(&root, &disk) {
                    Ok(tree) => place_of(carry, &runtime, &path, &disk, tree)?,
                    Err(_) => (Uuid::new_v4(), None, None),
                },
            };

            let chosen = settle(policy, data.as_ref(), path.as_str())?;
            let reading = readings.get(&path).cloned();

            prepared.push(Changed {
                named_at,
                path,
                disk,
                digest: String::new(),
                reading,
                id,
                data,
                policy: chosen,
                moved_from,
                recorded: None,
                entry,
            });
        }

        Ok(prepared)
    }

    /// The place a file inside `tree` stands at, as the entry it already is or the one it is to be
    /// given.
    ///
    /// A name that is a place of the tree's own structure, or of a structure the tree pins, is read
    /// as a position: what it records is where the version is taken from, and a file that is not one
    /// yet is given a `Uuid` of its own.
    fn place_of(
        carry: &Carry<'_>,
        runtime: &tokio::runtime::Runtime,
        path: &LayoutPath,
        disk: &Path,
        tree: Tree,
    ) -> Result<(Uuid, Option<MutableData>, Option<EntryPlace>), Stop> {
        let Some(relative) = relative_to_tree(&tree, disk) else {
            return Ok((Uuid::new_v4(), None, None));
        };

        let scope = Scope {
            workspace: carry.workspace,
            layout: carry.layout,
            index: carry.index,
            store: carry.store,
            runtime,
        };

        let found = locate(&scope, path).map_err(Stop::Failed)?;

        Ok(match found {
            Some(found) => (
                found.id,
                Some(found.data),
                Some(EntryPlace {
                    tree,
                    path: relative,
                }),
            ),
            None => (
                Uuid::new_v4(),
                None,
                Some(EntryPlace {
                    tree,
                    path: relative,
                }),
            ),
        })
    }

    /// The path of `disk` from the root of `tree`, `/` separated.
    fn relative_to_tree(tree: &Tree, disk: &Path) -> Option<String> {
        let relative = disk.strip_prefix(tree.root()).ok()?;
        let parts: Option<Vec<&str>> = relative
            .components()
            .map(|component| component.as_os_str().to_str())
            .collect();

        let parts = parts?;
        if parts.is_empty() {
            return None;
        }

        Some(parts.join("/"))
    }

    /// The cut one file is to be written with: the run's, else the entry's preference, else none.
    /// A preference this build cannot honour is a refusal rather than a fall back. Falling back would
    /// write the file cut by something other than what it asks for, which is not a smaller failure than
    /// stopping: it is a write that does not deduplicate against what is already stored for the file,
    /// made silently, and discovered only when someone measures the store months later.
    fn settle(
        policy: Option<&'static str>,
        data: Option<&MutableData>,
        path: &str,
    ) -> Result<Option<&'static str>, Stop> {
        if let Some(name) = policy {
            return Ok(Some(name));
        }

        let Some(name) = data.and_then(MutableData::preference) else {
            return Ok(None);
        };

        rorolala_storage::policy(name).map_or_else(
            || {
                Err(Refusal::Preference {
                    path: path.to_owned(),
                    name: name.to_owned(),
                }
                .into())
            },
            |found| Ok(Some(found.name)),
        )
    }

    /// What one name on the command line stands for.
    enum Named {
        /// A file, where it sits on disk, and which name brought it in.
        File(LayoutPath, PathBuf, usize),
        /// A directory, where it sits on disk, and which name brought it in.
        Directory(PathBuf, usize),
    }

    /// The path `name` names, made absolute against the directory the run was made in.
    fn resolve(cwd: &Path, name: &str) -> PathBuf {
        if Path::new(name).is_absolute() {
            PathBuf::from(name)
        } else {
            cwd.join(name)
        }
    }

    /// Refuses a directory that cannot be named in the Layout: one outside the Workspace, or one that is
    /// part of the Workspace's own data. The Workspace root itself names nothing and is always allowed.
    fn check_directory(relative: &Path, given: &str) -> Result<(), Stop> {
        if relative.as_os_str().is_empty() {
            return Ok(());
        }

        file_path(relative, given)?;

        Ok(())
    }

    /// The path `relative` names, or the refusal for why it cannot be named in the Layout.
    fn file_path(relative: &Path, given: &str) -> Result<LayoutPath, Stop> {
        if relative.components().any(|component| match component {
            Component::Normal(name) => name.to_str().is_some_and(|name| name.contains('\\')),
            _ => false,
        }) {
            return Err(Refusal::File {
                path: given.to_owned(),
                kind: FileKind::BadName,
            }
            .into());
        }

        let Ok(path) = LayoutPath::from_relative(relative) else {
            return Err(Refusal::File {
                path: given.to_owned(),
                kind: FileKind::OutsideWorkspace,
            }
            .into());
        };

        if path.as_str().split('/').any(|part| part == DATA_DIR) {
            return Err(Refusal::File {
                path: given.to_owned(),
                kind: FileKind::InsideData,
            }
            .into());
        }

        Ok(path)
    }

    /// Whether the whole-tree walk would have descended into `dir`.
    ///
    /// The walk never descends into a directory that keeps a data directory of its own, that directory
    /// is a Workspace of its own, and a walk started inside the tree does not see the directories above
    /// it. So whether any of them is such a Workspace is asked here; a directory under one holds work
    /// that is not this Workspace's to record.
    fn reachable(root: &Path, dir: &Path) -> bool {
        let mut at = Some(dir);

        while let Some(current) = at {
            if current == root {
                return true;
            }
            if current.join(DATA_DIR).is_dir() {
                return false;
            }

            at = current.parent();
        }

        false
    }

    /// Whether `disk` under `root`, at `relative` from the Workspace root, is ignored by the rules
    /// governing it.
    ///
    /// A path strictly inside a tree is read by that tree's rules against the path from the tree
    /// root; a Layout path and a tree's own root are read by the Workspace's rules against the path
    /// from the Workspace root.
    fn ignored_by_rules(
        carry: &Carry<'_>,
        root: &Path,
        disk: &Path,
        relative: &Path,
        is_dir: bool,
    ) -> Result<bool, Stop> {
        let disk = normalize(disk);
        let Ok(tree) = Tree::locate(root, &disk) else {
            return Ok(carry.rules.is_ignore(relative, is_dir));
        };
        let tree_root = normalize(tree.root());
        if disk == tree_root {
            return Ok(carry.rules.is_ignore(relative, is_dir));
        }

        let Ok(inside) = disk.strip_prefix(&tree_root) else {
            return Ok(carry.rules.is_ignore(relative, is_dir));
        };
        let at = LayoutPath::from_relative(inside).map_err(|error| {
            Stop::Failed(WriteError::InvalidPath {
                path: disk.display().to_string(),
                reason: error.to_string(),
            })
        })?;
        let rules = tree.rules(carry.rules.clone()).map_err(|error| {
            Stop::Failed(WriteError::Tree {
                reason: error.to_string(),
            })
        })?;

        Ok(rules.ignored(at.as_str(), is_dir))
    }

    /// Whether `path` may be selected by a run reading with `ignored` already decided: not ignored,
    /// or a move's destination, which a rule is not written against.
    fn selectable(ignored: bool, path: &LayoutPath, renames: &[PathRename]) -> bool {
        if renames.iter().any(|rename| rename.to == *path) {
            return true;
        }

        !ignored
    }

    /// Whether the path `given` names is a tree, or is inside one.
    /// Whether `given` names a tree's own root, which a run records as that tree.
    ///
    /// A path inside a tree is not the tree: what it names is a place of the tree's work, recorded as
    /// a position of it, so it is prepared as a file and written by the tree's staging area.
    fn names_tree(root: &Path, cwd: &Path, given: &str) -> bool {
        let disk = normalize(&resolve(cwd, given));

        Tree::locate(root, &disk).is_ok_and(|tree| normalize(tree.root()) == disk)
    }

    /// Reads every candidate file and says which of them changed, before anything is asked or written.
    ///
    /// Whether a file is worth a message and a version is whether what is on disk differs from what
    /// the Layout names, and that is only known by hashing it. The reading the plan already made is
    /// reused while the file's stamp is the one it read; a file that changed since is hashed again.
    /// The bar is drawn over that reading, since it is the part a reader waits through.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] when `--replace` names a file the Layout records no version for or one whose
    /// version is a merge, and [`WriteError::Storage`] or [`WriteError::Index`] when a file or a version
    /// cannot be read.
    fn enumerate(
        index: &VCSIndex,
        runtime: &tokio::runtime::Runtime,
        progress: &Progress,
        messages: &Messages,
        candidates: Vec<Changed>,
        replace: bool,
        cancellation: &Cancellation,
    ) -> Result<Vec<Enumerated>, Stop> {
        let bytes: u64 = candidates.iter().map(|file| size_of(&file.disk)).sum();
        let mut task = (!candidates.is_empty())
            .then(|| progress.begin(messages.enumerating.clone(), Some(bytes)));

        let mut enumerated = Vec::with_capacity(candidates.len());

        for mut file in candidates {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            // What the file looks like now: the reading the plan made is reused while the file's
            // stamp is still the one it read, and only a file that has moved on is hashed again.
            let meta = std::fs::metadata(&file.disk).map_err(|error| WriteError::Storage {
                reason: error.to_string(),
            })?;
            let size = meta.len();
            let stamp = Stamp::of(&file.disk, &meta);

            let recorded = match &file.data {
                Some(data) => Some(read_recorded(index, runtime, data.version())?),
                None => None,
            };

            if replace {
                let Some(recorded) = &recorded else {
                    return Err(Refusal::Unrecorded {
                        path: file.path.as_str().to_owned(),
                    }
                    .into());
                };

                // Replacing a merge would drop what was joined in: a version has one base, and a merge
                // is the record of there being two.
                if recorded.variant.join().is_some() {
                    return Err(Refusal::Merge {
                        path: file.path.as_str().to_owned(),
                    }
                    .into());
                }
            }

            let key = match &file.reading {
                Some(reading) if reading.same_stamp(&stamp) => Key::new(reading.digest()),
                _ => key_of_file(&file.disk).map_err(|error| WriteError::Storage {
                    reason: error.to_string(),
                })?,
            };
            file.digest = key.hex();
            let changed = replace
                || recorded
                    .as_ref()
                    .is_none_or(|recorded| recorded.storage != *key.digest());

            if let Some(task) = &mut task {
                task.advance_by(size);
            }

            file.recorded = recorded;
            enumerated.push(Enumerated { file, changed });
        }

        Ok(enumerated)
    }

    /// How large a file is, or nothing when it cannot be looked at.
    ///
    /// Used for the bars alone, which are measured in bytes: a size that cannot be read is nothing to
    /// draw rather than a failure, since the write that follows reports the failure in its own words.
    fn size_of(path: &Path) -> u64 {
        std::fs::metadata(path).map_or(0, |data| data.len())
    }

    /// Puts the content of every file that is to be recorded into the store.
    ///
    /// These are the files [`enumerate`] found changed, so nothing else is written: a file whose content
    /// the store already has has nothing to put there. Each is read again, which is what makes this a
    /// pass of its own and what its bar is drawn over, the price of having asked for the message before
    /// writing.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Storage`] when the store refuses to write a file, and
    /// [`WriteError::Cancelled`] when the caller asked the run to stop.
    fn write(
        store: &StorageSet,
        runtime: &tokio::runtime::Runtime,
        progress: &Progress,
        messages: &Messages,
        changing: Vec<Changed>,
        cancellation: &Cancellation,
    ) -> Result<Vec<Staged>, Stop> {
        let bytes: u64 = changing.iter().map(|file| size_of(&file.disk)).sum();
        let mut task =
            (!changing.is_empty()).then(|| progress.begin(messages.writing.clone(), Some(bytes)));

        let mut staged = Vec::with_capacity(changing.len());

        for file in changing {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            // The stamp is read before the content is, as the cache reads it, so a file that changes
            // while it is being written leaves an entry whose stamp predates what the store took and
            // the next reading reads it again.
            let meta = std::fs::metadata(&file.disk).map_err(|error| WriteError::Storage {
                reason: error.to_string(),
            })?;
            let size = meta.len();
            let stamp = Stamp::of(&file.disk, &meta);

            // What a file is cut with is settled per file, so the write is told which cut to
            // make. A file nothing settled is written by the store's own choosing.
            let cut = file.policy.map(Chunking::Policy);

            let storage = runtime
                .block_on(store.put_file(&file.disk, cut, None))
                .map_err(|error| WriteError::Storage {
                    reason: error.to_string(),
                })?;

            // Only a path of the Layout is remembered by the cache; a place of a tree is the tree's
            // own reading, so nothing about it is written down here.
            let entry = if file.entry.is_none() {
                Some(committed_entry(&file, stamp, *storage.digest())?)
            } else {
                None
            };

            if let Some(task) = &mut task {
                task.advance_by(size);
            }

            staged.push(Staged {
                file,
                storage,
                entry,
            });
        }

        Ok(staged)
    }

    /// What the cache is to write down for a file the run put into the store.
    ///
    /// The digest is the one the store just wrote, and the agreement is that same digest: what the
    /// Layout is about to name is what the file held. The spans are the ones the plan's reading
    /// worked out while the content is still the content it read; a file whose content is not that
    /// is read once more for its spans, since the reading that remembers it must describe what is
    /// on disk now.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Internal`] when a file that was read before cannot be read again for
    /// its spans.
    fn committed_entry(file: &Changed, stamp: Stamp, recorded: [u8; 32]) -> Result<Entry, Stop> {
        let entry = match file
            .reading
            .as_ref()
            .filter(|reading| reading.digest() == recorded)
        {
            Some(reading) => {
                Entry::from_stamp(stamp, recorded, reading.spans().map(ToOwned::to_owned))
            }
            None => entry_of(&file.disk).map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?,
        };

        Ok(entry.with_agreed(Some(recorded)))
    }

    /// Carries a plan out, keeping the refusal the command is to word.
    fn apply_run(
        carry: &Carry<'_>,
        plan: Plan,
        messages: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Outcome, WriteError> {
        match applied(carry, plan, messages, options, progress, cancellation) {
            Ok(outcome) => Ok(outcome),
            Err(Stop::Refused(refusal)) => Ok(Outcome {
                items: Vec::new(),
                refused: vec![refusal],
            }),
            Err(Stop::Failed(error)) => Err(error),
        }
    }

    /// Carries a plan out, keeping the refusal the command is to word.
    /// The order is the plan: content before the index that names it, the index before the Layout, and
    /// the trees after every file, because a tree is one unit of work recorded as a version of its own.
    #[allow(
        clippy::too_many_lines,
        reason = "the apply is one sequence of writes whose order is the whole of what it does"
    )]
    fn applied(
        carry: &Carry<'_>,
        plan: Plan,
        messages: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Outcome, Stop> {
        if cancellation.is_cancelled() {
            return Err(WriteError::Cancelled.into());
        }

        let Plan {
            files,
            trees,
            subjects,
            prefill: _,
            unchanged: _,
            refused,
            readings,
        } = plan;

        if let Some(refusal) = refused {
            return Err(refusal.into());
        }

        // The caller is the one that pairs a message with a subject, so a list that does not is a caller
        // bug rather than a refusal the Workspace can act on.
        if messages.len() != subjects.len() {
            return Err(WriteError::Internal {
                reason: "the messages do not line up with the subjects".to_owned(),
            }
            .into());
        }

        let root = normalize(carry.workspace.get_root());
        let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        // What a recording says about a merge is read again here rather than carried from the plan: a
        // variant may have been brought in between the two, and the apply is what has to agree with the
        // workspace it is writing into.
        let mut merging = Merging::read(&root);

        // The messages split back to what each makes: a version of a file's content, or a version of a
        // tree's structure. The positions are kept so the run reports what it did in the order it was
        // asked, whatever order the writes then take.
        let mut file_texts: Vec<&str> = Vec::new();
        let mut file_slots: Vec<usize> = Vec::new();
        let mut tree_texts: Vec<&str> = Vec::new();
        let mut tree_slots: Vec<usize> = Vec::new();

        for (at, subject) in subjects.iter().enumerate() {
            if subject.tree {
                tree_texts.push(messages[at].as_str());
                tree_slots.push(at);
            } else {
                file_texts.push(messages[at].as_str());
                file_slots.push(at);
            }
        }

        let mut item_slots: Vec<Option<Item>> = Vec::with_capacity(subjects.len());
        item_slots.resize_with(subjects.len(), || None);

        let staged = write(
            carry.store,
            &runtime,
            progress,
            carry.messages,
            files,
            cancellation,
        )?;

        let mut committed = Vec::with_capacity(staged.len());
        let mut placed: Vec<(EntryPlace, Uuid, MutableData, String)> = Vec::new();

        // A version is one thing made per file, so the bar for making them counts files rather than the
        // bytes the content above was measured in.
        let mut placing = (!staged.is_empty()).then(|| {
            progress.begin(
                carry.messages.recording.clone(),
                Some(u64::try_from(staged.len()).unwrap_or(u64::MAX)),
            )
        });

        // What the run does to the Layout is gathered up and written when it is done, so a run that
        // records many files pays one read of what others wrote and one flushed write per shard rather
        // than the same for each file. The index is gathered the same way: one pack for the whole run.
        let mut batch = carry.layout.batch();
        let mut writes = carry.index.batch();

        for (at, file) in staged.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            let text = file_texts.get(at).copied().unwrap_or_default();

            // A file a variant is waiting for is recorded as the merge it is, and the waiting is over
            // once it is: what the merge was is read here, where the version is made.
            let pending = merging.at(file.file.id);

            let written = commit(
                carry.layout,
                carry.index,
                &runtime,
                carry.creator,
                &mut writes,
                &mut batch,
                file,
                text,
                options.replace,
                pending,
                &merging,
                &root,
            )?;

            if let Some(data) = written {
                let Some(place) = file.file.entry.clone() else {
                    return Err(WriteError::Internal {
                        reason: "a place of a tree was recorded with no tree".to_owned(),
                    }
                    .into());
                };

                placed.push((place, file.file.id, data, text.to_owned()));
            }

            if let Some(pending) = pending {
                if let Some(path) = merging.variant_path(carry.layout, pending) {
                    let disk = root.join(path.to_path_buf());

                    // A variant file that is already gone is one the merge can still be recorded from:
                    // the content that was brought in is what the version names, and the file was only
                    // how it was shown.
                    if disk.is_file() {
                        std::fs::remove_file(&disk).map_err(|error| WriteError::Internal {
                            reason: error.to_string(),
                        })?;
                    }
                }

                merging.remove(file.file.id);
            }

            // A place of a tree is not a path of the Layout, so the cache the workspace reading
            // keeps has nothing to record for it; the tree's own reading is what holds it, and the
            // write left no entry for it.
            if let Some(entry) = &file.entry {
                committed.push((file.file.path.clone(), entry.clone()));
            }
            item_slots[file_slots[at]] = Some(Item {
                path: file.file.path.as_str().to_owned(),
                action: if options.replace {
                    Action::Replaced
                } else if file.file.data.is_some() {
                    Action::Updated
                } else {
                    Action::Added
                },
            });

            if let Some(task) = &mut placing {
                task.advance_by(1);
            }
        }

        // What the run made in the index is written before the Layout that names it: a Layout naming a
        // version the index does not hold is a version nothing reads, so the objects are made first and
        // the Layout follows them. One pack for the whole run, and nothing the run wrote is left loose.
        runtime
            .block_on(writes.publish())
            .map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;

        // A place of a tree is written once the versions the run made are readable, and before the
        // Layout is committed, so a failure here leaves the Layout as it was.
        write_places(carry, &runtime, carry.creator, &placed)?;

        // What was recorded is what the tree and the Layout now agree on, so the cache is told so
        // below: a path recorded here must keep the digest just written, not the one the cache held
        // before the file changed.
        batch
            .commit()
            .map_err(|error| Stop::Refused(layout_refusal(error)))?;

        drop(placing);

        merging.write(&root).map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        // What the run recorded and what its reading found are written down once, in the write: a
        // plan writes nothing, and the next reading starts from what this one found rather than
        // walking the whole tree again to write down what it already read. A reading the cache does
        // not hold is written even when no path changed, since a later move is recognised by it.
        remember(carry.layout, &root, readings, &committed)?;

        // What the run wrote into the index is laid out with it, so a Workspace does not gather a loose
        // object per version it records. A run that recorded nothing has nothing to lay out.
        if !committed.is_empty() || !placed.is_empty() {
            pack_index(carry.index, &runtime);
        }

        // A tree is one unit of work: it is recorded after the files, since recording it writes a
        // version of its own rather than a version per file. What it records is the message its own
        // section in the same editor was asked for.
        for ((slot, tree), text) in tree_slots
            .iter()
            .zip(trees.iter())
            .zip(tree_texts.iter().copied())
        {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            let (path, added) = commit_tree(
                carry.layout,
                carry.index,
                carry.store,
                &runtime,
                carry.creator,
                &tree.tree,
                text,
                carry.rules,
                options.include_ignored,
            )?;

            item_slots[*slot] = Some(Item {
                path,
                action: if added {
                    Action::Added
                } else {
                    Action::Updated
                },
            });
        }

        let items = item_slots.into_iter().flatten().collect();

        Ok(Outcome {
            items,
            refused: Vec::new(),
        })
    }

    /// Lays the index's objects out as one pack, when this run has left enough of them to gather.
    ///
    /// A run writes what it makes as a pack already, so what gathers between packings is a pack per run
    /// rather than a loose file per object. What a gathering costs is a rewrite of every object the index
    /// holds, though, which grows with the index while what it saves does not, so a run gathers only when
    /// the loose objects it left number [`LOOSE_BEFORE_PACK`], or when the packs it left number more than
    /// [`PACKS_BEFORE_REPACK`], and until then they are valid where they are: a later run or `rola pack`
    /// settles them. It is best effort, a pack that cannot be made because another run holds the lock
    /// leaves an index that is correct and merely ungathered, and a failure here does not fail a
    /// recording that is already durable.
    fn pack_index(index: &VCSIndex, runtime: &tokio::runtime::Runtime) {
        let Ok(guard) = runtime.block_on(index.lock()) else {
            return;
        };

        let _ = runtime.block_on(guard.repack_when_due(LOOSE_BEFORE_PACK, PACKS_BEFORE_REPACK));
    }

    /// Writes down what a recording left the tree and the Layout agreeing on.
    ///
    /// Two sets of entries are written, once, over one read of the cache: what the plan's reading
    /// found for every path the run reported, and what the recording made of every file it wrote.
    /// The recording wins where the two meet, since a plan writes nothing: the cache a run reads is
    /// from before its own reading, and holding the digest the plan read would make a recorded file
    /// read as modified again on the very next status.
    ///
    /// A reading the cache does not hold is written even when no path changed, since it is what the
    /// next reading recognises a move by. When neither set has anything to write, the cache is left
    /// where it is: a recording that changed nothing has not made it stale and does not pay for a
    /// rewrite.
    ///
    /// # Errors
    ///
    /// Returns a message when the cache cannot be written.
    fn remember(
        layout: &Layout,
        root: &Path,
        readings: BTreeMap<LayoutPath, Entry>,
        committed: &[(LayoutPath, Entry)],
    ) -> Result<(), Stop> {
        if readings.is_empty() && committed.is_empty() {
            return Ok(());
        }

        let path = cache_path(root, layout);
        let mut cache = Cache::read(&path);

        for (layout_path, entry) in readings {
            cache.insert(layout_path, entry);
        }
        for (layout_path, entry) in committed {
            cache.insert(layout_path.clone(), entry.clone());
        }

        cache.write(&path).map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        Ok(())
    }

    /// Makes a version of the staged content and makes the Layout name it.
    ///
    /// `replace` builds the new version on what the version being replaced was built on, rather than on
    /// that version: the one that was there stands as if it had never been made, which is what an amend
    /// is. That base is carried by the replaced variant as the hash it is, so the version object it
    /// names is never read back to make the new one.
    #[allow(
        clippy::too_many_arguments,
        reason = "one version needs the file, the merge waiting for it and the batches the run gathers"
    )]
    fn commit(
        layout: &Layout,
        index: &VCSIndex,
        runtime: &tokio::runtime::Runtime,
        creator_name: &str,
        writes: &mut VCSIndexBatch,
        batch: &mut Batch<'_>,
        file: &Staged,
        text: &str,
        replace: bool,
        pending: Option<&Pending>,
        merging: &Merging,
        root: &Path,
    ) -> Result<Option<MutableData>, Stop> {
        if replace && pending.is_some() {
            return Err(Refusal::Merging {
                path: file.file.path.as_str().to_owned(),
            }
            .into());
        }

        let creator =
            Creator::try_from(creator_name.to_owned()).map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;
        let message = Message::try_from(text.to_owned()).map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        let creator_key = writes.add(&creator);
        let message_key = writes.add(&message);

        let variant = match (&file.file.recorded, replace) {
            (Some(recorded), true) => Variant::new_bare_variant(
                *file.storage.digest(),
                *recorded.variant.base_version(),
                None,
                *creator_key.digest(),
                *message_key.digest(),
                recorded.variant.base_version_num(),
            ),
            (Some(recorded), false) => {
                let base = recorded.version.new_variant(
                    *file.storage.digest(),
                    *creator_key.digest(),
                    *message_key.digest(),
                );

                match pending {
                    None => base,
                    Some(pending) => {
                        let joined = runtime
                            .block_on(index.read(Key::new(*pending.variant())))
                            .map_err(|error| WriteError::Index {
                                reason: error.reason(),
                            })?
                            .expect_variant()
                            .map_err(|error| WriteError::Internal {
                                reason: error.to_string(),
                            })?;

                        verify_variant_file(layout, merging, root, pending, &joined)?;

                        // Content that is exactly the variant's own is no merge but a replacement: the
                        // file now holds what was brought in, and what is recorded is that, on the chain
                        // the file was already on. Only content of its own is joined.
                        if *joined.storage_hash() == *file.storage.digest() {
                            base
                        } else {
                            base.new_merge_variant(*file.storage.digest(), &joined)
                        }
                    }
                }
            }
            (None, _) => {
                let root = Version::root();
                writes.add(&root);
                root.new_variant(
                    *file.storage.digest(),
                    *creator_key.digest(),
                    *message_key.digest(),
                )
            }
        };
        let version = variant.new_version();

        writes.add(&variant);
        let version_key = writes.add(&version);

        // What the version goes on to prefer, whatever this write did: the preference is what the next
        // write is cut by, so it is recorded from what was settled rather than from what the store did.
        // A file nothing was settled for keeps saying nothing, and the next write chooses again.
        let data = MutableData::new(
            Some(creator_name.to_owned()),
            *version_key.digest(),
            String::new(),
        )
        .with_preference(file.file.policy.map(str::to_owned));

        // A place of a tree is recorded by the tree's staging area rather than by the Layout. The
        // version the run made is readable only once the caller publishes the index, so the record
        // is handed over here and written when it is.
        if file.file.entry.is_some() {
            info!(target: "rola::track", "Recorded `{}`.", file.file.path.as_str());

            return Ok(Some(data));
        }

        // A moved file is brought to where it is now: the move is the last thing done, so that a failure
        // before it, writing the version the change is, leaves the Layout as it was. The variant file
        // waiting for it, if there is one, moves with it.
        if let Some(from) = &file.file.moved_from {
            batch
                .move_path(from, &file.file.path)
                .map_err(|error| Stop::Refused(layout_refusal(error)))?;

            merging
                .follow(root, file.file.id, from, &file.file.path)
                .map_err(|error| WriteError::Internal {
                    reason: error.to_string(),
                })?;
        }

        if file.file.data.is_some() {
            batch
                .update_entry(file.file.id, data)
                .map_err(|error| Stop::Refused(layout_refusal(error)))?;

            info!(target: "rola::track", "Recorded `{}`.", file.file.path.as_str());

            return Ok(None);
        }

        batch
            .create_file(file.file.id, data, &file.file.path)
            .map_err(|error| Stop::Refused(layout_refusal(error)))?;

        info!(target: "rola::track", "Recorded `{}`.", file.file.path.as_str());

        Ok(None)
    }

    /// Writes the places of trees the run recorded into the staging areas that hold them.
    ///
    /// Each version is in the index by now, which is what lets a place held inside a position the
    /// tree pins become a version of that pinned tree. A place the tree holds itself is replaced
    /// where it is, or added where the path held no position before.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Tree`] when a structure, a node or the staging area cannot be read or
    /// written, [`WriteError::Storage`] or [`WriteError::Index`] when a version on the way cannot be
    /// made, and [`WriteError::Precondition`] when a place is not one the tree holds.
    fn write_places(
        carry: &Carry<'_>,
        runtime: &tokio::runtime::Runtime,
        creator: &str,
        placed: &[(EntryPlace, Uuid, MutableData, String)],
    ) -> Result<(), Stop> {
        if placed.is_empty() {
            return Ok(());
        }

        let scope = Scope {
            workspace: carry.workspace,
            layout: carry.layout,
            index: carry.index,
            store: carry.store,
            runtime,
        };

        for (place, id, data, message) in placed {
            entry::write_position(
                &scope,
                &place.tree,
                &place.path,
                *id,
                data,
                creator,
                message,
            )
            .map_err(Stop::Failed)?;
        }

        Ok(())
    }

    /// Reads the variant file waiting for a file, refusing when it no longer holds the variant's content.
    ///
    /// What a recording says is that this variant was joined; a file that no longer holds what the
    /// variant names would record a merge of something else, which is worse than recording nothing.
    fn verify_variant_file(
        layout: &Layout,
        merging: &Merging,
        root: &Path,
        pending: &Pending,
        joined: &Variant,
    ) -> Result<(), Stop> {
        let Some(path) = merging.variant_path(layout, pending) else {
            return Ok(());
        };
        let disk = root.join(path.to_path_buf());

        // A variant file that is already gone is one the merge can still be recorded from: what was
        // brought in is what the version names, and the file was only how it was shown.
        if !disk.is_file() {
            return Ok(());
        }

        let entry = entry_of(&disk).map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;
        if entry.digest() != *joined.storage_hash() {
            return Err(Refusal::MergeChanged {
                path: path.as_str().to_owned(),
            }
            .into());
        }

        Ok(())
    }

    /// What each changing file's version being replaced says, read from the index.
    ///
    /// It is read only for a run that amends without writing new words, since that is the only run the
    /// words are read for.
    fn replaced_messages(
        index: &VCSIndex,
        runtime: &tokio::runtime::Runtime,
        files: &[Changed],
        cancellation: &Cancellation,
    ) -> Result<Vec<String>, Stop> {
        let mut messages = Vec::with_capacity(files.len());

        for file in files {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            // `enumerate` refuses a file the Layout records nothing for when `--replace` was asked for,
            // so every changing file here has a version whose words can be read.
            let Some(recorded) = file.recorded.as_ref() else {
                return Err(WriteError::Internal {
                    reason: "a replaced file has no recorded version".to_owned(),
                }
                .into());
            };

            let message = runtime
                .block_on(index.read(Key::new(*recorded.variant.message())))
                .map_err(|error| WriteError::Index {
                    reason: error.reason(),
                })?
                .expect_message()
                .map_err(|error| WriteError::Internal {
                    reason: error.to_string(),
                })?;

            messages.push(message.read_to_string().to_owned());
        }

        Ok(messages)
    }

    /// The `Version` stored under `hash`, with the variant it points at and the content key that names.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Index`] when the index cannot be read, and [`WriteError::Internal`] when what
    /// it holds under the version is not a version or a variant.
    fn read_recorded(
        index: &VCSIndex,
        runtime: &tokio::runtime::Runtime,
        hash: [u8; 32],
    ) -> Result<Recorded, Stop> {
        let version = runtime
            .block_on(index.read(Key::new(hash)))
            .map_err(|error| WriteError::Index {
                reason: error.reason(),
            })?
            .expect_version()
            .map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;

        let variant = runtime
            .block_on(index.read(Key::new(*version.variant())))
            .map_err(|error| WriteError::Index {
                reason: error.reason(),
            })?
            .expect_variant()
            .map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;

        Ok(Recorded {
            version,
            storage: *variant.storage_hash(),
            variant,
        })
    }

    /// The trees the run named, directly or under a directory it named.
    ///
    /// A tree named as a path is that tree. A path inside one is not: what it names is a place of
    /// that tree's work, recorded as a position of it rather than as the tree. A directory brings
    /// every tree the Layout records under it, and every directory holding a tree mark that the
    /// workspace reading finds under it; what is under a tree is that tree's own work, so a nested
    /// tree is recorded by naming it or its tree.
    fn trees_named(
        named: &[String],
        workspace: &Workspace,
        layout: &Layout,
        cwd: &Path,
        cancellation: &Cancellation,
    ) -> Result<Vec<TreeChange>, Stop> {
        let root = workspace.get_root();
        let mut trees: BTreeMap<PathBuf, (usize, Tree)> = BTreeMap::new();

        for (at, given) in named.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err(WriteError::Cancelled.into());
            }

            let resolved = resolve(cwd, given);

            if let Ok(tree) = Tree::locate(root, &resolved)
                && normalize(tree.root()) == normalize(&resolved)
            {
                trees
                    .entry(tree.root().to_path_buf())
                    .or_insert_with(|| (at, tree));
                continue;
            }

            if !resolved.is_dir() {
                continue;
            }

            let scope = resolved
                .strip_prefix(root)
                .ok()
                .and_then(|relative| LayoutPath::from_relative(relative).ok());

            for (id, data) in layout.entries() {
                if data.kind() != EntryKind::Tree {
                    continue;
                }
                let Some(path) = layout.path_of(id) else {
                    continue;
                };
                if !under_scope(scope.as_ref(), &path) {
                    continue;
                }

                let disk = root.join(path.to_path_buf());
                if let Ok(tree) = Tree::open(root, &disk) {
                    trees
                        .entry(tree.root().to_path_buf())
                        .or_insert_with(|| (at, tree));
                }
            }

            for found in walk(&resolved).0 {
                if found.kind != EntryKind::Tree {
                    continue;
                }
                if let Ok(tree) = Tree::open(root, &found.disk) {
                    trees
                        .entry(tree.root().to_path_buf())
                        .or_insert_with(|| (at, tree));
                }
            }
        }

        Ok(trees
            .into_values()
            .map(|(named_at, tree)| TreeChange { named_at, tree })
            .collect())
    }

    /// Whether `path` is `scope` itself or under it; no scope is the whole of the work.
    fn under_scope(scope: Option<&LayoutPath>, path: &LayoutPath) -> bool {
        let Some(scope) = scope else {
            return true;
        };

        path == scope
            || path
                .as_str()
                .strip_prefix(scope.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// The message subjects of a run, in the order the run named its paths.
    ///
    /// A tree is one subject, the way a file is: the run names it in the same list, and the editor asks
    /// about it in the same sections. Which name brought each file in is carried from `prepare`, so a
    /// tree named between two files is asked about between them.
    fn subjects_for(changing: &[Changed], trees: &[TreeChange], names: usize) -> Vec<Subject> {
        let mut subjects = Vec::with_capacity(changing.len() + trees.len());

        for at in 0..names {
            for file in changing {
                if file.named_at == at {
                    subjects.push(Subject {
                        tree: false,
                        key: file.id.to_string(),
                        path: file.path.as_str().to_owned(),
                        digest: file.digest.clone(),
                    });
                }
            }

            for tree in trees {
                if tree.named_at == at {
                    let path = tree.tree.layout_path();
                    subjects.push(Subject {
                        tree: true,
                        key: path.as_ref().map_or_else(
                            |_| "tree".to_owned(),
                            |path| format!("tree:{}", path.as_str()),
                        ),
                        path: path.map_or_else(|_| ".".to_owned(), |path| path.as_str().to_owned()),
                        digest: String::new(),
                    });
                }
            }
        }

        subjects
    }

    /// Whether the tree has anything a commit would record.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Tree`] when the tree's record, staging area or conflicts cannot be read.
    fn tree_needs_commit(
        tree: &Tree,
        layout: &Layout,
        index: &VCSIndex,
        store: &StorageSet,
        runtime: &tokio::runtime::Runtime,
    ) -> Result<bool, Stop> {
        let recorded = runtime
            .block_on(tree.recorded(layout, index, store))
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;

        // A tree the Layout records nothing for is one whose first version is its work as it stands.
        if recorded.is_none() {
            return Ok(true);
        }

        let staging = tree.staging();
        let staged = staging.structure().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let description = staging.description().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let conflicts = staging.conflicts().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

        Ok(staged.is_some() || description.is_some() || !conflicts.is_empty())
    }

    /// Reads the work a tree holds against `pinned`, answering the structure it makes and the
    /// digest cache the reading left.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Tree`] when the rules or the work cannot be read.
    fn scan_tree(
        store: &StorageSet,
        runtime: &tokio::runtime::Runtime,
        tree: &Tree,
        pinned: &rorolala_tree::TreeStructure,
        rules: &IgnoreRuleSet,
        include_ignored: bool,
    ) -> Result<rorolala_tree::Scanned, Stop> {
        let rules = rorolala_tree::TreeRules::workspace(tree.root(), rules.clone());
        let positions = runtime.block_on(rorolala_tree::pinned_positions(store, pinned));
        let scanned = tree
            .scan_positions(&positions, &rules, include_ignored)
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;

        Ok(scanned)
    }

    /// Records one tree's staged structure as a version, and makes the Layout name it.
    ///
    /// It answers the tree's path and whether the version is the first one.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Tree`] when the tree, its staging area, its store or its baseline cannot be
    /// read or written, [`Refusal::TreeConflict`] when it has a conflict that was never settled, and
    /// [`WriteError::Index`] or a Layout refusal when the version cannot be written.
    // The commit is one sequence of writes that has to stay in its order: reading what is staged, taking
    // the content into the work's store, making the objects, naming the version in the Layout, and only
    // then letting the staging area go.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "a tree's commit needs everything the tree is read and written through beside its words, in one order that cannot be cut"
    )]
    pub(super) fn commit_tree(
        layout: &Layout,
        index: &VCSIndex,
        store: &StorageSet,
        runtime: &tokio::runtime::Runtime,
        creator_name: &str,
        tree: &Tree,
        text: &str,
        rules: &IgnoreRuleSet,
        include_ignored: bool,
    ) -> Result<(String, bool), Stop> {
        let path = tree.layout_path().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let shown = shown(tree)?;

        // The id the tree keeps locally is the Layout entry's, so a reading that finds the entry lost and
        // a directory holding a tree mark elsewhere can tell they are one tree moved. An entry the Layout
        // already names has one to write before anything else, including a run that finds nothing to
        // record.
        let entry_id = layout.id_of(&path);
        if let Some(id) = entry_id
            && let Err(error) = tree.write_local_id(id)
        {
            return Err(WriteError::Tree {
                reason: error.to_string(),
            }
            .into());
        }

        // A local name for the root tree follows the entry's version, and only the Workspace's own
        // Layout has names to follow: a Vault's read-only copy is not written to here.
        let align_refs = |id: Option<Uuid>, version: Blake3Hash| -> Result<(), WriteError> {
            if !path.is_root() {
                return Ok(());
            }
            let Some(id) = id else {
                return Ok(());
            };
            let workspace_root = tree.workspace_root();
            let own =
                normalize(layout.dir()) == normalize(&workspace_root.join(WORKSPACE_LAYOUT_DIR));
            if !own {
                return Ok(());
            }

            tree_refs::update_cached_version(workspace_root, id, version).map_err(|error| {
                WriteError::Tree {
                    reason: error.to_string(),
                }
            })?;

            Ok(())
        };

        let recorded = runtime
            .block_on(tree.recorded(layout, index, store))
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;

        let staging = Staging::new(tree.root());
        let staged = staging.structure().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let description = staging.description().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let conflicts = staging.conflicts().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

        if !conflicts.is_empty() {
            return Err(Refusal::TreeConflict { path: shown }.into());
        }

        // A tree with nothing staged and a version already keeps that version when it asks for no
        // description: nothing reads the work, so the walk waits until it is needed.
        if staged.is_none()
            && let Some(recorded) = &recorded
            && description.is_none()
        {
            staging.clear().map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
            align_refs(entry_id, recorded.version)?;

            return Ok((shown, false));
        }

        // What the version holds: what was staged, or the tree as it stands when this is its first
        // version. Only a first record reads the work for its structure; a staged structure already
        // holds what the version records.
        let mut first_cache: Option<Cache> = None;
        let structure = match &staged {
            Some(staged) => staged.clone(),
            None => {
                if let Some(recorded) = &recorded {
                    recorded.structure.clone()
                } else {
                    let scanned = scan_tree(
                        store,
                        runtime,
                        tree,
                        &rorolala_tree::TreeStructure::empty(),
                        rules,
                        include_ignored,
                    )?;
                    first_cache = Some(scanned.cache);
                    scanned.structure
                }
            }
        };

        let description_key = match description {
            Some(text) => Some(
                runtime
                    .block_on(store.write_object(text.as_bytes(), rorolala_storage::Codec::Raw))
                    .map_err(|error| WriteError::Tree {
                        reason: error.to_string(),
                    })?,
            ),
            None => None,
        };
        let structure = structure.with_description(description_key);

        if let Some(recorded) = &recorded
            && recorded.structure == structure
        {
            staging.clear().map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
            align_refs(entry_id, recorded.version)?;

            return Ok((shown, false));
        }

        // What the baseline keeps of the work: the scan cache the staging run left, or the scan just
        // made for a first record. A staged tree whose scan cache is gone is read once more, and a
        // tree recorded before and only given a description is read as the old commit read it.
        let baseline_entries = if let Some(cache) = first_cache {
            cache
        } else {
            let cached = staging
                .read_scan_cache()
                .map_err(|error| WriteError::Tree {
                    reason: error.to_string(),
                })?;
            match (&staged, cached) {
                (Some(_), Some(cache)) => cache,
                (Some(staged), None) => {
                    scan_tree(store, runtime, tree, staged, rules, include_ignored)?.cache
                }
                (None, _) => match &recorded {
                    Some(recorded) => {
                        scan_tree(
                            store,
                            runtime,
                            tree,
                            &recorded.structure,
                            rules,
                            include_ignored,
                        )?
                        .cache
                    }
                    None => Cache::empty(),
                },
            }
        };

        // The staging store's content is the work's now: it is carried into the Workspace's store before
        // anything names it, so a failure leaves content nothing refers to rather than a version whose
        // content is not here.
        if let Some(staged_content) = staging.store() {
            let keys = runtime
                .block_on(staged_content.list_exist_keys())
                .map_err(|error| WriteError::Tree {
                    reason: error.to_string(),
                })?;
            runtime
                .block_on(store.write_target().publish_from(&staged_content, &keys))
                .map_err(|error| WriteError::Tree {
                    reason: error.to_string(),
                })?;
        }

        // The tree is written as the nodes it is made of, children first and the root last: the
        // version names the root's key, and a reader reaches a name by the nodes on the way to it.
        let nodes = TreeNodes::from_structure(&structure).map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        let encoded = nodes.encoded();
        runtime
            .block_on(store.write_trees(&encoded))
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
        let structure_key = nodes.root();

        let creator =
            Creator::try_from(creator_name.to_owned()).map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;
        let message = Message::try_from(text.to_owned()).map_err(|error| WriteError::Internal {
            reason: error.to_string(),
        })?;

        let mut writes = index.batch();
        let creator_key = writes.add(&creator);
        let message_key = writes.add(&message);

        let variant = if let Some(recorded) = &recorded {
            let version = runtime
                .block_on(index.read(Key::new(recorded.version)))
                .map_err(|error| WriteError::Index {
                    reason: error.reason(),
                })?
                .expect_version()
                .map_err(|error| WriteError::Internal {
                    reason: error.to_string(),
                })?;

            version.new_variant(
                *structure_key.digest(),
                *creator_key.digest(),
                *message_key.digest(),
            )
        } else {
            let root = Version::root();
            writes.add(&root);
            root.new_variant(
                *structure_key.digest(),
                *creator_key.digest(),
                *message_key.digest(),
            )
        };
        let version = variant.new_version();
        writes.add(&variant);
        let version_key = writes.add(&version);

        runtime
            .block_on(writes.publish())
            .map_err(|error| WriteError::Internal {
                reason: error.to_string(),
            })?;

        let data = MutableData::new(
            Some(creator_name.to_owned()),
            *version_key.digest(),
            String::new(),
        )
        .with_kind(EntryKind::Tree);

        let mut batch = layout.batch();
        let write_id = entry_id.unwrap_or_else(Uuid::new_v4);
        if let Some(id) = layout.id_of(&path) {
            batch
                .update_entry(id, data)
                .map_err(|error| Stop::Refused(layout_refusal(error)))?;
        } else {
            batch
                .create_file(write_id, data, &path)
                .map_err(|error| Stop::Refused(layout_refusal(error)))?;
        }
        batch
            .commit()
            .map_err(|error| Stop::Refused(layout_refusal(error)))?;

        info!(target: "rola::track", "Recorded `{shown}`.");

        let baseline = tree.baseline();
        baseline
            .write_with_entries(&structure, version_key.digest(), &baseline_entries)
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;
        tree.write_local_id(write_id)
            .map_err(|error| WriteError::Tree {
                reason: error.to_string(),
            })?;

        staging.clear().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;
        align_refs(Some(write_id), *version_key.digest())?;

        Ok((shown, recorded.is_none()))
    }

    /// The name a tree is shown by: its Layout path, with the Workspace root shown as `.`.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Tree`] when the tree's path cannot be worked out.
    fn shown(tree: &Tree) -> Result<String, Stop> {
        let path = tree.layout_path().map_err(|error| WriteError::Tree {
            reason: error.to_string(),
        })?;

        Ok(if path.is_root() {
            ".".to_owned()
        } else {
            path.as_str().to_owned()
        })
    }

    /// The refusal a Layout that would not take a change is answered with.
    fn layout_refusal(error: rorolala_layout::LayoutError) -> Refusal {
        match error {
            rorolala_layout::LayoutError::AlreadyExists => Refusal::LayoutExists,
            rorolala_layout::LayoutError::NotFound => Refusal::LayoutMissing,
            other => Refusal::LayoutFailed {
                cause: other.to_string(),
            },
        }
    }

    /// Reads every name the run gave, settles what each file is to be written with, and says what
    /// changed, without writing anything.
    ///
    /// The plan is what the editor is opened on: every gate is read, every candidate is hashed, and
    /// the trees that have work to record are found before a message is asked for, so the subjects a
    /// caller sees are the ones an apply will write. A plan whose [`Plan::refused`] is set has read
    /// everything it could but will write nothing, which is how a name that cannot be recorded leaves
    /// the Workspace as it found it.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Cancelled`] when `cancellation` was set before or between the files, and
    /// [`WriteError::Storage`], [`WriteError::Index`] or [`WriteError::Layout`] when a reading fails.
    pub fn plan(
        carry: &Carry<'_>,
        cwd: &Path,
        names: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Plan, WriteError> {
        plan_run(carry, cwd, names, options, progress, cancellation)
    }

    /// Writes what a plan named, once the caller has said what each subject did.
    ///
    /// The messages come in the order [`Plan::subjects`] names them, one per subject, so a file's own
    /// words are the subject's and a tree's are the tree's. The content of every changed file goes
    /// into the store first, then the index is made to hold the versions and the Layout is made to
    /// name them, and the trees are recorded last, since a tree is one unit of work of its own.
    ///
    /// # Errors
    ///
    /// Returns [`WriteError::Cancelled`] when `cancellation` was set before or between the files, and
    /// [`WriteError::Storage`], [`WriteError::Index`], [`WriteError::Layout`] or [`WriteError::Tree`]
    /// when a write fails. A refusal that the plan could not see, such as a variant file that changed
    /// between the plan and the apply, is answered in [`Outcome::refused`] instead.
    pub fn apply(
        carry: &Carry<'_>,
        plan: Plan,
        messages: &[String],
        options: Options,
        progress: &Progress,
        cancellation: &Cancellation,
    ) -> Result<Outcome, WriteError> {
        apply_run(carry, plan, messages, options, progress, cancellation)
    }

    /// A batch recording asked for as one value, so a command line and a C caller fill the same
    /// request.
    ///
    /// [`Common`] comes flattened, so the workspace, the account, the Vault, the offline flag, the
    /// force flag, the concurrency and the labels are the fields every write request carries. A
    /// relative name in `files` is read from the Workspace root, never from the process directory:
    /// a C caller has no directory the run was made in, and the Workspace it named is the only
    /// place its paths can mean anything.
    #[derive(Debug, Deserialize)]
    pub struct TrackRequest {
        /// The fields every write request carries.
        #[serde(flatten)]
        common: Common,
        /// The names to record, as the run wrote them.
        files: Vec<String>,
        /// Whether each file's version is replaced rather than added after it.
        #[serde(default)]
        replace: bool,
        /// The cut every file this run writes is to be made with, by its registered name.
        #[serde(default)]
        policy: Option<String>,
        /// Whether a file the ignore rules govern may be named anyway.
        #[serde(default)]
        include_ignored: bool,
    }

    /// One subject a plan asked a message for, as an apply reads it back.
    #[derive(Debug, Clone)]
    pub struct GivenSubject {
        /// The path the plan named.
        pub path: String,
        /// The digest the plan read, which the content has to still have.
        pub digest: String,
    }

    /// A batch recording a C caller asks for.
    ///
    /// # FFI
    ///
    /// A `RolaWriteTrackRequest` the caller fills. Every `const char *` is borrowed for the call
    /// and released by the caller, so nothing here is freed when the call returns. `files` is a
    /// `RolaStrSpan` of the names to record, each read from the Workspace root, and an empty
    /// `policy` leaves the cut to the store.
    #[lazyffi(export = RolaWriteTrackRequest, input)]
    #[derive(Debug, Clone)]
    pub struct TrackInput {
        /// The fields every write request carries.
        pub common: WriteCommon,
        /// The names to record.
        pub files: StrSpan,
        /// Whether each file's version is replaced rather than added after it.
        pub replace: bool,
        /// The cut every file this run writes is made with, empty for the store's own choice.
        pub policy: String,
        /// Whether a file the ignore rules govern may be named anyway.
        pub include_ignored: bool,
    }

    impl From<TrackInput> for TrackRequest {
        fn from(input: TrackInput) -> Self {
            Self {
                common: input.common.into(),
                files: input.files.into_vec(),
                replace: input.replace,
                policy: (!input.policy.is_empty()).then_some(input.policy),
                include_ignored: input.include_ignored,
            }
        }
    }

    /// One subject a plan promised to record, as a C caller hands it back.
    ///
    /// # FFI
    ///
    /// A `RolaWriteTrackAgreed` the caller fills from what a plan answered. Both strings are
    /// borrowed for the call and released by the caller.
    #[lazyffi(export = RolaWriteTrackAgreed, input)]
    #[derive(Debug, Clone)]
    pub struct TrackAgreed {
        /// The path the plan named.
        pub path: String,
        /// The digest the plan read, which the content has to still have.
        pub digest: String,
    }

    impl From<TrackAgreed> for GivenSubject {
        fn from(input: TrackAgreed) -> Self {
            Self {
                path: input.path,
                digest: input.digest,
            }
        }
    }

    /// The words one subject's version carries, as a C caller hands them back.
    ///
    /// # FFI
    ///
    /// A `RolaWriteTrackMessage` the caller fills. Both strings are borrowed for the call and
    /// released by the caller.
    #[lazyffi(export = RolaWriteTrackMessage, input)]
    #[derive(Debug, Clone)]
    pub struct TrackMessage {
        /// The path the plan named the subject by.
        pub path: String,
        /// The words the subject's version carries.
        pub text: String,
    }

    /// Whether a plan made now names the subjects a plan was handed, in the same order and with
    /// the same content.
    ///
    /// The order is compared: the messages reach the apply in the plan's subject order, so a
    /// reordered plan is a different pairing of words and content even when the set is the same.
    fn same_subjects(subjects: &[Subject], given: &[GivenSubject]) -> bool {
        subjects.len() == given.len()
            && subjects
                .iter()
                .zip(given)
                .all(|(now, then)| now.path == then.path && now.digest == then.digest)
    }

    /// What a request resolved to, and the words the run draws itself with.
    struct Prepared {
        /// The Workspace being worked in.
        workspace: Workspace,
        /// The Layout being worked in.
        layout: Layout,
        /// The stores a file's content is written to.
        store: StorageSet,
        /// The index the versions are written to.
        index: VCSIndex,
        /// The ignore rules the tree is read with.
        rules: IgnoreRuleSet,
        /// The account the versions are made as.
        creator: String,
        /// The directory a relative name is read against, which is the Workspace root.
        cwd: PathBuf,
        /// What the recording may do beside recording what changed.
        options: Options,
        /// The words the run is drawn with.
        messages: Messages,
    }

    impl Prepared {
        /// The parts a plan or an apply works through.
        fn carry(&self) -> Carry<'_> {
            Carry {
                workspace: &self.workspace,
                layout: &self.layout,
                store: &self.store,
                index: &self.index,
                creator: &self.creator,
                rules: &self.rules,
                messages: &self.messages,
            }
        }
    }

    impl TrackRequest {
        /// Reads what the request would record, and writes nothing.
        ///
        /// The reading is the one a command makes before it asks for a message, so the subjects it
        /// names are the ones an apply records. A name is read against the Workspace root, and each
        /// subject comes back with the digest of the content it was read from.
        ///
        /// # Errors
        ///
        /// Returns [`WriteError::NoWorkspace`], [`WriteError::NoLayout`], [`WriteError::NoAccount`],
        /// [`WriteError::NoStore`] or [`WriteError::NoIndex`] when the request does not resolve,
        /// [`WriteError::Layout`] when the Layout cannot be read, [`WriteError::Precondition`] when
        /// `policy` names no cut this build carries, [`WriteError::Cancelled`] when `cancellation`
        /// was set, and [`WriteError::Storage`], [`WriteError::Index`], [`WriteError::Tree`] or
        /// [`WriteError::Internal`] when the reading fails. A decision the run makes rather than a
        /// failure is the report's `refused`.
        pub fn request_plan(
            &self,
            progress: &Progress,
            cancellation: &Cancellation,
        ) -> Result<WriteTrackPlan, WriteError> {
            let prepared = self.prepare()?;
            let planned = plan(
                &prepared.carry(),
                &prepared.cwd,
                &self.files,
                prepared.options,
                progress,
                cancellation,
            )?;

            Ok(WriteTrackPlan::of(
                planned.subjects(),
                planned.unchanged(),
                planned.prefill(),
                planned.refused(),
            ))
        }

        /// Records what a plan named, once the caller has said what each subject did.
        ///
        /// The plan is read again first, because the Workspace may have changed since it was made:
        /// a subject that was added, removed, reordered or given other content is refused rather
        /// than recorded. `messages` maps each subject's path to the words its version carries, and
        /// a subject with no message is refused.
        ///
        /// # Errors
        ///
        /// Returns what [`request_plan`](Self::request_plan) returns, [`WriteError::Precondition`]
        /// when the plan no longer matches the work or a subject has no message, and
        /// [`WriteError::Storage`], [`WriteError::Index`], [`WriteError::Layout`],
        /// [`WriteError::Tree`] or [`WriteError::Internal`] when a write fails.
        pub fn request_apply(
            &self,
            given: &[GivenSubject],
            messages: &BTreeMap<String, String>,
            progress: &Progress,
            cancellation: &Cancellation,
        ) -> Result<WriteTrackApply, WriteError> {
            let prepared = self.prepare()?;
            let carry = prepared.carry();
            let planned = plan(
                &carry,
                &prepared.cwd,
                &self.files,
                prepared.options,
                progress,
                cancellation,
            )?;

            if !same_subjects(planned.subjects(), given) {
                return Err(WriteError::Precondition {
                    what: "the plan".to_owned(),
                    reason: "it no longer matches the work".to_owned(),
                });
            }

            let mut texts = Vec::with_capacity(given.len());
            for subject in given {
                let Some(text) = messages.get(&subject.path) else {
                    return Err(WriteError::Precondition {
                        what: format!("the message for `{}`", subject.path),
                        reason: "the messages name no words for it".to_owned(),
                    });
                };
                texts.push(text.clone());
            }

            let outcome = apply(
                &carry,
                planned,
                &texts,
                prepared.options,
                progress,
                cancellation,
            )?;

            Ok(WriteTrackApply::of(&outcome))
        }

        /// Resolves every part a recording works through, in the order a command reads them.
        ///
        /// `cwd` is the normalized Workspace root, so a relative name never resolves against the
        /// process directory: a request has no directory of its own the way a command has one, and
        /// the Workspace it named is the only place its paths can mean anything.
        ///
        /// # Errors
        ///
        /// Returns [`WriteError::NoWorkspace`], [`WriteError::NoLayout`], [`WriteError::NoAccount`],
        /// [`WriteError::NoStore`] or [`WriteError::NoIndex`] when a part is missing,
        /// [`WriteError::Layout`] when the Layout cannot be read, and [`WriteError::Precondition`]
        /// when `policy` names no cut this build carries.
        fn prepare(&self) -> Result<Prepared, WriteError> {
            let workspace = self.common.workspace()?;
            let layout = self.common.layout(&workspace)?;
            let account = self.common.account(&workspace)?;
            let store = self.common.store(&workspace)?;
            let index = self.common.index(&workspace)?;
            let cwd = normalize(workspace.get_root());
            let rules = request_rules(&workspace, self.include_ignored);
            let policy = self
                .policy
                .as_deref()
                .map(|name| {
                    rorolala_storage::policy(name)
                        .map(|found| found.name)
                        .ok_or_else(|| WriteError::Precondition {
                            what: format!("chunking policy `{name}`"),
                            reason: "this build carries no such policy".to_owned(),
                        })
                })
                .transpose()?;

            Ok(Prepared {
                workspace,
                layout,
                store,
                index,
                rules,
                creator: account.name(),
                cwd,
                options: Options {
                    force: self.common.force,
                    replace: self.replace,
                    include_ignored: self.include_ignored,
                    keep_words: self.replace,
                    policy,
                },
                messages: Messages::default(),
            })
        }
    }

    /// The rules a request selects with, the empty set when it includes what they govern.
    ///
    /// The command warns when a rules file cannot be read; the library has no words of its own, and
    /// a request that includes the ignored is saying the rules do not select at all, so both end as
    /// the empty set.
    fn request_rules(workspace: &Workspace, include_ignored: bool) -> IgnoreRuleSet {
        if include_ignored {
            return IgnoreRuleSet::empty();
        }

        IgnoreRuleSet::load(
            &workspace.get_root().join(WORKSPACE_IGNORE_RULES_DIR),
            workspace.get_root(),
        )
        .unwrap_or_else(|_| IgnoreRuleSet::empty())
    }
}

/// Whether one tree position is another account's to record.
///
/// A `Uuid` the Vault's copy names follows the copy's answer: only this account's own claim passes,
/// and an absent owner blocks it as much as another account. A `Uuid` the copy does not name has no
/// upstream answer yet, so its record's owner cache decides and only another account blocks it.
fn position_blocked(
    copy: Option<&Layout>,
    id: Uuid,
    record_owner: Option<&str>,
    creator: &str,
) -> bool {
    if let Some(data) = copy.and_then(|copy| copy.entry(id)) {
        return data.owner() != Some(creator);
    }

    matches!(record_owner, Some(owner) if owner != creator)
}

/// The trees among `entries` that the Vault's copy says another account holds.
///
/// A tree is one Layout entry, so naming a file inside it is naming the tree: checking the tree's
/// own id and owner covers `track <tree>`, `track <tree>/<file>` and `track <directory>` alike. A
/// copy that is not here, and an entry it does not name, are not the Vault's to refuse.
fn trees_held_elsewhere(
    entries: &[(LayoutPath, Uuid)],
    copy: Option<&Layout>,
    me: &str,
) -> Vec<String> {
    let Some(copy) = copy else {
        return Vec::new();
    };

    entries
        .iter()
        .filter(|(_, id)| {
            copy.entry(*id)
                .and_then(|data| data.owner().map(|owner| owner != me))
                .unwrap_or(false)
        })
        .map(|(path, _)| path.as_str().to_owned())
        .collect()
}

/// The parts a tracked file is written through.
struct Place<'a> {
    layout: &'a Layout,
    store: &'a StorageSet,
    index: &'a VCSIndex,
}

/// Records one file's content as a version and binds it in a Layout.
fn record(
    place: &Place<'_>,
    resolved: &Path,
    relative: &str,
    path: &str,
    creator: &str,
    message: &str,
    options: TrackOptions,
) -> Result<TrackedFile, WriteError> {
    let layout = place.layout;
    let layout_path = LayoutPath::from_relative(Path::new(relative)).map_err(|error| {
        WriteError::InvalidPath {
            path: path.to_owned(),
            reason: error.to_string(),
        }
    })?;
    let existing = layout.id_of(&layout_path);
    let existing_owner = existing
        .and_then(|id| layout.entry(id))
        .and_then(|entry| entry.owner().map(str::to_owned));
    if let Some(id) = existing
        && layout
            .entry(id)
            .is_some_and(|entry| entry.kind() != EntryKind::File)
    {
        return Err(WriteError::InvalidPath {
            path: path.to_owned(),
            reason: "the path is not a file".to_owned(),
        });
    }

    let runtime = tokio::runtime::Runtime::new().map_err(|error| WriteError::Internal {
        reason: error.to_string(),
    })?;
    let (base, base_num) = match existing.and_then(|id| layout.entry(id)) {
        Some(entry) if entry.version() != [0; 32] => {
            let version = place
                .index
                .read_version(&Key::new(entry.version()).to_string())
                .map_err(|error| WriteError::Index {
                    reason: format!("{error:?}"),
                })?;
            let number = runtime
                .block_on(place.index.version_num(&version))
                .map_err(|error| WriteError::Index {
                    reason: format!("{error:?}"),
                })?;

            (entry.version(), number)
        }
        _ => ([0; 32], rorolala_vcs::ROOT_VERSION),
    };
    let stored = runtime.block_on(put_file(
        place.store,
        resolved,
        (!options.policy.is_empty()).then_some(options.policy.as_str()),
    ))?;

    let written = write_file_version(
        place.index,
        &stored.key,
        &base,
        base_num,
        None,
        creator,
        message,
    )?;
    let id = existing.unwrap_or_else(Uuid::new_v4);
    write_entry(
        layout,
        id,
        *written.version.digest(),
        options.owner.or(existing_owner),
        options.description,
        existing.is_some(),
    )?;
    if existing.is_none() {
        create_path(layout, &layout_path, id)?;
    }

    Ok(TrackedFile {
        id,
        storage: stored.key,
        variant: written.variant,
        version: written.version,
    })
}

/// Records the content of `path` as a version and binds it in the Layout.
///
/// `path` is relative to `cwd`, or absolute; it must be inside the Workspace and outside a tree.
/// `creator` and `message` become the version's creator and message. `options` names the chunking
/// policy, the owner and the entry's description; a `None` owner keeps the owner the entry already
/// has.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when the path is outside the Workspace or names a directory,
/// [`WriteError::NoStore`] or [`WriteError::NoIndex`] when the parts are missing, and
/// [`WriteError::Storage`], [`WriteError::Index`] or [`WriteError::Layout`] when a write fails.
pub fn track_file(
    workspace: &Workspace,
    cwd: &Path,
    path: &str,
    creator: &str,
    message: &str,
    options: TrackOptions,
) -> Result<TrackedFile, WriteError> {
    let layout = workspace.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
    let store = workspace.storage_set()?;
    let index = VCSIndex::locate(cwd).ok_or(WriteError::NoIndex)?;
    let root = normalize(workspace.get_root());
    let (resolved, relative) = locate_file(&root, cwd, path)?;
    let place = Place {
        layout: &layout,
        store: &store,
        index: &index,
    };
    let tracked = record(
        &place, &resolved, &relative, path, creator, message, options,
    )?;
    rebuild_tree_cache(workspace)?;

    Ok(tracked)
}

/// Records the content of `path` in a Vault and binds it in its Layout.
///
/// `path` is relative to `cwd`, or absolute; it must be inside the Vault and outside a tree.
/// `creator` and `message` become the version's creator and message. `options` names the chunking
/// policy, the owner and the entry's description; a `None` owner keeps the owner the entry already
/// has.
///
/// # Errors
///
/// Returns [`WriteError::InvalidPath`] when the path is outside the Vault or names a directory,
/// [`WriteError::NoStore`] or [`WriteError::NoIndex`] when the parts are missing, and
/// [`WriteError::Storage`], [`WriteError::Index`] or [`WriteError::Layout`] when a write fails.
pub fn track_vault_file(
    vault: &Vault,
    cwd: &Path,
    path: &str,
    creator: &str,
    message: &str,
    options: TrackOptions,
) -> Result<TrackedFile, WriteError> {
    let layout = vault.layout().map_err(|error| WriteError::Layout {
        reason: error.to_string(),
    })?;
    let store = vault.storage_set()?;
    let index = VCSIndex::locate(vault.get_root()).ok_or(WriteError::NoIndex)?;
    let root = normalize(vault.get_root());
    let (resolved, relative) = locate_file(&root, cwd, path)?;
    let place = Place {
        layout: &layout,
        store: &store,
        index: &index,
    };

    record(
        &place, &resolved, &relative, path, creator, message, options,
    )
}

/// The file `path` names, and its path inside the scope.
fn locate_file(root: &Path, cwd: &Path, path: &str) -> Result<(PathBuf, String), WriteError> {
    let resolved = if Path::new(path).is_absolute() {
        Path::new(path).to_path_buf()
    } else {
        cwd.join(path)
    };
    let resolved = normalize(&resolved);
    let relative = resolved
        .strip_prefix(root)
        .map_err(|_| WriteError::InvalidPath {
            path: path.to_owned(),
            reason: "the path is outside the Workspace".to_owned(),
        })?;
    if !resolved.is_file() {
        return Err(WriteError::InvalidPath {
            path: path.to_owned(),
            reason: "the path is not a file".to_owned(),
        });
    }
    let mut above = resolved.parent();
    while let Some(directory) = above {
        if !directory.starts_with(root) {
            break;
        }
        if directory.join(rorolala_tree::consts::MARK).is_dir() {
            return Err(WriteError::InvalidPath {
                path: path.to_owned(),
                reason: "the path is inside a tree".to_owned(),
            });
        }
        above = directory.parent();
    }

    let relative = relative
        .components()
        .map(|component| component.as_os_str().to_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
        .ok_or_else(|| WriteError::InvalidPath {
            path: path.to_owned(),
            reason: "the path cannot be written".to_owned(),
        })?;

    Ok((resolved, relative))
}

/// Records one file's content as a version in the Workspace a directory is in.
///
/// # FFI
///
/// A `RolaWriteTrackedFile *` the caller releases with `free_rola_write_tracked_file`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `policy` is empty for the
/// store's own choice, `owner` is empty when the entry has no owner, and `description` is the
/// entry's description.
///
/// # Errors
///
/// Returns [`WriteError::NoWorkspace`] when no Workspace holds `directory`, and the failures
/// [`track_file`] names.
#[lazyffi(export = rola_write_track_file)]
pub fn track_file_at(
    directory: &Path,
    path: &str,
    creator: &str,
    message: &str,
    policy: &str,
    owner: &str,
    description: &str,
) -> Result<WriteTrackedFile, WriteError> {
    let workspace = Workspace::locate(directory).ok_or(WriteError::NoWorkspace)?;
    let options = TrackOptions {
        policy: policy.to_owned(),
        owner: (!owner.is_empty()).then(|| owner.to_owned()),
        description: description.to_owned(),
    };
    let tracked = track_file(&workspace, directory, path, creator, message, options)?;

    Ok(WriteTrackedFile::of(&tracked))
}

/// Records one file's content as a version in the Vault a directory is in.
///
/// # FFI
///
/// A `RolaWriteTrackedFile *` the caller releases with `free_rola_write_tracked_file`, or a
/// `RolaWriteError *` the caller releases with `free_rola_write_error`. `policy` is empty for the
/// store's own choice, `owner` is empty when the entry has no owner, and `description` is the
/// entry's description.
///
/// # Errors
///
/// Returns [`WriteError::NoVault`] when no Vault holds `directory`, and the failures
/// [`track_vault_file`] names.
#[lazyffi(export = rola_write_track_vault_file)]
pub fn track_vault_file_at(
    directory: &Path,
    path: &str,
    creator: &str,
    message: &str,
    policy: &str,
    owner: &str,
    description: &str,
) -> Result<WriteTrackedFile, WriteError> {
    let vault = Vault::locate(directory).ok_or(WriteError::NoVault)?;
    let options = TrackOptions {
        policy: policy.to_owned(),
        owner: (!owner.is_empty()).then(|| owner.to_owned()),
        description: description.to_owned(),
    };
    let tracked = track_vault_file(&vault, directory, path, creator, message, options)?;

    Ok(WriteTrackedFile::of(&tracked))
}

/// Reads what a batch recording would record, without writing anything.
///
/// # FFI
///
/// `request` is a `RolaWriteTrackRequest` the caller fills and keeps; every `const char *` in it
/// is borrowed for the call and released by the caller. A relative name in `files` is read from
/// the Workspace root, not from the process directory. A `RolaWriteTrackPlan *` the caller
/// releases with `free_rola_write_track_plan` answers it: `_subject_count` and `_subject_at` name
/// the subjects, `_unchanged` and `_prefill_count` say how many files are already recorded and how
/// many words are prefilled, and `_refused` answers the refusal that stops the run, or null.
/// `progress` is the handle the caller polls with `rola_progress_next`, and `cancellation` is the
/// flag it sets with `rola_cancellation_cancel`.
///
/// # Errors
///
/// Returns a `RolaWriteError *` the caller releases with `free_rola_write_error`, with the tag
/// [`WriteError`]'s: every failure [`batch::TrackRequest::request_plan`] names when the reading
/// fails.
#[lazyffi(export = rola_write_track_plan)]
pub fn track_plan_at(
    request: &TrackInput,
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteTrackPlan, WriteError> {
    let request: batch::TrackRequest = request.clone().into();
    let watched = crate::write::progress::watching(progress);

    request.request_plan(&watched, cancellation)
}

/// Records what a plan named, once the caller has said what each subject did.
///
/// # FFI
///
/// `request` is the `RolaWriteTrackRequest` [`track_plan_at`] reads. `subjects` and
/// `subjects_len` are the caller's array of the subjects the plan promised to record, and
/// `messages` and `messages_len` are its array of the words each subject's version carries, by the
/// path the plan names it by. Both arrays are borrowed for the call. A `RolaWriteTrackApply *` the
/// caller releases with `free_rola_write_track_apply` answers it: `_item_count` and `_item_at` name
/// each subject recorded, with `_action` among `added`, `updated` and `replaced`, and
/// `_refused_count` and `_refused_at` name what stopped the run.
///
/// # Errors
///
/// Returns a `RolaWriteError *` the caller releases with `free_rola_write_error`, with the tag
/// [`WriteError`]'s: `Precondition` when the plan no longer matches the work or a subject has no
/// message, and every failure [`batch::TrackRequest::request_apply`] names when a write fails.
#[lazyffi(export = rola_write_track_apply)]
pub fn track_apply_at(
    request: &TrackInput,
    subjects: &[TrackAgreed],
    messages: &[TrackMessage],
    progress: &WriteProgress,
    cancellation: &Cancellation,
) -> Result<WriteTrackApply, WriteError> {
    let request: batch::TrackRequest = request.clone().into();
    let given = subjects
        .iter()
        .cloned()
        .map(batch::GivenSubject::from)
        .collect::<Vec<_>>();
    let words: BTreeMap<String, String> = messages
        .iter()
        .map(|message| (message.path.clone(), message.text.clone()))
        .collect();
    let watched = crate::write::progress::watching(progress);

    request.request_apply(&given, &words, &watched, cancellation)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
    use rorolala_storage::{Codec, Key, StorageSet};
    use rorolala_tree::{
        EntryRecord, EntryUpdate, FileMode, Staging, Tree, TreeEntry, TreeNodes, TreeReader,
        TreeStructure,
    };
    use rorolala_utils_constants::VAULT_LAYOUT_NAME;
    use rorolala_utils_location::Locate as _;
    use rorolala_utils_progress::Progress;
    use rorolala_vault::Vault;
    use rorolala_vcs::VCSIndex;
    use rorolala_workspace::{LayoutCopy, Workspace};
    use uuid::Uuid;

    use super::batch::{Carry, Messages, Options, Refusal, apply, commit_tree, plan};
    use super::{TrackOptions, track_file, track_vault_file, trees_held_elsewhere};

    /// Writes `structure` into the store as a tree version, answering the version, the key of its
    /// root node and the key of the description it names.
    fn hold_tree(
        index: &VCSIndex,
        store: &StorageSet,
        runtime: &tokio::runtime::Runtime,
        structure: &TreeStructure,
        text: &str,
    ) -> ([u8; 32], Key, Key) {
        let description = runtime
            .block_on(store.write_object(text.as_bytes(), Codec::Raw))
            .unwrap();
        let rooted = structure.clone().with_description(Some(description));
        let nodes = TreeNodes::from_structure(&rooted).unwrap();

        for (_, bytes) in nodes.encoded() {
            runtime.block_on(store.write_tree(&bytes)).unwrap();
        }

        let root = nodes.root();
        let written =
            crate::write::index::write_file_version(index, &root, &[0; 32], 0, None, "alice", text)
                .unwrap();

        (*written.version.digest(), root, description)
    }

    /// A Layout holding one tree entry at `path`, held by `owner`.
    fn tree_entry(dir: &std::path::Path, path: &str, owner: &str) -> Layout {
        let layout = Layout::open(dir).unwrap();
        let mut batch = layout.batch();
        let data = MutableData::new(Some(owner.to_owned()), [1; 32], String::new())
            .with_kind(EntryKind::Tree);
        batch
            .create_file(Uuid::from_u128(1), data, &LayoutPath::new(path).unwrap())
            .unwrap();
        batch.commit().unwrap();

        layout
    }

    /// A tree the Vault's copy says another account holds is named for the refusal.
    #[test]
    fn a_tree_another_account_holds_is_named() {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-track-tree-owner-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let copy = tree_entry(&dir, "charts", "alice");
        let path = LayoutPath::new("charts").unwrap();
        let held = [(path, Uuid::from_u128(1))];

        assert_eq!(
            trees_held_elsewhere(&held, Some(&copy), "bob"),
            vec!["charts".to_owned()]
        );
        assert_eq!(
            trees_held_elsewhere(&held, Some(&copy), "alice"),
            Vec::<String>::new()
        );
        assert_eq!(
            trees_held_elsewhere(&held, None, "bob"),
            Vec::<String>::new()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A Layout holding one entry at `path`, with `version` and `owner`, when one is named.
    fn lay_entry(
        layout: &Layout,
        id: u128,
        path: &str,
        version: [u8; 32],
        owner: Option<&str>,
        kind: EntryKind,
    ) {
        let mut batch = layout.batch();
        let data =
            MutableData::new(owner.map(str::to_owned), version, String::new()).with_kind(kind);
        batch
            .create_file(Uuid::from_u128(id), data, &LayoutPath::new(path).unwrap())
            .unwrap();
        batch.commit().unwrap();
    }

    /// Publishes `fill` as the fetched copy of `vault`'s Layout in `workspace`.
    fn publish_copy(workspace: &Workspace, vault: &str, fill: impl FnOnce(&Layout)) {
        let copy = LayoutCopy::of(workspace, vault, VAULT_LAYOUT_NAME);
        let stage = copy.stage();
        fs::create_dir_all(&stage).unwrap();
        let layout = Layout::open(&stage).unwrap();
        fill(&layout);
        copy.publish(&stage).unwrap();
    }

    /// A file position record of `id` at `version`, held by `owner` and projecting to `key`.
    fn position_record(id: u128, owner: Option<&str>, version: [u8; 32], key: Key) -> EntryRecord {
        EntryRecord::of(
            Uuid::from_u128(id),
            &MutableData::new(owner.map(str::to_owned), version, String::new()),
            key,
        )
        .unwrap()
    }

    /// A tree position the Vault's copy says another account holds is refused, and `--force` skips the
    /// check.
    #[test]
    fn a_tree_position_held_elsewhere_is_refused() {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-track-position-owner-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        workspace.set_layout_track("vault").unwrap();
        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();

        let tree_root = dir.join("t");
        fs::create_dir_all(&tree_root).unwrap();
        fs::write(tree_root.join("x.psd"), b"one").unwrap();
        let key = rorolala_storage::key_of_file(tree_root.join("x.psd")).unwrap();
        let written = crate::write::index::write_file_version(
            &index, &key, &[0; 32], 0, None, "alice", "first",
        )
        .unwrap();
        let version = *written.version.digest();
        let staged = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "x.psd",
                position_record(100, Some("alice"), version, key),
            )],
        )
        .unwrap();
        Staging::new(&tree_root).write_structure(&staged).unwrap();

        lay_entry(&layout, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
        publish_copy(&workspace, "vault", |copy| {
            lay_entry(copy, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
            lay_entry(
                copy,
                100,
                "elsewhere.psd",
                version,
                Some("other"),
                EntryKind::File,
            );
        });

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();

        let planned = plan(
            &carry,
            &dir,
            &["t/x.psd".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();
        let refused = planned
            .refused()
            // UNWRAP: the gate refuses the held position, so the plan carries a refusal.
            .expect("a held tree position is refused");
        match refused {
            Refusal::Unowned { paths } => {
                assert_eq!(paths.as_slice(), ["t/x.psd".to_owned()]);
            }
            other => panic!("unexpected refusal: {other:?}"),
        }

        let forced = plan(
            &carry,
            &dir,
            &["t/x.psd".to_owned()],
            Options {
                force: true,
                ..Options::default()
            },
            &Progress::silent(),
            &cancellation,
        );
        if let Err(error) = forced {
            panic!("a forced plan reads: {error:?}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// A copy that does not name the position's `Uuid` leaves the record's owner cache in charge of
    /// the check.
    #[test]
    fn a_tree_position_without_a_copy_entry_reads_the_record_owner() {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-track-position-record-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        workspace.set_layout_track("vault").unwrap();
        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();

        let tree_root = dir.join("t");
        fs::create_dir_all(&tree_root).unwrap();
        fs::write(tree_root.join("x.psd"), b"one").unwrap();
        let key = rorolala_storage::key_of_file(tree_root.join("x.psd")).unwrap();
        let written = crate::write::index::write_file_version(
            &index, &key, &[0; 32], 0, None, "alice", "first",
        )
        .unwrap();
        let version = *written.version.digest();
        lay_entry(&layout, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
        publish_copy(&workspace, "vault", |copy| {
            lay_entry(copy, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
        });

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();

        for (owner, blocked) in [(Some("other"), true), (Some("alice"), false), (None, false)] {
            let staged = TreeStructure::build(
                None,
                [TreeEntry::entry(
                    "x.psd",
                    position_record(100, owner, version, key),
                )],
            )
            .unwrap();
            Staging::new(&tree_root).write_structure(&staged).unwrap();
            let planned = plan(
                &carry,
                &dir,
                &["t/x.psd".to_owned()],
                Options::default(),
                &Progress::silent(),
                &cancellation,
            );
            match (blocked, planned) {
                (true, Ok(plan)) => {
                    assert!(
                        matches!(plan.refused(), Some(Refusal::Unowned { .. })),
                        "{owner:?}: {:?}",
                        plan.refused()
                    );
                }
                (false, Ok(plan)) => {
                    assert!(plan.refused().is_none(), "{owner:?}: {:?}", plan.refused());
                }
                (_, Err(error)) => panic!("{owner:?}: {error:?}"),
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree root commit checks the positions staged on top of the recorded structure, and an
    /// unchanged recorded position does not block an unrelated commit.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario: a staged held position, an unrelated commit, and an owner-only change"
    )]
    fn a_tree_commit_refuses_a_staged_position_held_elsewhere() {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-track-tree-position-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        workspace.set_layout_track("vault").unwrap();
        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let tree_root = dir.join("t");
        fs::create_dir_all(&tree_root).unwrap();
        let recorded = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "old.psd",
                position_record(100, Some("alice"), [2; 32], Key::new([4; 32])),
            )],
        )
        .unwrap();
        let (outer_version, _, _) = hold_tree(&index, &store, &runtime, &recorded, "outer");
        lay_entry(
            &layout,
            1,
            "t",
            outer_version,
            Some("alice"),
            EntryKind::Tree,
        );

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();
        let staged = TreeStructure::build(
            None,
            [
                TreeEntry::entry(
                    "old.psd",
                    position_record(100, Some("alice"), [2; 32], Key::new([4; 32])),
                ),
                TreeEntry::entry(
                    "new.psd",
                    position_record(200, Some("alice"), [3; 32], Key::new([5; 32])),
                ),
            ],
        )
        .unwrap();
        Staging::new(&tree_root).write_structure(&staged).unwrap();

        publish_copy(&workspace, "vault", |copy| {
            lay_entry(copy, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
            lay_entry(
                copy,
                100,
                "old-copy.psd",
                [2; 32],
                Some("other"),
                EntryKind::File,
            );
            lay_entry(
                copy,
                200,
                "new-copy.psd",
                [3; 32],
                Some("other"),
                EntryKind::File,
            );
        });

        let planned = plan(
            &carry,
            &dir,
            &["t".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();
        let refused = planned
            .refused()
            // UNWRAP: the staged position is held elsewhere, so the plan carries a refusal.
            .expect("a staged held position is refused");
        match refused {
            Refusal::Unowned { paths } => {
                assert_eq!(paths.as_slice(), ["t/new.psd".to_owned()]);
            }
            other => panic!("unexpected refusal: {other:?}"),
        }

        // The unchanged recorded position is not checked again, so a commit that only changes
        // another position is allowed even though the copy still says this account holds old.psd's
        // successor.
        publish_copy(&workspace, "vault", |copy| {
            lay_entry(copy, 1, "t", [0; 32], Some("alice"), EntryKind::Tree);
            lay_entry(
                copy,
                100,
                "old-copy.psd",
                [2; 32],
                Some("other"),
                EntryKind::File,
            );
            lay_entry(
                copy,
                200,
                "new-copy.psd",
                [3; 32],
                Some("alice"),
                EntryKind::File,
            );
        });
        let planned = plan(
            &carry,
            &dir,
            &["t".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        );
        match planned {
            Ok(plan) => assert!(plan.refused().is_none(), "{:?}", plan.refused()),
            Err(error) => panic!("an unrelated commit reads: {error:?}"),
        }

        // A position whose owner alone differs from the recorded one is checked as changed.
        let owned_elsewhere = TreeStructure::build(
            None,
            [
                TreeEntry::entry(
                    "old.psd",
                    position_record(100, Some("other"), [2; 32], Key::new([4; 32])),
                ),
                TreeEntry::entry(
                    "new.psd",
                    position_record(200, Some("alice"), [3; 32], Key::new([5; 32])),
                ),
            ],
        )
        .unwrap();
        Staging::new(&tree_root)
            .write_structure(&owned_elsewhere)
            .unwrap();
        let planned = plan(
            &carry,
            &dir,
            &["t".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();
        let refused = planned
            .refused()
            // UNWRAP: the owner-only change is still a staged difference held elsewhere.
            .expect("an owner-only staged difference is refused");
        match refused {
            Refusal::Unowned { paths } => {
                assert_eq!(paths.as_slice(), ["t/old.psd".to_owned()]);
            }
            other => panic!("unexpected refusal: {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_is_recorded_and_named() {
        let dir = std::env::temp_dir().join(format!("rola-write-track-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();

        let tracked = track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions {
                owner: Some("alice".to_owned()),
                description: "note".to_owned(),
                ..TrackOptions::default()
            },
        )
        .unwrap();

        let layout = workspace.layout().unwrap();
        let path = rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap();
        assert_eq!(layout.id_of(&path), Some(tracked.id));
        assert_ne!(tracked.version.to_string(), "");

        fs::write(dir.join("a.txt"), b"two").unwrap();
        let again = track_file(
            &workspace,
            &dir,
            "a.txt",
            "alice",
            "second",
            TrackOptions::default(),
        )
        .unwrap();
        assert_eq!(
            layout
                .entry(tracked.id)
                .and_then(|entry| entry.owner().map(str::to_owned)),
            Some("alice".to_owned())
        );
        assert_eq!(
            layout
                .entry(tracked.id)
                .map(|entry| entry.description().to_owned()),
            Some("note".to_owned())
        );

        let index = VCSIndex::locate(&dir).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let numbered = |version: rorolala_storage::Key| {
            let version = index
                .read_version(&version.to_string())
                .expect("the version is in the index");
            runtime
                .block_on(index.version_num(&version))
                .expect("the chain reads")
        };
        assert_eq!(numbered(tracked.version), 0);
        assert_eq!(numbered(again.version), 1);

        fs::create_dir_all(dir.join("tree/.rola-tree")).unwrap();
        fs::write(dir.join("tree/inside.txt"), b"inside").unwrap();
        assert!(
            track_file(
                &workspace,
                &dir,
                "tree/inside.txt",
                "alice",
                "tree",
                TrackOptions::default()
            )
            .is_err()
        );
        assert!(
            track_file(
                &workspace,
                &dir,
                "../outside.txt",
                "alice",
                "outside",
                TrackOptions::default()
            )
            .is_err()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vault_file_is_recorded_and_named() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-vault-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Vault::create(&dir).unwrap();
        let vault = Vault::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();

        let tracked = track_vault_file(
            &vault,
            &dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        let layout = vault.layout().unwrap();
        let path = rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap();
        assert_eq!(layout.id_of(&path), Some(tracked.id));
        assert_ne!(tracked.version.to_string(), "");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A plan reads what changed and writes nothing; an apply records exactly the plan it was given.
    #[test]
    fn a_plan_is_read_only_and_an_apply_records_what_it_named() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();

        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();
        let path = rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap();
        let cache = rorolala_workspace_analyze::cache_path(&dir, &layout);

        let plan = plan(
            &carry,
            &dir,
            &["a.txt".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();

        assert!(plan.refused().is_none());
        assert_eq!(plan.changed(), 1);
        assert_eq!(plan.unchanged(), 0);
        assert_eq!(plan.subjects().len(), 1);
        assert_eq!(plan.subjects()[0].path, "a.txt");
        assert_eq!(
            plan.subjects()[0].digest,
            rorolala_storage::key_of_file(dir.join("a.txt"))
                .expect("the file's content hashes")
                .hex(),
            "a plan carries the digest of the content it read"
        );
        assert_eq!(
            layout.id_of(&path),
            None,
            "a plan writes nothing into the Layout"
        );
        assert!(
            !cache.exists(),
            "a plan writes nothing into the cache the reading keeps"
        );

        let texts = vec!["first".to_owned()];
        let outcome = apply(
            &carry,
            plan,
            &texts,
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();

        assert!(outcome.refused.is_empty());
        assert_eq!(outcome.items.len(), 1);
        assert_eq!(outcome.items[0].path, "a.txt");
        assert!(layout.id_of(&path).is_some());
        assert!(cache.exists(), "an apply remembers what it recorded");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A second recording leaves the reading clean: what the cache agrees with is the digest just
    /// recorded, not the one the cache held before the file changed.
    #[test]
    fn a_second_recording_leaves_the_reading_clean() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-again-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let cancellation = crate::write::Cancellation::new();

        for (content, message) in [("one", "first"), ("two", "second")] {
            fs::write(dir.join("a.txt"), content).unwrap();

            let layout = workspace.layout().unwrap();
            let store = workspace.storage_set().unwrap();
            let index = VCSIndex::locate(&dir).unwrap();
            let carry = Carry {
                workspace: &workspace,
                layout: &layout,
                store: &store,
                index: &index,
                creator: "alice",
                rules: &rules,
                messages: &messages,
            };

            let plan = plan(
                &carry,
                &dir,
                &["a.txt".to_owned()],
                Options::default(),
                &Progress::silent(),
                &cancellation,
            )
            .unwrap();
            assert_eq!(plan.changed(), 1, "`{content}` is a change");

            let outcome = apply(
                &carry,
                plan,
                &[message.to_owned()],
                Options::default(),
                &Progress::silent(),
                &cancellation,
            )
            .unwrap();
            assert!(outcome.refused.is_empty());
        }

        let layout = workspace.layout().unwrap();
        let diff = rorolala_workspace_analyze::tree_diff(&layout, &workspace, 0.6, &rules).unwrap();
        assert!(
            diff.modified.is_empty(),
            "the recorded change is not left dirty: {:?}",
            diff.modified
        );
        assert!(
            diff.untagged.is_empty(),
            "the second recording adds nothing"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A plan that was cancelled before it began reads nothing and writes nothing.
    #[test]
    fn a_cancelled_plan_writes_nothing() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-cancel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();

        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();
        cancellation.cancel();
        let path = rorolala_layout::LayoutPath::from_relative("a.txt".as_ref()).unwrap();

        let error = plan(
            &carry,
            &dir,
            &["a.txt".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .err()
        // UNWRAP: a plan that was cancelled before it began cannot have made a plan.
        .expect("a cancelled plan is refused");

        assert!(matches!(error, crate::write::WriteError::Cancelled));
        assert_eq!(layout.id_of(&path), None);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A plan and an apply answer the shapes a C caller reads, with a refusal named the way the
    /// library names it.
    #[test]
    fn a_track_report_answers_the_c_abi_shape() {
        use super::batch::{Action, FileKind, Item, Outcome, Refusal, Subject};
        use super::{WriteTrackApply, WriteTrackPlan};

        let plan = WriteTrackPlan::of(
            &[Subject {
                tree: false,
                key: "key".to_owned(),
                path: "a.txt".to_owned(),
                digest: "ab".to_owned(),
            }],
            2,
            &[String::new()],
            Some(&Refusal::File {
                path: "a.txt".to_owned(),
                kind: FileKind::NotAFile,
            }),
        );
        assert_eq!(plan.subject_count(), 1);
        let subject = plan.subject_at(0).expect("the subject is there");
        assert!(!subject.tree());
        assert_eq!(subject.key(), "key");
        assert_eq!(subject.path(), "a.txt");
        assert_eq!(subject.digest(), "ab");
        assert_eq!(plan.unchanged(), 2);
        assert_eq!(plan.prefill_count(), 1);
        let refused = plan.refused().expect("the plan is refused");
        assert_eq!(refused.kind(), "file");
        assert_eq!(refused.file_kind(), "not_a_file");

        let apply = WriteTrackApply::of(&Outcome {
            items: vec![Item {
                path: "a.txt".to_owned(),
                action: Action::Added,
            }],
            refused: vec![Refusal::Ignored {
                paths: vec!["b.txt".to_owned()],
            }],
        });
        assert_eq!(apply.item_count(), 1);
        assert_eq!(
            apply.item_at(0).expect("the item is there").action(),
            "added"
        );
        assert_eq!(apply.refused_count(), 1);
        let refused = apply.refused_at(0).expect("the refusal is there");
        assert_eq!(refused.kind(), "ignored");
        assert_eq!(refused.paths_at(0), "b.txt");
    }
    /// A plan and an apply through the ABI record what the plan saw.
    ///
    /// An account is located by the name of its key file alone, so a key file this test never signs
    /// with still lets the recording act as `alice`: what a recording names is the creator, and no
    /// signature is made on this side.
    #[test]
    fn a_plan_and_an_apply_record_a_file_through_the_abi() {
        let dir = std::env::temp_dir().join(format!("rola-write-track-abi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        fs::create_dir_all(dir.join(".rola/auth")).unwrap();
        fs::write(
            dir.join(".rola/auth/alice.pem"),
            b"a key this test never signs with",
        )
        .unwrap();
        fs::write(dir.join("a.txt"), b"one").unwrap();

        let request = super::batch::TrackInput {
            common: crate::write::request::WriteCommon {
                workspace: dir.display().to_string(),
                account: "alice".to_owned(),
                ..Default::default()
            },
            files: vec!["a.txt".to_owned()].into(),
            replace: false,
            policy: String::new(),
            include_ignored: false,
        };
        let progress = super::WriteProgress::new();
        let cancellation = super::Cancellation::new();

        let planned =
            super::track_plan_at(&request, &progress, &cancellation).expect("the plan reads");
        assert_eq!(planned.subject_count(), 1);
        let subject = planned.subject_at(0).expect("the subject is there");
        assert_eq!(subject.path(), "a.txt", "{planned:?}");
        assert_eq!(subject.digest().len(), 64, "{planned:?}");

        // The apply reads back only what a plan promised to record, so the array it is handed
        // names each subject's path and the digest the plan read.
        let agreed = vec![super::batch::TrackAgreed {
            path: subject.path(),
            digest: subject.digest(),
        }];
        let messages = vec![super::batch::TrackMessage {
            path: "a.txt".to_owned(),
            text: "first".to_owned(),
        }];

        let applied = super::track_apply_at(&request, &agreed, &messages, &progress, &cancellation)
            .expect("the apply records");
        assert_eq!(applied.item_count(), 1, "{applied:?}");
        let item = applied.item_at(0).expect("the item is there");
        assert_eq!(item.path(), "a.txt", "{applied:?}");
        assert_eq!(item.action(), "added", "{applied:?}");

        let again =
            super::track_plan_at(&request, &progress, &cancellation).expect("the plan reads");
        assert_eq!(again.subject_count(), 0, "{again:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A place inside a tree a position pins is recorded as a version of that tree, and the position
    /// pinning it moves to the version made.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one scenario: the trees it pins, the run, and the two readings of what it wrote"
    )]
    fn a_place_inside_a_pinned_tree_is_recorded_as_a_version_of_it() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-inside-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let store = workspace.storage_set().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();

        let tree_root = dir.join("tree");
        fs::create_dir_all(&tree_root).unwrap();

        let inner = TreeStructure::build(
            None,
            [TreeEntry::file(
                "a.psd",
                FileMode::Regular,
                Key::new([1; 32]),
            )],
        )
        .unwrap();
        let (inner_version, inner_root, inner_description) =
            hold_tree(&index, &store, &runtime, &inner, "the inner tree");

        let pinned = EntryRecord::of(
            Uuid::from_u128(7),
            &MutableData::new(Some("alice".to_owned()), inner_version, String::new())
                .with_kind(EntryKind::Tree),
            inner_root,
        )
        .unwrap()
        .with_pinned_description(Some(inner_description));
        let outer = TreeStructure::build(None, [TreeEntry::entry("inner", pinned)]).unwrap();
        let (outer_version, _, _) = hold_tree(&index, &store, &runtime, &outer, "the outer tree");

        let mut batch = layout.batch();
        batch
            .create_file(
                Uuid::from_u128(11),
                MutableData::new(Some("alice".to_owned()), outer_version, String::new())
                    .with_kind(EntryKind::Tree),
                &LayoutPath::new("tree").unwrap(),
            )
            .unwrap();
        batch.commit().unwrap();

        Staging::new(&tree_root).write_structure(&outer).unwrap();
        fs::create_dir_all(tree_root.join("inner")).unwrap();
        fs::write(tree_root.join("inner/new.txt"), b"new").unwrap();

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let messages = Messages::default();
        let carry = Carry {
            workspace: &workspace,
            layout: &layout,
            store: &store,
            index: &index,
            creator: "alice",
            rules: &rules,
            messages: &messages,
        };
        let cancellation = crate::write::Cancellation::new();
        let planned = plan(
            &carry,
            &dir,
            &["tree/inner/new.txt".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();

        assert!(planned.refused().is_none(), "{:?}", planned.refused());
        assert_eq!(planned.changed(), 1);

        let outcome = apply(
            &carry,
            planned,
            &["a new file".to_owned()],
            Options::default(),
            &Progress::silent(),
            &cancellation,
        )
        .unwrap();
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);

        let staged = Staging::new(&tree_root).structure().unwrap().unwrap();
        let moved = staged.entry("inner").unwrap().record().unwrap();
        assert_ne!(moved.version(), inner_version);
        assert_ne!(moved.projection(), &inner_root);

        let inside = runtime
            .block_on(TreeReader::new(&store, *moved.projection()).structure())
            .unwrap();
        let written = inside.entry("new.txt").unwrap().record().unwrap();
        assert_eq!(
            written.projection(),
            &rorolala_storage::key_of_file(tree_root.join("inner/new.txt")).unwrap()
        );

        // Only the position that pins the tree changed: the place inside it is the version made.
        let updates = Staging::new(&tree_root).entry_updates().unwrap();
        assert_eq!(
            updates,
            [EntryUpdate::Version {
                path: "inner".to_owned(),
                id: Uuid::from_u128(7),
                old: inner_version,
                new: moved.version(),
            }]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A Workspace holding one tree at `art`, its `a.psd` staged and the tree's scan cache left.
    struct StagedTree {
        dir: std::path::PathBuf,
        layout: Layout,
        index: VCSIndex,
        store: StorageSet,
        runtime: tokio::runtime::Runtime,
        tree: Tree,
    }

    fn staged_tree(label: &str) -> StagedTree {
        let dir = std::env::temp_dir().join(format!(
            "rola-write-track-tree-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("art/.rola-tree")).unwrap();
        fs::write(dir.join("art/a.psd"), b"one").unwrap();
        fs::write(dir.join("art/.rolaignore"), "*.tmp\n").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let store = workspace.storage_set().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tree = Tree::open(&dir, &dir.join("art")).unwrap();

        crate::write::tree::stage_paths(
            &workspace,
            &dir.join("art"),
            "",
            &["a.psd".to_owned()],
            false,
        )
        .unwrap();

        StagedTree {
            dir,
            layout,
            index,
            store,
            runtime,
            tree,
        }
    }

    /// A staged tree commits from the scan cache the staging run left: work and rules changed
    /// after staging do not make the commit walk the tree again, and what it records is what was
    /// staged.
    #[test]
    fn a_staged_tree_commits_from_its_scan_cache_without_walking_the_work() {
        let held = staged_tree("cache-hit");
        let staged = held.tree.staging().structure().unwrap().unwrap();
        let one = rorolala_workspace_analyze::fingerprint::digest(b"one");
        let two = rorolala_workspace_analyze::fingerprint::digest(b"two");
        assert_ne!(one, two);

        // A walk would now fail on the broken rules file and read `a.psd` as "two".
        fs::write(held.dir.join("art/.rolaignore"), [0xff_u8, 0xfe]).unwrap();
        fs::write(held.dir.join("art/a.psd"), b"two").unwrap();

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let (shown, added) = commit_tree(
            &held.layout,
            &held.index,
            &held.store,
            &held.runtime,
            "alice",
            &held.tree,
            "first",
            &rules,
            false,
        )
        .unwrap();

        assert_eq!(shown, "art");
        assert!(added);

        let baseline = held.tree.baseline();
        assert_eq!(
            baseline
                .entries()
                .get(&LayoutPath::new("a.psd").unwrap())
                .map(rorolala_workspace_analyze::Entry::digest),
            Some(one),
            "the baseline keeps what the staging scan read, not what a later walk would"
        );

        let root = baseline.root().unwrap().expect("the baseline's root");
        let structure = held
            .runtime
            .block_on(TreeReader::new(&held.store, root).structure())
            .unwrap();
        assert_eq!(structure, staged);
        assert_eq!(
            TreeNodes::from_structure(&structure).unwrap().root(),
            root,
            "the nodes written in one batch read back as the structure they came from"
        );

        let _ = fs::remove_dir_all(&held.dir);
    }

    /// A staged tree without its scan cache is read once more for the baseline entries, and the
    /// structure recorded is still the staged one.
    #[test]
    fn a_staged_tree_without_its_scan_cache_falls_back_to_one_scan() {
        let held = staged_tree("cache-missing");
        let staged = held.tree.staging().structure().unwrap().unwrap();
        fs::remove_file(held.tree.staging().scan_cache_path()).unwrap();

        // The work changed after staging, so only a scan for the baseline entries sees "two".
        fs::write(held.dir.join("art/a.psd"), b"two").unwrap();

        let rules = rorolala_ignore::IgnoreRuleSet::empty();
        let (_, added) = commit_tree(
            &held.layout,
            &held.index,
            &held.store,
            &held.runtime,
            "alice",
            &held.tree,
            "first",
            &rules,
            false,
        )
        .unwrap();
        assert!(added);

        let baseline = held.tree.baseline();
        assert_eq!(
            baseline
                .entries()
                .get(&LayoutPath::new("a.psd").unwrap())
                .map(rorolala_workspace_analyze::Entry::digest),
            Some(rorolala_workspace_analyze::fingerprint::digest(b"two")),
            "the fallback scan read the work as it stands now"
        );

        let root = baseline.root().unwrap().expect("the baseline's root");
        let structure = held
            .runtime
            .block_on(TreeReader::new(&held.store, root).structure())
            .unwrap();
        assert_eq!(structure, staged);
        assert_eq!(TreeNodes::from_structure(&structure).unwrap().root(), root);

        let _ = fs::remove_dir_all(&held.dir);
    }

    /// A recorded tree with nothing staged and no description keeps its version without walking
    /// the tree, so a rules file a walk could not read does not fail the recording.
    #[test]
    fn a_recorded_tree_with_nothing_to_record_does_not_walk_the_work() {
        let dir =
            std::env::temp_dir().join(format!("rola-write-track-tree-noop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("art/.rola-tree")).unwrap();
        fs::write(dir.join("art/a.psd"), b"one").unwrap();
        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();
        let layout = workspace.layout().unwrap();
        let index = VCSIndex::locate(&dir).unwrap();
        let store = workspace.storage_set().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tree = Tree::open(&dir, &dir.join("art")).unwrap();
        let rules = rorolala_ignore::IgnoreRuleSet::empty();

        let (_, added) = commit_tree(
            &layout, &index, &store, &runtime, "alice", &tree, "first", &rules, false,
        )
        .unwrap();
        assert!(added, "a first record walks the work once");
        let recorded = runtime
            .block_on(tree.baseline().structure(&store))
            .unwrap()
            .expect("the recorded structure");
        assert!(
            recorded.entry("a.psd").is_some(),
            "the first record holds the work the walk found"
        );

        // A walk would fail on this rules file; nothing staged and no description means no walk.
        fs::write(dir.join("art/.rolaignore"), [0xff_u8, 0xfe]).unwrap();
        let (shown, added) = commit_tree(
            &layout, &index, &store, &runtime, "alice", &tree, "", &rules, false,
        )
        .unwrap();
        assert_eq!(shown, "art");
        assert!(!added);

        let _ = fs::remove_dir_all(&dir);
    }
}

/// Checks of the refusal, item and plan shapes a C caller reads, and of the gates a plan reads
/// before anything is written.
#[cfg(test)]
mod coverage_tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{Layout, LayoutPath, MutableData};
    use rorolala_storage::{Key, StorageSet, key_of_file};
    use rorolala_utils_location::Locate as _;
    use rorolala_utils_progress::Progress;
    use rorolala_vcs::VCSIndex;
    use rorolala_workspace::Workspace;
    use rorolala_workspace_analyze::{Cache, cache_path, entry_of};
    use uuid::Uuid;

    use super::WriteTrackItem;
    use super::WriteTrackPlan;
    use super::WriteTrackRefusal;
    use super::WriteTrackedFile;
    use super::batch::{
        Action, Carry, FileKind, Item, Messages, Options, Outcome, Plan, Refusal, apply, plan,
    };
    use super::{TrackOptions, TrackedFile, track_file};

    /// One refusal and the shape it is handed over as.
    struct RefusalCase {
        refusal: Refusal,
        kind: &'static str,
        path: &'static str,
        name: &'static str,
        file_kind: &'static str,
        cause: &'static str,
        paths: usize,
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one case per refusal variant is the whole of what the check reads"
    )]
    fn every_refusal_crosses_the_abi_with_its_own_field() {
        let cases = vec![
            RefusalCase {
                refusal: Refusal::File {
                    path: "a".to_owned(),
                    kind: FileKind::NotAFile,
                },
                kind: "file",
                path: "a",
                name: "",
                file_kind: "not_a_file",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::File {
                    path: "b".to_owned(),
                    kind: FileKind::OutsideWorkspace,
                },
                kind: "file",
                path: "b",
                name: "",
                file_kind: "outside_workspace",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::File {
                    path: "c".to_owned(),
                    kind: FileKind::InsideData,
                },
                kind: "file",
                path: "c",
                name: "",
                file_kind: "inside_data",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::File {
                    path: "back\\slash.txt".to_owned(),
                    kind: FileKind::BadName,
                },
                kind: "file",
                path: "back\\slash.txt",
                name: "",
                file_kind: "bad_name",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::Ignored {
                    paths: vec!["d".to_owned()],
                },
                kind: "ignored",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 1,
            },
            RefusalCase {
                refusal: Refusal::Preference {
                    path: "e".to_owned(),
                    name: "cut".to_owned(),
                },
                kind: "preference",
                path: "e",
                name: "cut",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::Lost {
                    paths: vec!["f".to_owned()],
                },
                kind: "lost",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 1,
            },
            RefusalCase {
                refusal: Refusal::Unowned {
                    paths: vec!["g".to_owned()],
                },
                kind: "unowned",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 1,
            },
            RefusalCase {
                refusal: Refusal::Unrecorded {
                    path: "h".to_owned(),
                },
                kind: "unrecorded",
                path: "h",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::Merge {
                    path: "i".to_owned(),
                },
                kind: "merge",
                path: "i",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::Merging {
                    path: "j".to_owned(),
                },
                kind: "merging",
                path: "j",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::MergeChanged {
                    path: "k".to_owned(),
                },
                kind: "merge_changed",
                path: "k",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::TreeUnsupported,
                kind: "tree_unsupported",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::TreeConflict {
                    path: "l".to_owned(),
                },
                kind: "tree_conflict",
                path: "l",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::LayoutExists,
                kind: "layout_exists",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::LayoutMissing,
                kind: "layout_missing",
                path: "",
                name: "",
                file_kind: "",
                cause: "",
                paths: 0,
            },
            RefusalCase {
                refusal: Refusal::LayoutFailed {
                    cause: "no".to_owned(),
                },
                kind: "layout_failed",
                path: "",
                name: "",
                file_kind: "",
                cause: "no",
                paths: 0,
            },
        ];

        for case in &cases {
            let answer = WriteTrackRefusal::from(&case.refusal);
            assert_eq!(answer.kind(), case.kind, "{}", case.kind);
            assert_eq!(answer.path(), case.path, "{}", case.kind);
            assert_eq!(answer.name(), case.name, "{}", case.kind);
            assert_eq!(answer.file_kind(), case.file_kind, "{}", case.kind);
            assert_eq!(answer.cause(), case.cause, "{}", case.kind);
            assert_eq!(answer.paths_count(), case.paths, "{}", case.kind);
        }

        let ignored = WriteTrackRefusal::from(&Refusal::Ignored {
            paths: vec!["m".to_owned()],
        });
        assert_eq!(ignored.paths_at(0), "m");
        assert_eq!(ignored.paths_at(4), "");
    }

    #[test]
    fn a_tracked_file_crosses_the_abi_and_every_action_has_its_word() {
        let tracked = TrackedFile {
            id: Uuid::from_u128(1),
            storage: Key::new([1_u8; 32]),
            variant: Key::new([2_u8; 32]),
            version: Key::new([3_u8; 32]),
        };
        let answer = WriteTrackedFile::of(&tracked);

        assert_eq!(answer.id(), Uuid::from_u128(1).to_string());
        assert_eq!(answer.storage(), tracked.storage.to_string());
        assert_eq!(answer.variant(), tracked.variant.to_string());
        assert_eq!(answer.version(), tracked.version.to_string());

        for (action, word) in [
            (Action::Added, "added"),
            (Action::Updated, "updated"),
            (Action::Replaced, "replaced"),
        ] {
            let item = WriteTrackItem::from(&Item {
                path: "a.psd".to_owned(),
                action,
            });
            assert_eq!(item.path(), "a.psd");
            assert_eq!(item.action(), word);
        }
    }

    #[test]
    fn a_prefilled_word_is_read_back_and_nothing_is_read_past_it() {
        let plan = WriteTrackPlan::of(&[], 0, &["first".to_owned()], None);

        assert_eq!(plan.prefill_count(), 1);
        assert_eq!(plan.prefill_at(0), "first");
        assert_eq!(plan.prefill_at(3), "");
        assert!(plan.refused().is_none());
    }

    /// The parts a plan is read through, in a Workspace of their own.
    struct Parts {
        dir: PathBuf,
        workspace: Workspace,
        layout: Layout,
        store: StorageSet,
        index: VCSIndex,
        rules: IgnoreRuleSet,
        messages: Messages,
    }

    impl Parts {
        fn new(label: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rola-cov-track-{}-{label}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Workspace::create(&dir).unwrap();
            let workspace = Workspace::locate(&dir).unwrap();
            let layout = workspace.layout().unwrap();
            let store = workspace.storage_set().unwrap();
            let index = VCSIndex::locate(&dir).unwrap();

            Self {
                dir,
                workspace,
                layout,
                store,
                index,
                rules: IgnoreRuleSet::empty(),
                messages: Messages::default(),
            }
        }

        fn carry(&self) -> Carry<'_> {
            Carry {
                workspace: &self.workspace,
                layout: &self.layout,
                store: &self.store,
                index: &self.index,
                creator: "alice",
                rules: &self.rules,
                messages: &self.messages,
            }
        }

        fn read(&self, names: &[String], options: Options) -> Plan {
            plan(
                &self.carry(),
                &self.dir,
                names,
                options,
                &Progress::silent(),
                &crate::write::Cancellation::new(),
            )
            .unwrap()
        }

        fn apply(&self, plan: Plan, messages: &[String]) -> Outcome {
            apply(
                &self.carry(),
                plan,
                messages,
                Options::default(),
                &Progress::silent(),
                &crate::write::Cancellation::new(),
            )
            .unwrap()
        }

        fn cache(&self) -> Cache {
            Cache::read(&self.cache_file())
        }

        fn cache_file(&self) -> PathBuf {
            cache_path(&self.dir, &self.layout)
        }
    }

    impl Drop for Parts {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// A name that is not a file, one outside the Workspace and one in its own data are each
    /// refused before anything is read.
    #[test]
    fn a_plan_refuses_a_name_it_cannot_record() {
        let parts = Parts::new("refused-names");
        fs::write(parts.dir.join("a.txt"), b"one").unwrap();
        let outside =
            std::env::temp_dir().join(format!("rola-cov-track-outside-{}.txt", std::process::id()));
        fs::write(&outside, b"outside").unwrap();
        let outside_name = format!(
            "../{}",
            outside.file_name().and_then(|name| name.to_str()).unwrap()
        );

        let absent = parts.read(&["absent.txt".to_owned()], Options::default());
        assert!(matches!(
            absent.refused(),
            Some(Refusal::File {
                kind: FileKind::NotAFile,
                ..
            })
        ));

        let outside_plan = parts.read(&[outside_name], Options::default());
        assert!(matches!(
            outside_plan.refused(),
            Some(Refusal::File {
                kind: FileKind::OutsideWorkspace,
                ..
            })
        ));

        let _ = fs::remove_file(&outside);
    }

    /// A directory named is read as the files under it, through the same walk the tree reading
    /// uses.
    #[test]
    fn a_plan_on_a_directory_takes_the_files_under_it() {
        let parts = Parts::new("directory");
        fs::create_dir_all(parts.dir.join("art")).unwrap();
        fs::write(parts.dir.join("art/one.txt"), b"one").unwrap();
        fs::write(parts.dir.join("art/two.txt"), b"two").unwrap();

        let plan = parts.read(&["art".to_owned()], Options::default());

        assert!(plan.refused().is_none());
        assert_eq!(plan.changed(), 2);
        assert_eq!(plan.subjects().len(), 2);
    }

    /// A Layout path the work no longer holds stops the plan with the lost paths named.
    #[test]
    fn a_plan_refuses_a_path_the_layout_names_and_the_work_lost() {
        let parts = Parts::new("lost");
        fs::write(parts.dir.join("a.txt"), b"one").unwrap();
        track_file(
            &parts.workspace,
            &parts.dir,
            "a.txt",
            "alice",
            "first",
            TrackOptions::default(),
        )
        .unwrap();

        fs::remove_file(parts.dir.join("a.txt")).unwrap();
        let plan = parts.read(&[], Options::default());

        assert!(matches!(
            plan.refused(),
            Some(Refusal::Lost { paths }) if paths.len() == 1 && paths[0] == "a.txt"
        ));
    }

    /// A path inside a tree is read by that tree's own `.rolaignore`, so naming an ignored path is
    /// refused unless the run includes ignored files.
    #[test]
    fn a_plan_refuses_a_position_its_trees_own_rules_ignore() {
        let parts = Parts::new("tree-rules");
        fs::create_dir_all(parts.dir.join("t/.rola-tree")).unwrap();
        fs::write(parts.dir.join("t/.rolaignore"), "*.tmp\n").unwrap();
        fs::write(parts.dir.join("t/b.tmp"), b"temp").unwrap();

        let plan = parts.read(&["t/b.tmp".to_owned()], Options::default());
        assert!(matches!(
            plan.refused(),
            Some(Refusal::Ignored { paths }) if paths == &["t/b.tmp".to_owned()]
        ));

        let included = parts.read(
            &["t/b.tmp".to_owned()],
            Options {
                include_ignored: true,
                ..Options::default()
            },
        );
        assert!(included.refused().is_none(), "{:?}", included.refused());
    }

    /// A replacing run names a file the Layout records no version for, and is refused.
    #[test]
    fn a_plan_refuses_to_replace_a_file_it_never_recorded() {
        let parts = Parts::new("unrecorded");
        fs::write(parts.dir.join("a.txt"), b"one").unwrap();

        let plan = parts.read(
            &["a.txt".to_owned()],
            Options {
                replace: true,
                ..Options::default()
            },
        );

        assert!(matches!(plan.refused(), Some(Refusal::Unrecorded { .. })));
    }

    /// A preference this build does not carry stops the run before anything is written.
    #[test]
    fn a_plan_refuses_a_preference_this_build_cannot_honour() {
        let parts = Parts::new("preference");
        fs::write(parts.dir.join("a.txt"), b"one").unwrap();
        let mut batch = parts.layout.batch();
        batch
            .create_file(
                Uuid::from_u128(1),
                MutableData::new(Some("alice".to_owned()), [1_u8; 32], String::new())
                    .with_preference(Some("no such cut".to_owned())),
                &LayoutPath::new("a.txt").unwrap(),
            )
            .unwrap();
        batch.commit().unwrap();

        let plan = parts.read(&["a.txt".to_owned()], Options::default());

        assert!(matches!(
            plan.refused(),
            Some(Refusal::Preference { name, .. }) if name == "no such cut"
        ));
    }

    /// An apply over a plan of nothing writes nothing and refuses nothing.
    #[test]
    fn an_apply_of_an_empty_plan_writes_nothing() {
        let parts = Parts::new("empty-apply");
        let plan = parts.read(&[], Options::default());
        let outcome = apply(
            &parts.carry(),
            plan,
            &[],
            Options::default(),
            &Progress::silent(),
            &crate::write::Cancellation::new(),
        )
        .unwrap();

        assert_eq!(outcome.items.len(), 0);
        assert_eq!(outcome.refused.len(), 0);
    }

    /// A changed file is recorded from the reading the plan made: the cache keeps the new digest,
    /// the spans that were read and what the Layout now agrees with, and the next reading is clean.
    #[test]
    fn a_single_file_change_is_recorded_from_the_plan_reading() {
        let parts = Parts::new("single-change");
        fs::write(parts.dir.join("a.txt"), b"first line\nsecond line\n").unwrap();
        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        let first = parts.apply(plan, &["first".to_owned()]);
        assert!(first.refused.is_empty(), "{:?}", first.refused);

        let path = LayoutPath::new("a.txt").unwrap();
        let id = parts
            .layout
            .id_of(&path)
            .expect("the first recording names the file");
        let before = parts.layout.entry(id).expect("the entry is held").version();

        fs::write(
            parts.dir.join("a.txt"),
            b"first line\nsecond line\nthird line\n",
        )
        .unwrap();
        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        assert!(plan.refused().is_none(), "{:?}", plan.refused());
        assert_eq!(plan.changed(), 1);
        assert_eq!(plan.unchanged(), 0);

        let outcome = parts.apply(plan, &["second".to_owned()]);
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        assert_eq!(outcome.items.len(), 1);
        assert_eq!(outcome.items[0].path, "a.txt");
        assert_eq!(outcome.items[0].action, Action::Updated);

        let disk = parts.dir.join("a.txt");
        let key = key_of_file(&disk).unwrap();
        let entry = parts
            .cache()
            .get(&path)
            .cloned()
            .expect("the recorded file is remembered");
        assert_eq!(entry.digest(), *key.digest());
        assert_eq!(entry.agreed(), Some(*key.digest()));
        assert_eq!(
            entry.spans(),
            entry_of(&disk).unwrap().spans(),
            "the spans the reading worked out are remembered"
        );
        assert!(entry.spans().is_some(), "a text file is cut into spans");
        assert_ne!(
            parts.layout.entry(id).expect("the entry is held").version(),
            before,
            "the recorded version names the new content"
        );

        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert!(diff.modified.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
    }

    /// A recording that changes nothing writes no cache entry: the cache is left as it was.
    #[test]
    fn an_unchanged_track_leaves_the_cache_alone() {
        let parts = Parts::new("no-change");
        fs::write(parts.dir.join("a.txt"), b"one\n").unwrap();
        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        let first = parts.apply(plan, &["first".to_owned()]);
        assert!(first.refused.is_empty(), "{:?}", first.refused);

        let cache_file = parts.cache_file();
        let before = fs::read(&cache_file).unwrap();
        let aged = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        fs::File::options()
            .write(true)
            .open(&cache_file)
            .unwrap()
            .set_modified(aged)
            .unwrap();

        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        assert!(plan.refused().is_none(), "{:?}", plan.refused());
        assert_eq!(plan.changed(), 0);
        assert_eq!(plan.unchanged(), 1);
        assert!(plan.subjects().is_empty());

        let outcome = parts.apply(plan, &[]);
        assert!(outcome.items.is_empty());
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);

        assert_eq!(
            fs::metadata(&cache_file).unwrap().modified().unwrap(),
            aged,
            "a recording that changed nothing writes no cache"
        );
        assert_eq!(
            fs::read(&cache_file).unwrap(),
            before,
            "the cache keeps what the reading left it"
        );
        let path = LayoutPath::new("a.txt").unwrap();
        let entry = parts
            .cache()
            .get(&path)
            .cloned()
            .expect("the recorded file is still remembered");
        assert_eq!(entry.agreed(), Some(entry.digest()));
    }

    /// A file moved and edited is still paired by the reading the cache remembered it by: the move
    /// stays detected, the recording confirms it, and the target is remembered with its new digest,
    /// spans and agreement.
    #[test]
    fn a_moved_and_edited_file_is_remembered_as_a_move() {
        let parts = Parts::new("moved-edited");
        fs::write(
            parts.dir.join("a.txt"),
            b"first line\nsecond line\nthird line\n",
        )
        .unwrap();
        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        let first = parts.apply(plan, &["first".to_owned()]);
        assert!(first.refused.is_empty(), "{:?}", first.refused);

        fs::rename(parts.dir.join("a.txt"), parts.dir.join("b.txt")).unwrap();
        fs::write(
            parts.dir.join("b.txt"),
            b"first line\nsecond line\nthird line\nfourth line\n",
        )
        .unwrap();

        let from = LayoutPath::new("a.txt").unwrap();
        let to = LayoutPath::new("b.txt").unwrap();
        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert_eq!(
            diff.renamed,
            vec![rorolala_workspace_analyze::PathRename {
                from: from.clone(),
                to: to.clone(),
                strong: false,
            }],
            "{diff:?}"
        );
        assert!(diff.modified.contains(&to), "{diff:?}");

        let plan = parts.read(&["b.txt".to_owned()], Options::default());
        assert!(plan.refused().is_none(), "{:?}", plan.refused());
        assert_eq!(plan.changed(), 1);
        assert_eq!(plan.unchanged(), 0);
        assert_eq!(plan.subjects().len(), 1);
        assert_eq!(plan.subjects()[0].path, "b.txt");

        let outcome = parts.apply(plan, &["moved and edited".to_owned()]);
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        assert_eq!(outcome.items.len(), 1);
        assert_eq!(outcome.items[0].path, "b.txt");
        assert_eq!(outcome.items[0].action, Action::Updated);

        assert_eq!(
            parts.layout.id_of(&from),
            None,
            "the old path leaves the Layout"
        );
        assert!(
            parts.layout.id_of(&to).is_some(),
            "the new path is named by the Layout"
        );

        let disk = parts.dir.join("b.txt");
        let key = key_of_file(&disk).unwrap();
        let entry = parts
            .cache()
            .get(&to)
            .cloned()
            .expect("the moved target is remembered");
        assert_eq!(entry.digest(), *key.digest());
        assert_eq!(entry.agreed(), Some(*key.digest()));
        assert_eq!(
            entry.spans(),
            entry_of(&disk).unwrap().spans(),
            "the moved target keeps the spans its content has"
        );
        assert!(entry.spans().is_some());

        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert!(diff.modified.is_empty(), "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
        assert!(diff.lost.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
    }

    /// A write remembers a clean tracked file the cache never saw, so a later move of it is still
    /// recognised by the content the reading found.
    #[test]
    fn a_write_remembers_a_clean_tracked_file_for_a_later_move() {
        let parts = Parts::new("clean-tracked");
        fs::write(parts.dir.join("hero.txt"), b"hero\n").unwrap();

        // A tracked file named by hand, with no recording that would have written the cache.
        let from = LayoutPath::new("hero.txt").unwrap();
        let mut batch = parts.layout.batch();
        batch
            .create_file(
                Uuid::from_u128(1),
                MutableData::new(Some("alice".to_owned()), [1; 32], String::new()),
                &from,
            )
            .unwrap();
        batch.commit().unwrap();

        let plan = parts.read(&["hero.txt".to_owned()], Options::default());
        assert!(plan.refused().is_none(), "{:?}", plan.refused());
        assert_eq!(plan.changed(), 0);
        assert_eq!(plan.unchanged(), 1);
        let outcome = parts.apply(plan, &[]);
        assert!(outcome.items.is_empty());

        let disk = parts.dir.join("hero.txt");
        let entry = parts
            .cache()
            .get(&from)
            .cloned()
            .expect("a clean tracked file the cache never saw is remembered");
        assert_eq!(entry.digest(), *key_of_file(&disk).unwrap().digest());
        assert!(
            entry.spans().is_some(),
            "the spans the reading worked out are remembered"
        );

        let to = LayoutPath::new("moved.txt").unwrap();
        fs::rename(&disk, parts.dir.join("moved.txt")).unwrap();
        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert_eq!(
            diff.renamed,
            vec![rorolala_workspace_analyze::PathRename {
                from,
                to,
                strong: true,
            }],
            "{diff:?}"
        );
    }

    /// A new untracked file is recorded from the reading the plan made, and remembered with its
    /// digest, spans and agreement.
    #[test]
    fn a_new_untracked_file_is_recorded_from_the_plan_reading() {
        let parts = Parts::new("new-untracked");
        fs::write(parts.dir.join("new.txt"), b"one\ntwo\n").unwrap();
        let disk = parts.dir.join("new.txt");
        let key = key_of_file(&disk).unwrap();

        let plan = parts.read(&["new.txt".to_owned()], Options::default());
        assert!(plan.refused().is_none(), "{:?}", plan.refused());
        assert_eq!(plan.changed(), 1);
        assert_eq!(plan.unchanged(), 0);
        assert_eq!(plan.subjects().len(), 1);
        assert_eq!(plan.subjects()[0].path, "new.txt");
        assert_eq!(
            plan.subjects()[0].digest,
            key.hex(),
            "the plan carries the digest of the content it read"
        );
        assert!(
            !parts.cache_file().exists(),
            "a plan writes nothing into the cache the reading keeps"
        );

        let outcome = parts.apply(plan, &["added".to_owned()]);
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        assert_eq!(outcome.items.len(), 1);
        assert_eq!(outcome.items[0].path, "new.txt");
        assert_eq!(outcome.items[0].action, Action::Added);

        let path = LayoutPath::new("new.txt").unwrap();
        let entry = parts
            .cache()
            .get(&path)
            .cloned()
            .expect("the new file is remembered");
        assert_eq!(entry.digest(), *key.digest());
        assert_eq!(entry.agreed(), Some(*key.digest()));
        assert_eq!(
            entry.spans(),
            entry_of(&disk).unwrap().spans(),
            "the spans the reading worked out are kept"
        );
        assert!(entry.spans().is_some());
        assert!(parts.layout.id_of(&path).is_some());

        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert!(diff.modified.is_empty(), "{diff:?}");
        assert!(diff.untagged.is_empty(), "{diff:?}");
        assert!(diff.renamed.is_empty(), "{diff:?}");
    }

    /// A file that changes between the plan and the apply is recorded as it is at the apply: the
    /// cache keeps the apply-time digest and spans, not the ones the plan read.
    #[test]
    fn a_file_changed_between_plan_and_apply_is_recorded_as_it_is_at_apply() {
        let parts = Parts::new("changed-between");
        fs::write(parts.dir.join("a.txt"), b"one\n").unwrap();
        let plan = parts.read(&["a.txt".to_owned()], Options::default());
        assert_eq!(plan.changed(), 1);

        fs::write(parts.dir.join("a.txt"), b"two, longer\n").unwrap();
        let outcome = parts.apply(plan, &["changed".to_owned()]);
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        assert_eq!(outcome.items.len(), 1);

        let disk = parts.dir.join("a.txt");
        let key = key_of_file(&disk).unwrap();
        let path = LayoutPath::new("a.txt").unwrap();
        let entry = parts
            .cache()
            .get(&path)
            .cloned()
            .expect("the recorded file is remembered");
        assert_eq!(
            entry.digest(),
            *key.digest(),
            "the apply-time content is what the cache keeps"
        );
        assert_eq!(entry.agreed(), Some(*key.digest()));
        assert_eq!(entry.spans(), entry_of(&disk).unwrap().spans());

        let diff = rorolala_workspace_analyze::tree_diff(
            &parts.layout,
            &parts.workspace,
            0.6,
            &parts.rules,
        )
        .unwrap();
        assert!(diff.modified.is_empty(), "{diff:?}");
    }
}
