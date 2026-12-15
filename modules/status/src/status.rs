//! How the working tree stands beside the Layout it works from.
//!
//! One reading, four answers about it: what the Layout names and the tree has lost, what the tree
//! holds and the Layout does not name, what changed where it was, and what moved. Beside those sit
//! the two things that are not the work's own, the changes the fetched copy of the Vault's Layout
//! says another account holds, and the variants waiting to be joined into files, because a reader
//! that acted on the first would be acting past the one thing it is not to do, and one that missed
//! the second would record a merge over work that is not finished.
//!
//! What is *done* about any of it is the reader's: this says how the work stands and nothing about
//! which command settles it.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use rorolala_ignore::IgnoreRuleSet;
use rorolala_layout::{Layout, LayoutError, LayoutPath};
use rorolala_storage::Key;
use rorolala_utils_lazyffi::lazyffi;
use rorolala_utils_location::{Locate as _, normalize};
use rorolala_vcs::VCSIndex;
use rorolala_workspace::{Merging, Pending, Workspace};
use rorolala_workspace_analyze::{TreeDiffError, entry_of, tree_diff, tree_diff_remembering};

use crate::base;
use crate::base::Relation;
use crate::ownership::{open_copy, split_with_copy};
use crate::{tracked_vault, variant_moves};

/// How alike two text files have to be to count as the same file moved, when nothing is said.
const DEFAULT_ALIKE: f32 = 0.6;

/// What one path of the work is, as a reading says it in a word.
///
/// A reading reports lists of paths, and a reader looking at one path, a file in a directory, a row of a
/// table, has one question about it rather than six. This is that question answered: the state the path is
/// in, which is the state a reader acts on first when a path is more than one of them at once.
///
/// # FFI
///
/// One variant by value, and no others: nothing about a path is [`PathState::Unknown`].
#[lazyffi(export = RolaPathState)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathState {
    /// The reading says nothing about the path: it is not a path of the work the Layout describes.
    Unknown,

    /// The Layout names it and the tree does not hold it, so nothing is there to show.
    ///
    /// A path a file moved away from is one of these: the reading reports the move rather than a loss and a
    /// gain, and what is at the path the Layout names is nothing either way.
    Lost,

    /// The tree holds it and the Layout does not name it.
    Untagged,

    /// Its content is not what the Layout agreed with, and it is this account's to record.
    Modified,

    /// Its content is not what the Layout agreed with, and it is not this account's to record: another
    /// account holds it, or the version it is based on is one upstream has moved past.
    Wrong,

    /// It is where a file the Layout names at another path now sits.
    Renamed,

    /// The same, where the move is one their likeness suggests rather than one their bytes make.
    RenamedLikely,

    /// A variant is waiting to be joined into it.
    Merging,
}

/// One path that moved, as the reading names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    /// The path the Layout names it by.
    pub from: String,
    /// The path the tree holds it at.
    pub to: String,
    /// Whether it was edited as well as moved.
    pub modified: bool,
    /// Whether the move is one the two being the same bytes makes rather than one their likeness
    /// suggests.
    pub strong: bool,
}

/// One variant waiting to be joined into one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    /// The file it is to be joined into.
    pub target: String,
    /// The variant that was brought in, as the hex it is named by.
    pub variant: String,
    /// The path its file lies at, or lay at before a move.
    pub path: String,
    /// Where the tree holds its file now, when a move was found.
    pub moved: Option<String>,
}

/// Why a merge in progress cannot go on.
///
/// A record that does not stand is not dropped quietly, a merge that cannot be carried out is
/// worse unseen, so it is answered as what it is rather than among the merges that are. What is
/// said here is the reason alone: the words for it belong to the program that shows it, and a
/// library has no language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Broken {
    /// The file the variant is for is no longer named by the Layout.
    NoTarget {
        /// The variant waiting, as the hex it is named by.
        variant: String,
    },
    /// Nowhere here can hold its variant file.
    NoPlace {
        /// The variant waiting, as the hex it is named by.
        variant: String,
        /// The file the variant is for, which the Layout still names.
        target: String,
    },
    /// The variant file is gone from where the record says it lies.
    FileGone {
        /// The file the variant is for.
        target: String,
        /// The path the variant file lies at.
        path: String,
        /// The variant waiting, as the hex it is named by.
        variant: String,
    },
    /// This reading has no index to read the variant from.
    NoIndex {
        /// The file the variant is for.
        target: String,
        /// The path the variant file lies at.
        path: String,
        /// The variant waiting, as the hex it is named by.
        variant: String,
    },
    /// The index does not hold that variant.
    NoVariant {
        /// The variant waiting, as the hex it is named by.
        variant: String,
        /// The file the variant is for.
        target: String,
    },
    /// The variant file could not be read.
    Unreadable {
        /// The file the variant is for.
        target: String,
        /// The path the variant file lies at.
        path: String,
        /// The variant waiting, as the hex it is named by.
        variant: String,
    },
    /// The variant file no longer holds the variant's content.
    Changed {
        /// The file the variant is for.
        target: String,
        /// The path the variant file lies at.
        path: String,
        /// The variant waiting, as the hex it is named by.
        variant: String,
    },
}

impl Broken {
    /// What the reason is about: the variant, or the path its file lies at.
    #[must_use]
    pub fn what(&self) -> &str {
        match self {
            Self::NoTarget { variant }
            | Self::NoPlace { variant, .. }
            | Self::NoVariant { variant, .. } => variant,
            Self::FileGone { path, .. }
            | Self::NoIndex { path, .. }
            | Self::Unreadable { path, .. }
            | Self::Changed { path, .. } => path,
        }
    }

    /// The file the variant is for, or an empty string when the Layout no longer names one.
    #[must_use]
    pub fn target(&self) -> &str {
        match self {
            Self::NoTarget { .. } => "",
            Self::NoPlace { target, .. }
            | Self::FileGone { target, .. }
            | Self::NoIndex { target, .. }
            | Self::NoVariant { target, .. }
            | Self::Unreadable { target, .. }
            | Self::Changed { target, .. } => target,
        }
    }
}

/// How the working tree stands beside the Layout it works from.
///
/// # FFI
///
/// Opaque: C takes a pointer from `rola_status_locate` and gives it back with `free_rola_status`.
/// What it holds (the four lists, the moves among them, and the merges) is read one entry at a
/// time, by the accessors beside it.
#[lazyffi(export = RolaStatus)]
#[derive(Debug, Clone)]
pub struct Status {
    /// Where the Workspace the reading was made of is rooted, normalised.
    ///
    /// The paths reported here are relative to it, and a caller that has paths of its own, a listing,
    /// which names files the way the system does, needs to know what they are relative to before it can
    /// ask about one.
    root: PathBuf,

    /// Paths the Layout names that the tree does not hold.
    pub lost: Vec<String>,

    /// Paths the tree holds that the Layout does not name.
    pub untagged: Vec<String>,

    /// Paths the tree holds, the Layout does not name, and the ignore rules govern.
    ///
    /// They are held apart from [`untagged`](Self::untagged) rather than dropped, so that a reader
    /// which wants to show what the rules cover, a window switching them on, has the list to
    /// show. A rule is not written against a path the Layout names, and a move the reading found is
    /// not the rules' to hide, so neither is here.
    pub ignored: Vec<String>,

    /// Paths that changed where they were, including the destinations of moves that were also
    /// edited, and never the ones another account holds.
    pub modified: Vec<String>,

    /// Paths that moved.
    pub renamed: Vec<Rename>,

    /// Paths the fetched copy of the Vault's Layout says another account holds.
    pub unowned: Vec<String>,

    /// Paths the fetched copy of the Vault's Layout leaves unheld, which changed here.
    ///
    /// They are the changes this side may have once it claims them, so the thing to do about one is
    /// `rola hold` rather than asking whoever holds it: nobody does. They are kept out of
    /// [`modified`](Self::modified) for the same reason [`unowned`](Self::unowned) is, since what is
    /// recorded before the claim would be recorded by an account the entry is not held for.
    pub unclaimed: Vec<String>,

    /// Files a variant is waiting to be joined into, and the variant waiting.
    pub merging: Vec<Merge>,

    /// Merges that cannot go on, one reason each.
    pub broken: Vec<Broken>,

    /// Paths whose content changed while the version recorded for them is not the one upstream is at.
    ///
    /// These are the changes based on a version the other side has moved past, behind, or apart from
    /// it, so what is recorded here would be based on something the Vault does not have. It is a subset
    /// of [`modified`](Self::modified), and a path is in it only when the index could say how the two
    /// versions stand: a version this side never had is not a base known to be wrong.
    pub wrong_base: Vec<String>,

    /// Every path this Layout records a version for, and how that version stands beside the one the
    /// fetched copy of the Vault's Layout records.
    ///
    /// It is what the two sides being in step or not is read from, which is not the same question as
    /// whether a change is based on something wrong: a path that is ahead is ordinary work the other side
    /// has not been told of, and one that is behind is work it has not been given.
    ///
    /// A path either side names without a version is not here, nothing was ever recorded for it, so there
    /// is nothing to stand beside anything. A path this side records and upstream does not name is ahead:
    /// the other side has never been told of it, so a sync would send it. A reading
    /// made without the copy, the index or a runtime has nothing here, since the walk is what answers it.
    ///
    /// The distance is not always there: the version the Vault records is ordinarily one this side never
    /// fetched, so a path that is behind upstream is a standing with a direction and no count, see
    /// [`base::compare`].
    standing: Vec<(String, base::Standing)>,
}

/// What a reading of the work is asked to do besides saying how it stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusReadOptions {
    /// Whether the verified file stamps and digests the reading found are written to the
    /// Workspace's analysis cache.
    ///
    /// It is off by default: a reading answers a question, and one that changed what the next
    /// reading starts from would make the same tree answer differently depending on who asked. A
    /// caller that wants the next reading to skip re-reading unchanged files turns it on, which is
    /// what `rola status` does unless it is given `--no-cache`.
    pub cache: bool,
}

impl Status {
    /// Reads how the tree a Workspace holds stands beside `layout`, writing nothing.
    ///
    /// It is [`read_with`](Self::read_with) with the cache left untouched: what the reading
    /// verified is not written down for the next one.
    ///
    /// `me` is the account the reading is made as, which is what tells a change of this account's
    /// from one that is not its to make; a reading with no account bound counts every content
    /// change as its own, since there is nothing to say otherwise. `index` is the version control
    /// index, which is what a variant file that moved is found again by, and what tells a version
    /// that is ahead of upstream from one that is behind; without one the merge records are still
    /// read and say what they can, and no base is called wrong.
    ///
    /// `rules` is the Workspace's ignore rule set: a path it ignores is one the tree did not gain,
    /// as far as this reading says. What the Layout already names is not the rules' to hide, see
    /// [`tree_diff`] for the exact jurisdiction.
    ///
    /// # Errors
    ///
    /// Returns [`StatusError::Tree`] when the tree cannot be read against the Layout, a Layout
    /// that cannot be read back, or a tree that cannot be walked, and [`StatusError::Layout`] when
    /// an account is bound and a fetched copy of the Vault's Layout that is there cannot be read.
    pub fn read(
        workspace: &Workspace,
        layout: &Layout,
        me: Option<&str>,
        index: Option<&VCSIndex>,
        rules: &IgnoreRuleSet,
    ) -> Result<Self, StatusError> {
        Self::read_with(
            workspace,
            layout,
            me,
            index,
            rules,
            StatusReadOptions::default(),
        )
    }

    /// Reads how the tree a Workspace holds stands beside `layout`, as `options` says.
    ///
    /// `me`, `index` and `rules` are read the way [`read`](Self::read) reads them. The fetched copy
    /// of the Vault's Layout is opened once for the whole reading: the ownership split and the
    /// standing both ask that one copy, and the wrong base is filtered from the standing rather
    /// than walked again.
    ///
    /// With [`StatusReadOptions::cache`] on, the reading writes down the stamps and digests it
    /// verified, both for the tracked files and for the gains, so the next reading does not read
    /// the same bytes again. With it off, nothing is written.
    ///
    /// # Errors
    ///
    /// Returns [`StatusError::Tree`] when the tree cannot be read against the Layout, a Layout
    /// that cannot be read back, a tree that cannot be walked, or the cache cannot be written when
    /// it was asked for, and [`StatusError::Layout`] when an account is bound and a fetched copy of
    /// the Vault's Layout that is there cannot be read.
    pub fn read_with(
        workspace: &Workspace,
        layout: &Layout,
        me: Option<&str>,
        index: Option<&VCSIndex>,
        rules: &IgnoreRuleSet,
        options: StatusReadOptions,
    ) -> Result<Self, StatusError> {
        let root = workspace.get_root();
        let diff = if options.cache {
            tree_diff_remembering(layout, workspace, DEFAULT_ALIKE, rules)?
        } else {
            tree_diff(layout, workspace, DEFAULT_ALIKE, rules)?
        };

        // What is not this account's to change is read before anything is said, and kept out of the
        // content changes: a reader that took them as its own work would be reading past the one
        // thing it is not to do.
        let tracked = tracked_vault(workspace);
        // One copy answers the ownership split, the standing and the wrong base. Without an account
        // there is no split to fail, and a copy that will not open is no copy, as it is for the
        // standing; with one, a copy that is there and cannot be read is the failure it has always
        // been for the split. Neither the split nor the standing asks for the copy when there is
        // neither an account nor an index, so it is not opened then.
        let copy = if me.is_some() || index.is_some() {
            match me {
                Some(_) => open_copy(workspace, tracked.as_deref())?,
                None => open_copy(workspace, tracked.as_deref()).ok().flatten(),
            }
        } else {
            None
        };
        let not_mine = split_with_copy(layout, me, &diff, copy.as_ref());
        let kept_out: BTreeSet<&str> = not_mine
            .held
            .iter()
            .chain(&not_mine.unclaimed)
            .map(String::as_str)
            .collect();

        let modified: Vec<LayoutPath> = diff
            .modified
            .iter()
            .filter(|path| !kept_out.contains(path.as_str()))
            .cloned()
            .collect();

        // Which of the moves were edited as well: a move's destination is among the modified when
        // what it holds is not what the Layout agreed with at the path it came from.
        let edited: BTreeSet<&str> = diff.modified.iter().map(LayoutPath::as_str).collect();

        // One runtime for the whole reading, since both the merge records and the base each changed path
        // stands on are read through the index. A runtime that cannot be made is no reading of either:
        // what is left is a reading that says nothing about merges or bases rather than one that fails.
        let runtime = tokio::runtime::Runtime::new().ok();

        let merging = Merging::read(root);
        let (merging, broken, moved) = merging_view(
            &merging,
            layout,
            root,
            index,
            &diff.untagged,
            runtime.as_ref(),
        );

        // A tree is one entry of the work, and a marked directory the Layout does not name is a
        // gain the same way a file is. It is kept in the one list a reader pairs a loss with, so a
        // tree whose id could not be matched can still be connected to where it moved from.
        let mut untagged: Vec<String> = diff
            .untagged
            .iter()
            .filter(|path| !moved.contains(*path))
            .map(LayoutPath::as_str)
            .map(str::to_owned)
            .collect();
        untagged.extend(
            diff.untagged_trees
                .iter()
                .filter(|path| !path.is_root())
                .map(|path| path.as_str().to_owned()),
        );
        untagged.sort_unstable();

        // Where every recorded path stands beside the Vault's own, walked through one shared memory of the
        // versions and variants read. A reading without the copy, the index or a runtime has none of them:
        // how two versions stand is not known without the chain, and a reading that guessed would be
        // saying something it does not hold.
        let standing = match (index, runtime.as_ref(), copy.as_ref()) {
            (Some(index), Some(runtime), Some(copy)) => base::every(layout, copy, index, runtime),
            _ => Vec::new(),
        };
        let wrong_base = wrong_base_of(&standing, &modified);

        Ok(Self {
            root: normalize(workspace.get_root()),
            lost: diff
                .lost
                .iter()
                .map(LayoutPath::as_str)
                .map(str::to_owned)
                .collect(),
            untagged,
            ignored: diff
                .ignored
                .iter()
                .map(LayoutPath::as_str)
                .map(str::to_owned)
                .collect(),
            modified: modified
                .iter()
                .map(LayoutPath::as_str)
                .map(str::to_owned)
                .collect(),
            renamed: diff
                .renamed
                .iter()
                .map(|rename| Rename {
                    from: rename.from.as_str().to_owned(),
                    to: rename.to.as_str().to_owned(),
                    modified: edited.contains(rename.to.as_str()),
                    strong: rename.strong,
                })
                .collect(),
            unowned: not_mine.held,
            unclaimed: not_mine.unclaimed,
            merging,
            broken,
            wrong_base,
            standing: standing
                .into_iter()
                .map(|(path, standing)| (path.as_str().to_owned(), standing))
                .collect(),
        })
    }

    /// How the version recorded for `path` stands beside the one the Vault's copy records.
    ///
    /// The path is one a caller names, as [`state_of`](Self::state_of) takes it, and the answer is
    /// [`Relation::Unknown`] with no distance for a path this reading holds no standing for, one it is not
    /// about, one nothing was ever recorded for, and one the copy could not be read for. A caller that cannot tell
    /// those apart from a path in step is asking for the distance beside it: in step is a distance of zero
    /// and nothing else is. Nor is a distance what a path the Vault is ahead on always has: what the Vault is
    /// at is ordinarily a version this side never fetched, so being behind is answered without one, see
    /// [`Relation::Behind`](crate::base::Relation).
    #[must_use]
    pub fn standing_of(&self, path: &Path) -> (Relation, Option<u64>) {
        let Some(at) = self.named(path) else {
            return (Relation::Unknown, None);
        };

        self.standing
            .iter()
            .find(|(named, _)| named == at.as_str())
            .map_or((Relation::Unknown, None), |(_, standing)| {
                (standing.relation, standing.distance)
            })
    }

    /// Every path a standing was read for, and where that version stands beside the one the Vault's copy
    /// records.
    ///
    /// It is the whole of what [`standing_of`](Self::standing_of) answers one path at a time, in the order the
    /// reading made it, for a caller that wants the picture of the whole work rather than one file: what a
    /// listing shows one cell for is what this is the source of.
    #[must_use]
    pub fn standings(&self) -> &[(String, base::Standing)] {
        &self.standing
    }

    /// What the reading says about the entry at `path`, in one word.
    ///
    /// The path is one a caller names (a file of a listing, an entry of a table, as the system spells it)
    /// and what the reading names is a path relative to the Workspace it was made of, so the root is what
    /// joins the two: a path outside it is nothing this reading is about.
    ///
    /// The answer is the state a reader acts on first when a path is more than one of them at once: a change
    /// that must not be recorded comes before a merge waiting to be joined, which comes before a path the
    /// tree has lost, which comes before one the Layout does not name, which comes before a move, a move is
    /// a disagreement about where a file is, and that is read before what its content came to, which comes
    /// before a change of this account's own.
    #[must_use]
    pub fn state_of(&self, path: &Path) -> PathState {
        let Some(at) = self.named(path) else {
            return PathState::Unknown;
        };
        let at = at.as_str();

        if self.unowned.iter().any(|path| path == at)
            || self.unclaimed.iter().any(|path| path == at)
            || self.wrong_base.iter().any(|path| path == at)
        {
            return PathState::Wrong;
        }

        if self.merging.iter().any(|merge| merge.target == at) {
            return PathState::Merging;
        }

        if self.lost.iter().any(|path| path == at)
            || self.renamed.iter().any(|rename| rename.from == at)
        {
            return PathState::Lost;
        }

        if self.untagged.iter().any(|path| path == at) {
            return PathState::Untagged;
        }

        if let Some(rename) = self.renamed.iter().find(|rename| rename.to == at) {
            return if rename.strong {
                PathState::Renamed
            } else {
                PathState::RenamedLikely
            };
        }

        if self.modified.iter().any(|path| path == at) {
            return PathState::Modified;
        }

        PathState::Unknown
    }

    /// Where the Workspace the reading was made of is rooted.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path as the reading names it, or nothing when the reading is about no such path.
    ///
    /// Normalised on both sides, so a path spelled with a `.` or a `..`, or reached through the Workspace's
    /// own root, is the same place rather than a second one, the same way the Vault's copy is asked about a
    /// path, and for the same reason.
    fn named(&self, path: &Path) -> Option<LayoutPath> {
        let path = normalize(path);
        let relative = path.strip_prefix(&self.root).ok()?;

        LayoutPath::from_relative(relative).ok()
    }
}

#[cfg(test)]
mod ffi_tests {
    use std::path::PathBuf;

    use crate::PathState;
    use crate::base::{Relation, Standing as BaseStanding};
    use crate::ffi::{BrokenKind, Standing as FfiStanding};

    use super::{Broken, Merge, Rename, Status};

    fn status() -> Status {
        Status {
            root: PathBuf::from("/ws"),
            lost: vec!["lost".to_owned()],
            untagged: vec!["untagged".to_owned()],
            ignored: vec!["ignored".to_owned()],
            modified: vec!["modified".to_owned()],
            renamed: vec![Rename {
                from: "from".to_owned(),
                to: "to".to_owned(),
                modified: true,
                strong: true,
            }],
            unowned: vec!["unowned".to_owned()],
            unclaimed: vec!["unclaimed".to_owned()],
            merging: vec![Merge {
                target: "target".to_owned(),
                variant: "variant".to_owned(),
                path: "path".to_owned(),
                moved: Some("moved".to_owned()),
            }],
            broken: vec![Broken::NoTarget {
                variant: "variant".to_owned(),
            }],
            wrong_base: vec!["wrong".to_owned()],
            standing: vec![(
                "path".to_owned(),
                BaseStanding {
                    relation: Relation::Same,
                    distance: Some(0),
                },
            )],
        }
    }

    #[test]
    fn the_lists_answer_what_they_hold_and_nothing_past_the_end() {
        let status = status();

        assert_eq!(status.lost_count(), 1);
        assert_eq!(status.lost_at(0), "lost");
        assert_eq!(status.lost_at(1), "");
        assert_eq!(status.untagged_count(), 1);
        assert_eq!(status.untagged_at(0), "untagged");
        assert_eq!(status.untagged_at(1), "");
        assert_eq!(status.ignored_count(), 1);
        assert_eq!(status.ignored_at(0), "ignored");
        assert_eq!(status.ignored_at(1), "");
        assert_eq!(status.modified_count(), 1);
        assert_eq!(status.modified_at(0), "modified");
        assert_eq!(status.modified_at(1), "");
        assert_eq!(status.wrong_base_count(), 1);
        assert_eq!(status.wrong_base_at(0), "wrong");
        assert_eq!(status.wrong_base_at(1), "");
        assert_eq!(status.unowned_count(), 1);
        assert_eq!(status.unowned_at(0), "unowned");
        assert_eq!(status.unowned_at(1), "");
        assert_eq!(status.root_string(), "/ws");
    }

    #[test]
    fn a_rename_and_a_merge_answer_their_parts() {
        let status = status();

        assert_eq!(status.renamed_count(), 1);
        assert_eq!(status.renamed_from(0), "from");
        assert_eq!(status.renamed_to(0), "to");
        assert!(status.renamed_modified(0));
        assert!(status.renamed_strong(0));
        assert_eq!(status.renamed_from(1), "");

        assert_eq!(status.merging_count(), 1);
        assert_eq!(status.merging_target(0), "target");
        assert_eq!(status.merging_variant(0), "variant");
        assert_eq!(status.merging_path(0), "path");
        assert_eq!(status.merging_moved(0), "moved");
        assert_eq!(status.merging_moved(1), "");
    }

    #[test]
    fn a_broken_merge_says_why_and_what_it_is_about() {
        let status = status();

        assert_eq!(status.broken_count(), 1);
        assert_eq!(status.broken_kind(0), BrokenKind::NoTarget);
        assert_eq!(status.broken_kind(1), BrokenKind::None);
        assert_eq!(status.broken_what(0), "variant");
        assert_eq!(status.broken_what(1), "");
        assert_eq!(status.broken_target(0), "");
        assert_eq!(status.broken_target(1), "");
    }

    #[test]
    fn a_path_is_answered_by_state_and_standing() {
        let status = status();
        let path = PathBuf::from("/ws/path");

        assert_eq!(status.state(&path), PathState::Unknown);
        assert_eq!(status.standing(&path), FfiStanding::Same);
        assert_eq!(status.standing_distance(&path), 0);

        assert_eq!(status.standing_count(), 1);
        assert_eq!(status.standing_path(0), "path");
        assert_eq!(status.standing_path(1), "");
        assert_eq!(status.standing_relation_at(0), FfiStanding::Same);
        assert_eq!(status.standing_relation_at(1), FfiStanding::Unknown);

        let unknown = PathBuf::from("/elsewhere");
        assert_eq!(status.state(&unknown), PathState::Unknown);
        assert_eq!(status.standing(&unknown), FfiStanding::Unknown);
        assert_eq!(status.standing_distance(&unknown), -1);
    }
}

/// The changed paths whose version is behind or apart from the one upstream is at.
///
/// It is filtered from the standings the reading already walked rather than walking the chains a
/// second time: the relation a path has to upstream is the same answer whichever question asks
/// for it. Nothing is answered without all three of the copy, the index and a runtime: a base is
/// called wrong only when the two versions are there to be compared and the chain is there to walk.
fn wrong_base_of(
    standing: &[(LayoutPath, base::Standing)],
    modified: &[LayoutPath],
) -> Vec<String> {
    if modified.is_empty() {
        return Vec::new();
    }

    let wrong: BTreeSet<&str> = standing
        .iter()
        .filter(|(_, standing)| matches!(standing.relation, Relation::Behind | Relation::Apart))
        .map(|(path, _)| path.as_str())
        .collect();

    modified
        .iter()
        .filter(|path| wrong.contains(path.as_str()))
        .map(|path| path.as_str().to_owned())
        .collect()
}

/// What a reading of the tree failed with.
#[derive(Debug)]
pub enum StatusError {
    /// The tree could not be read against the Layout.
    Tree(TreeDiffError),

    /// The fetched copy of the Vault's Layout could not be read.
    Layout(LayoutError),
}

impl fmt::Display for StatusError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tree(error) => write!(formatter, "{error}"),
            Self::Layout(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for StatusError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tree(error) => Some(error),
            Self::Layout(error) => Some(error),
        }
    }
}

impl From<TreeDiffError> for StatusError {
    fn from(error: TreeDiffError) -> Self {
        Self::Tree(error)
    }
}

impl From<LayoutError> for StatusError {
    fn from(error: LayoutError) -> Self {
        Self::Layout(error)
    }
}

/// What the merge records say, read against the Layout, the tree and the index.
///
/// A record is a merge only while all of it stands: the target is still named, the variant file is
/// still there, or is found again where a move put it, the index still holds the variant and the
/// file still holds that variant's content. One that does not stand is answered as the reason it
/// does not.
///
/// The paths the variant files were found at are handed back with it, so a reading that was told to
/// leave variant files out can leave these out too.
fn merging_view(
    merging: &Merging,
    layout: &Layout,
    root: &Path,
    index: Option<&VCSIndex>,
    untagged: &[LayoutPath],
    runtime: Option<&tokio::runtime::Runtime>,
) -> (Vec<Merge>, Vec<Broken>, BTreeSet<LayoutPath>) {
    let Some(runtime) = runtime else {
        return (Vec::new(), Vec::new(), BTreeSet::new());
    };

    let moves = variant_moves(merging, layout, root, index, runtime, untagged);
    let mut waiting = Vec::new();
    let mut broken = Vec::new();
    let mut claimed = BTreeSet::new();

    for pending in merging.iter() {
        // A file that moved is not one to report as gone: the record still stands, and what is to be
        // confirmed is where the file now lies.
        if let Some(moved) = moves.iter().find(|moved| moved.target == pending.target())
            && let Some(target) = layout.path_of(pending.target())
        {
            claimed.insert(moved.to.clone());
            waiting.push(Merge {
                target: target.as_str().to_owned(),
                variant: hex(pending.variant()),
                path: moved.from.as_str().to_owned(),
                moved: Some(moved.to.as_str().to_owned()),
            });

            continue;
        }

        match merging_item(merging, layout, root, index, runtime, pending) {
            Ok(item) => waiting.push(item),
            Err(cause) => broken.push(cause),
        }
    }

    (waiting, broken, claimed)
}

/// One record of the merge in progress, read as a merge that can go on or as why it cannot.
fn merging_item(
    merging: &Merging,
    layout: &Layout,
    root: &Path,
    index: Option<&VCSIndex>,
    runtime: &tokio::runtime::Runtime,
    pending: &Pending,
) -> Result<Merge, Broken> {
    let variant = hex(pending.variant());

    let Some(target) = layout.path_of(pending.target()) else {
        return Err(Broken::NoTarget { variant });
    };
    let target = target.as_str().to_owned();

    let Some(named) = merging.variant_path(layout, pending) else {
        return Err(Broken::NoPlace { variant, target });
    };
    let path = named.as_str().to_owned();

    let disk = root.join(named.to_path_buf());
    if !disk.is_file() {
        return Err(Broken::FileGone {
            target,
            path,
            variant,
        });
    }

    let Some(index) = index else {
        return Err(Broken::NoIndex {
            target,
            path,
            variant,
        });
    };
    let Some(joined) = base::read_variant(index, runtime, pending.variant()) else {
        return Err(Broken::NoVariant { variant, target });
    };

    let Ok(entry) = entry_of(&disk) else {
        return Err(Broken::Unreadable {
            target,
            path,
            variant,
        });
    };
    if entry.digest() != *joined.storage_hash() {
        return Err(Broken::Changed {
            target,
            path,
            variant,
        });
    }

    Ok(Merge {
        target,
        variant,
        path,
        moved: None,
    })
}

/// The hex a hash is named by.
fn hex(digest: &[u8; 32]) -> String {
    Key::new(*digest).hex()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::sleep;
    use std::time::Duration;

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{EntryKind, Layout, LayoutPath, MutableData};
    use rorolala_utils_constants::VAULT_LAYOUT_NAME;
    use rorolala_utils_location::Locate as _;
    use rorolala_workspace::Workspace;
    use rorolala_workspace_analyze::{cache_path, remember_moved, tree_diff_remembering};
    use uuid::Uuid;

    use super::{PathState, Status, StatusError, StatusReadOptions};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-status-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);

        dir
    }

    /// A Workspace in a directory of its own, working in one Layout.
    fn workspace(label: &str) -> (PathBuf, Workspace) {
        let dir = scratch(label);

        Workspace::create(&dir).unwrap();
        let workspace = Workspace::locate(&dir).unwrap();

        (dir, workspace)
    }

    /// The Layout a Workspace works in.
    fn working(workspace: &Workspace) -> Layout {
        workspace.layout().unwrap()
    }

    /// Makes the Layout name `text`, under an id of its own and with a version.
    fn track(workspace: &Workspace, id: u128, text: &str) {
        let layout = working(workspace);
        layout
            .create_entry(
                Uuid::from_u128(id),
                MutableData::new(None, [1; 32], "first".to_owned()),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(text).unwrap(), Uuid::from_u128(id))
            .unwrap();
    }

    /// Makes `layout` name `text` for `id`, at `version`, held by `owner`.
    fn name(layout: &Layout, id: u128, text: &str, version: [u8; 32], owner: Option<&str>) {
        layout
            .create_entry(
                Uuid::from_u128(id),
                MutableData::new(owner.map(str::to_owned), version, String::new()),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(text).unwrap(), Uuid::from_u128(id))
            .unwrap();
    }

    /// Reads a Workspace's work as a run with no account bound and no index.
    fn read(workspace: &Workspace) -> Status {
        Status::read(
            workspace,
            &working(workspace),
            None,
            None,
            &IgnoreRuleSet::empty(),
        )
        .unwrap()
    }

    /// Writes down the reading a write flow would leave, so a later reading can tell a move.
    ///
    /// `Status::read` no longer writes the cache; a test that wants the next reading to recognise a
    /// move primes it the way `track` or `checkout` does.
    fn remember(workspace: &Workspace) {
        tree_diff_remembering(&working(workspace), workspace, 0.5, &IgnoreRuleSet::empty())
            .unwrap();
    }

    /// Makes the Layout name `text` as a tree entry.
    fn track_tree(workspace: &Workspace, id: u128, text: &str) {
        let layout = working(workspace);
        layout
            .create_entry(
                Uuid::from_u128(id),
                MutableData::new(None, [1; 32], String::new()).with_kind(EntryKind::Tree),
            )
            .unwrap();
        layout
            .create_path(&LayoutPath::new(text).unwrap(), Uuid::from_u128(id))
            .unwrap();
    }

    /// What a reading says about a tree that holds what the Layout names.
    #[test]
    fn a_tree_holding_what_the_layout_names_has_nothing_to_say() {
        let (dir, workspace) = workspace("clean");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"kept").unwrap();

        let status = read(&workspace);

        assert_eq!(status.lost, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.untagged, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.modified, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.renamed, Vec::new(), "{status:?}");
        assert_eq!(status.merging, Vec::new(), "{status:?}");
        assert_eq!(status.broken, Vec::new(), "{status:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// What the Layout names and the tree does not hold is lost, and what the tree holds and the
    /// Layout does not name is untagged.
    #[test]
    fn what_is_gone_is_lost_and_what_appeared_is_untagged() {
        let (dir, workspace) = workspace("structural");
        track(&workspace, 1, "kept.txt");
        track(&workspace, 2, "gone.txt");
        fs::write(dir.join("kept.txt"), b"kept").unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();

        let status = read(&workspace);

        assert_eq!(status.lost, vec!["gone.txt".to_owned()], "{status:?}");
        assert_eq!(status.untagged, vec!["new.txt".to_owned()], "{status:?}");
        assert_eq!(status.modified, Vec::<String>::new(), "{status:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// What the ignore rules govern is held apart from what the tree gained rather than shown as
    /// work, and the reading still carries it for a reader that wants to show it.
    #[test]
    fn a_gain_the_ignore_rules_govern_is_held_apart() {
        let (dir, workspace) = workspace("ignored");
        let rules_dir = dir.join(".rola/info/ignore");
        fs::create_dir_all(&rules_dir).unwrap();
        fs::write(rules_dir.join("default"), "*.mb\n").unwrap();

        fs::write(dir.join("scratch.mb"), b"scratch").unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();

        let rules = IgnoreRuleSet::load(&rules_dir, &dir).unwrap();
        let status = Status::read(&workspace, &working(&workspace), None, None, &rules).unwrap();

        assert_eq!(status.untagged, vec!["new.txt".to_owned()], "{status:?}");
        assert_eq!(status.ignored, vec!["scratch.mb".to_owned()], "{status:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// What changed where it was is a content change, which is what `rola track` records, and the
    /// first reading of a file is what it agrees with, so a change is only a change after one.
    #[test]
    fn what_changed_where_it_was_is_a_content_change() {
        let (dir, workspace) = workspace("modified");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"before\n").unwrap();

        remember(&workspace);

        assert_eq!(read(&workspace).modified, Vec::<String>::new());

        // Long enough that the change is a change in time as well as in content.
        sleep(Duration::from_millis(20));
        fs::write(dir.join("kept.txt"), b"after\n").unwrap();

        assert_eq!(read(&workspace).modified, vec!["kept.txt".to_owned()]);

        // A reading with no index has no chain to walk, so no base is called wrong: what cannot be
        // judged is left unjudged rather than guessed at.
        assert_eq!(read(&workspace).wrong_base, Vec::<String>::new());

        let _ = fs::remove_dir_all(&dir);
    }

    /// A reading leaves the cache alone unless it is asked to write it, and one asked to writes it.
    #[test]
    fn a_reading_writes_the_cache_only_when_asked() {
        let (dir, workspace) = workspace("cache-option");
        track(&workspace, 1, "kept.txt");
        fs::write(dir.join("kept.txt"), b"kept").unwrap();
        let layout = working(&workspace);
        let cache = cache_path(workspace.get_root(), &layout);

        let status =
            Status::read(&workspace, &layout, None, None, &IgnoreRuleSet::empty()).unwrap();
        assert_eq!(status.modified, Vec::<String>::new());
        assert!(!cache.exists(), "a read-only reading wrote the cache");

        let status = Status::read_with(
            &workspace,
            &layout,
            None,
            None,
            &IgnoreRuleSet::empty(),
            StatusReadOptions::default(),
        )
        .unwrap();
        assert_eq!(status.modified, Vec::<String>::new());
        assert!(
            !cache.exists(),
            "a reading with caching off wrote the cache"
        );

        let status = Status::read_with(
            &workspace,
            &layout,
            None,
            None,
            &IgnoreRuleSet::empty(),
            StatusReadOptions { cache: true },
        )
        .unwrap();
        assert_eq!(status.modified, Vec::<String>::new());
        assert!(cache.exists(), "a reading with caching on wrote no cache");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A fetched copy that is there and cannot be read fails a reading bound to an account, while a
    /// reading that asks no ownership question leaves the broken copy as no copy.
    #[test]
    fn an_unreadable_copy_fails_only_a_reading_with_an_account() {
        let (dir, workspace) = workspace("unreadable-copy");
        workspace.set_layout_track("vault").unwrap();
        track(&workspace, 1, "hero.txt");
        fs::write(dir.join("hero.txt"), b"before\n").unwrap();
        remember(&workspace);

        sleep(Duration::from_millis(20));
        fs::write(dir.join("hero.txt"), b"after\n").unwrap();

        // A copy that is there but states a model version this build cannot read. A legacy container
        // is one holding the first log, which is what makes it a copy a reader opens.
        let copy_dir = workspace.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).unwrap();
        fs::write(copy_dir.join("log-0.wal"), b"").unwrap();
        fs::write(copy_dir.join("model-version"), "999\n").unwrap();

        let index = rorolala_vcs::VCSIndex::create(dir.join(".rola/index"));
        let refused = Status::read_with(
            &workspace,
            &working(&workspace),
            Some("bob"),
            Some(&index),
            &IgnoreRuleSet::empty(),
            StatusReadOptions::default(),
        )
        .err();
        assert!(
            matches!(refused, Some(StatusError::Layout(_))),
            "{refused:?}"
        );

        let reading = Status::read_with(
            &workspace,
            &working(&workspace),
            None,
            Some(&index),
            &IgnoreRuleSet::empty(),
            StatusReadOptions::default(),
        )
        .unwrap();
        assert_eq!(reading.modified, vec!["hero.txt".to_owned()]);
        assert!(reading.standings().is_empty(), "{reading:?}");
        assert_eq!(reading.wrong_base, Vec::<String>::new());

        let _ = fs::remove_dir_all(&dir);
    }

    /// A reading that writes its cache answers the standings and wrong base the walks do, opens the
    /// fetched copy once and walks the standing once.
    #[test]
    fn a_cached_reading_records_the_cache_and_walks_once() {
        let (dir, workspace) = workspace("cached-standing");
        workspace.set_layout_track("vault").unwrap();
        let copy_dir = workspace.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).unwrap();
        let copy = Layout::open(&copy_dir).unwrap();
        let layout = working(&workspace);

        // Two paths whose local version is not the one upstream records, the ordinary shape of
        // being behind that a reading cannot put a distance on; and one the two sides agree on.
        name(&layout, 1, "one.txt", [2; 32], Some("bob"));
        name(&copy, 1, "one.txt", [3; 32], Some("bob"));
        name(&layout, 2, "two.txt", [2; 32], Some("bob"));
        name(&copy, 2, "two.txt", [3; 32], Some("bob"));
        name(&layout, 3, "same.txt", [9; 32], Some("bob"));
        name(&copy, 3, "same.txt", [9; 32], Some("bob"));

        fs::write(dir.join("one.txt"), b"before\n").unwrap();
        fs::write(dir.join("two.txt"), b"before\n").unwrap();
        fs::write(dir.join("same.txt"), b"before\n").unwrap();
        remember(&workspace);

        let index = rorolala_vcs::VCSIndex::create(dir.join(".rola/index"));
        let runtime = tokio::runtime::Runtime::new().unwrap();

        // Nothing changed yet, so no path has a wrong base however far behind its version stands.
        let clean = Status::read(
            &workspace,
            &layout,
            Some("bob"),
            Some(&index),
            &IgnoreRuleSet::empty(),
        )
        .unwrap();
        assert_eq!(clean.modified, Vec::<String>::new());
        assert_eq!(clean.wrong_base, Vec::<String>::new());
        assert_eq!(clean.standings().len(), 3, "{clean:?}");

        sleep(Duration::from_millis(20));
        fs::write(dir.join("one.txt"), b"after\n").unwrap();
        fs::write(dir.join("two.txt"), b"after too\n").unwrap();

        let expected_standing = crate::base::every(&layout, &copy, &index, &runtime);
        let changed = vec![
            LayoutPath::new("one.txt").unwrap(),
            LayoutPath::new("two.txt").unwrap(),
        ];
        let expected_wrong = crate::base::wrong_base(&layout, &copy, &index, &runtime, &changed);

        crate::ownership::counted::reset();
        crate::base::counted::reset();
        let status = Status::read_with(
            &workspace,
            &layout,
            Some("bob"),
            Some(&index),
            &IgnoreRuleSet::empty(),
            StatusReadOptions { cache: true },
        )
        .unwrap();

        // What was answered is what every walk and the old wrong-base filter answer.
        let standing: Vec<(String, crate::base::Standing)> = expected_standing
            .iter()
            .map(|(path, standing)| (path.as_str().to_owned(), *standing))
            .collect();
        assert_eq!(status.standings(), standing.as_slice());
        assert_eq!(
            status.wrong_base,
            vec!["one.txt".to_owned(), "two.txt".to_owned()]
        );
        assert_eq!(status.wrong_base, expected_wrong);
        assert_eq!(
            status.modified,
            vec!["one.txt".to_owned(), "two.txt".to_owned()]
        );

        // One copy was opened, one standing walk was made, and the three paths were compared once
        // each; the two paths that share a pair of versions paid for one reading of them.
        assert_eq!(crate::ownership::counted::opens(), 1);
        assert_eq!(crate::base::counted::every(), 1);
        assert_eq!(crate::base::counted::compare(), 3);
        assert_eq!(crate::base::counted::reads(), 2);

        // What was written down kept the disagreement: the same two paths still read as changed and
        // still based on a version upstream has moved past.
        let again = Status::read(
            &workspace,
            &layout,
            Some("bob"),
            Some(&index),
            &IgnoreRuleSet::empty(),
        )
        .unwrap();
        assert_eq!(
            again.modified,
            vec!["one.txt".to_owned(), "two.txt".to_owned()]
        );
        assert_eq!(
            again.wrong_base,
            vec!["one.txt".to_owned(), "two.txt".to_owned()]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A file that moved is read as one move rather than as a loss and a gain, which is what makes a
    /// destination something to confirm instead of two separate answers.
    #[test]
    fn a_file_that_moved_is_one_move() {
        let (dir, workspace) = workspace("moved");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"the same content\n").unwrap();

        remember(&workspace);

        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();

        let status = read(&workspace);

        assert_eq!(status.renamed.len(), 1, "{status:?}");
        assert_eq!(status.renamed[0].from, "a.txt");
        assert_eq!(status.renamed[0].to, "b.txt");
        assert!(status.renamed[0].strong);
        assert_eq!(status.lost, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.untagged, Vec::<String>::new(), "{status:?}");

        let _ = fs::remove_dir_all(&dir);
    }

    /// A tree that moved with its id is one move, and its destination is answered where it now sits.
    #[test]
    fn a_tree_that_moved_with_its_id_is_one_move() {
        let (dir, workspace) = workspace("tree-moved");
        track_tree(&workspace, 1, "main");
        fs::create_dir_all(dir.join("main").join(".rola-tree")).unwrap();
        fs::write(
            dir.join("main").join(".rola-tree").join("id"),
            Uuid::from_u128(1).to_string(),
        )
        .unwrap();

        fs::create_dir_all(dir.join("archive")).unwrap();
        fs::rename(dir.join("main"), dir.join("archive").join("main")).unwrap();

        let status = read(&workspace);

        assert_eq!(status.renamed.len(), 1, "{status:?}");
        assert_eq!(status.renamed[0].from, "main");
        assert_eq!(status.renamed[0].to, "archive/main");
        assert!(status.renamed[0].strong);
        assert_eq!(status.lost, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.untagged, Vec::<String>::new(), "{status:?}");
        assert_eq!(
            status.state_of(&dir.join("archive/main")),
            PathState::Renamed
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A marked directory the Layout does not name is a gain of the work, the same way a file is.
    #[test]
    fn a_tree_the_layout_does_not_name_is_untagged() {
        let (dir, workspace) = workspace("tree-gain");
        fs::create_dir_all(dir.join("main").join(".rola-tree")).unwrap();

        let status = read(&workspace);

        assert_eq!(status.untagged, vec!["main".to_owned()], "{status:?}");
        assert_eq!(status.state_of(&dir.join("main")), PathState::Untagged);

        let _ = fs::remove_dir_all(&dir);
    }

    /// What a reading says about one path, which is the one question a listing beside a name asks.
    #[test]
    fn a_path_is_answered_by_the_state_a_reader_acts_on_first() {
        let (dir, workspace) = workspace("states");
        track(&workspace, 1, "kept.txt");
        track(&workspace, 2, "gone.txt");
        fs::write(dir.join("kept.txt"), b"before\n").unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();

        let status = read(&workspace);

        // What the tree holds and the Layout does not name, and what the Layout names and the tree has lost
        //, the second of which a listing never asks about, and a caller that does is told what became of it.
        assert_eq!(status.state_of(&dir.join("new.txt")), PathState::Untagged);
        assert_eq!(status.state_of(&dir.join("gone.txt")), PathState::Lost);

        // A path spelled through the root is the same place, which is what makes a listing's paths, named
        // the way the system names them, answerable at all.
        assert_eq!(
            status.state_of(&dir.join(".").join("new.txt")),
            PathState::Untagged
        );

        // Nothing is said about a file the reading has nothing to say about, about a place rather than a
        // file, or about a path outside the Workspace.
        assert_eq!(status.state_of(&dir.join("kept.txt")), PathState::Unknown);
        assert_eq!(status.state_of(&dir), PathState::Unknown);
        assert_eq!(
            status.state_of(&dir.join("..").join("outside.txt")),
            PathState::Unknown
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A file that moved is answered where it now sits, and where it was is a path the tree has lost.
    #[test]
    fn a_moved_file_is_answered_where_it_now_sits() {
        let (dir, workspace) = workspace("states-moved");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"the same content\n").unwrap();

        remember(&workspace);

        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();

        let status = read(&workspace);

        assert_eq!(status.state_of(&dir.join("b.txt")), PathState::Renamed);
        assert_eq!(status.state_of(&dir.join("a.txt")), PathState::Lost);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path another account holds is wrong before it is a change of content at all.
    #[test]
    fn a_path_another_account_holds_is_wrong_before_it_is_changed() {
        let (dir, workspace) = workspace("states-held");
        track(&workspace, 1, "hero.psd");
        workspace.set_layout_track("vault").unwrap();

        // The copy says somebody else holds the entry, which is what makes changing it wrong. It is kept the way a
        // fetch for a Workspace of this age keeps one, which a reader still reads.
        let copy_dir = workspace.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).unwrap();
        let copy = Layout::open(&copy_dir).unwrap();
        copy.create_entry(
            Uuid::from_u128(1),
            MutableData::new(Some("alice".to_owned()), [1; 32], String::new()),
        )
        .unwrap();

        fs::write(dir.join("hero.psd"), b"before\n").unwrap();
        remember(&workspace);

        sleep(Duration::from_millis(20));
        fs::write(dir.join("hero.psd"), b"after\n").unwrap();

        let status = Status::read(
            &workspace,
            &working(&workspace),
            Some("bob"),
            None,
            &IgnoreRuleSet::empty(),
        )
        .unwrap();

        assert_eq!(status.unowned, vec!["hero.psd".to_owned()], "{status:?}");
        assert_eq!(status.modified, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.state_of(&dir.join("hero.psd")), PathState::Wrong);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path nobody holds is wrong as well, and is kept apart from one another account holds.
    #[test]
    fn a_path_nobody_holds_is_unclaimed_and_not_another_accounts() {
        let (dir, workspace) = workspace("states-unclaimed");
        track(&workspace, 1, "hero.psd");
        workspace.set_layout_track("vault").unwrap();

        // The copy names the entry and leaves it unheld, which is a change to claim rather than one to
        // ask somebody about.
        let copy_dir = workspace.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).unwrap();
        let copy = Layout::open(&copy_dir).unwrap();
        copy.create_entry(
            Uuid::from_u128(1),
            MutableData::new(None, [1; 32], String::new()),
        )
        .unwrap();

        fs::write(dir.join("hero.psd"), b"before\n").unwrap();
        remember(&workspace);

        sleep(Duration::from_millis(20));
        fs::write(dir.join("hero.psd"), b"after\n").unwrap();

        let status = Status::read(
            &workspace,
            &working(&workspace),
            Some("bob"),
            None,
            &IgnoreRuleSet::empty(),
        )
        .unwrap();

        assert_eq!(status.unclaimed, vec!["hero.psd".to_owned()], "{status:?}");
        assert_eq!(status.unowned, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.modified, Vec::<String>::new(), "{status:?}");
        assert_eq!(status.state_of(&dir.join("hero.psd")), PathState::Wrong);

        let _ = fs::remove_dir_all(&dir);
    }

    /// A path the fetched copy does not name is ahead: the Vault has never been told of it, so a sync
    /// would send it.
    #[test]
    fn a_path_the_vault_does_not_name_is_ahead() {
        let (dir, workspace) = workspace("ahead-new");
        track(&workspace, 1, "new.txt");
        workspace.set_layout_track("vault").unwrap();

        let copy_dir = workspace.readonly_layouts_dir("vault", VAULT_LAYOUT_NAME);
        fs::create_dir_all(&copy_dir).unwrap();
        let copy = Layout::open(&copy_dir).unwrap();

        let index = rorolala_vcs::VCSIndex::create(dir.join(".rola/index"));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let standings = crate::base::every(&working(&workspace), &copy, &index, &runtime);

        assert_eq!(
            standings,
            vec![(
                LayoutPath::new("new.txt").unwrap(),
                crate::base::Standing {
                    relation: crate::base::Relation::Ahead,
                    distance: None,
                },
            )],
            "{standings:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// A file that was changed and then moved is still a change, wherever it is now.
    ///
    /// What the Layout agrees with is the entry rather than the path it is named at, so a move carries that
    /// agreement with it, which is what `rola fs-ops mv` writes down, since by the time a reading looks, the
    /// path that would tell it is gone. Written down as agreement with what the file holds now, a change made
    /// before a move would be a change no reading reports: what is checked here is the run that hid one.
    #[test]
    fn a_file_that_changed_and_then_moved_is_still_a_change() {
        let (dir, workspace) = workspace("moved-changed");
        track(&workspace, 1, "a.txt");
        fs::write(dir.join("a.txt"), b"before\n").unwrap();

        remember(&workspace);

        sleep(Duration::from_millis(20));
        fs::write(dir.join("a.txt"), b"after\n").unwrap();

        assert_eq!(read(&workspace).modified, vec!["a.txt".to_owned()]);

        // The move: what the file system did, what the Layout says about it, and what the run writes down.
        let from = LayoutPath::new("a.txt").unwrap();
        let to = LayoutPath::new("b.txt").unwrap();
        let layout = working(&workspace);

        fs::rename(dir.join("a.txt"), dir.join("b.txt")).unwrap();
        layout.move_path(&from, &to).unwrap();
        remember_moved(&dir, &layout, &from, &to).unwrap();

        let status = read(&workspace);

        // What changed is still what changed: the path the Layout names is where the file is, so there is no
        // move left to be seen, and the change is the reading's own to report.
        assert_eq!(status.modified, vec!["b.txt".to_owned()], "{status:?}");
        assert_eq!(status.renamed, Vec::new(), "{status:?}");
        assert_eq!(status.state_of(&dir.join("b.txt")), PathState::Modified);

        let _ = fs::remove_dir_all(&dir);
    }
}
