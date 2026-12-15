//! Reading the work a tree holds, as the structure it would be recorded as.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rorolala_layout::LayoutPath;
use rorolala_storage::{Key, StorageSet};
use rorolala_workspace_analyze::{Cache, Entry, FailedPath, Stamp, fingerprint};

use crate::TreeError;
use crate::consts::{CONFLICT_MARK, DATA, MARK};
use crate::node::{MAX_DEPTH, TreeReader};
use crate::rules::TreeRules;
use crate::structure::{EntryRecord, FileMode, TreeEntry, TreeStructure};

/// What one reading of a tree found.
pub struct Scanned {
    /// The work as a structure: the tree version its files would make.
    pub structure: TreeStructure,

    /// What each file looked like, to be kept for the next reading and for a move to be told.
    pub cache: Cache,

    /// Whether `cache` holds anything the cache this reading started from did not.
    pub cache_changed: bool,

    /// Paths the reading could not look at.
    pub failed: Vec<FailedPath>,
}

/// Every path of the tree at `root`, read into the structure its version would hold.
///
/// The reading asks `rules` about each path, and a path the rules ignore is left out even when it
/// is there, unless `include_ignored` says the run wants it. What is under a tree, and the
/// Workspace's own data, are never read: a nested tree is one entry of its own, and a conflict copy
/// is what a merge left behind rather than work.
///
/// `pinned` is the structure whose positions the work is read against directly, without following
/// positions inside a pinned tree; a path it holds as a position is read as one when the work there
/// is the content that position pins, and as a plain file otherwise. A position the work no longer
/// holds the content of is a plain file, which is what says the position was changed and lets a run
/// detach or record it. A reader that can read the store asks [`pinned_positions`] for the positions
/// inside pinned trees too and uses [`scan_positions`].
///
/// A workspace-mode `rules` reads each directory's own rules as the walk enters it; rules loaded
/// ahead of the walk are used as they are.
///
/// A file whose time and length are what the cache holds is not read again; the rest are read, and
/// what was read is the cache a caller writes back. A file that cannot be read is recorded rather
/// than failing the whole reading.
///
/// # Errors
///
/// Returns [`TreeError::Io`] when a rules file of a directory the walk enters cannot be read,
/// [`TreeError::Path`] when a name is not one a tree may hold, and [`TreeError::Conflict`] when two
/// names make one path.
// The walk is one pass over the tree: splitting it would scatter the view of what is control,
// what is ignored and what is work across helpers that each have to restate the rest.
#[allow(clippy::too_many_lines)]
pub fn scan(
    root: &Path,
    rules: &TreeRules,
    previous: &Cache,
    pinned: &TreeStructure,
    include_ignored: bool,
) -> Result<Scanned, TreeError> {
    scan_positions(
        root,
        rules,
        previous,
        &Positions::of_structure(pinned),
        include_ignored,
    )
}

/// The positions a work reading compares against, keyed by tree-root-relative path.
///
/// A position inside a pinned tree is stored at its full path, so the reading can recognise the
/// work there as the position it is before the pinned tree is compared as a whole.
#[derive(Debug, Clone, Default)]
pub struct Positions {
    entries: BTreeMap<String, EntryRecord>,
}

impl Positions {
    /// No positions, for reading plain work.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The positions `structure` holds directly, without following pinned trees.
    #[must_use]
    pub fn of_structure(structure: &TreeStructure) -> Self {
        let entries = structure
            .entries()
            .iter()
            .filter_map(|entry| {
                entry
                    .record()
                    .map(|record| (entry.path().to_owned(), record.clone()))
            })
            .collect();

        Self { entries }
    }

    /// The position at `path`, when one stands there.
    #[must_use]
    pub fn record(&self, path: &str) -> Option<&EntryRecord> {
        self.entries.get(path)
    }
}

/// Every position `structure` holds, positions inside pinned trees at their full paths.
///
/// A position pinning a tree holds another structure, so its positions are read out of the store
/// and added under its path, as deep as the nodes go and no deeper than [`MAX_DEPTH`]. A pinned
/// tree whose nodes cannot be read keeps only the position that pins it, which reads the work under
/// it as ordinary work rather than as the tree.
pub async fn pinned_positions(store: &StorageSet, structure: &TreeStructure) -> Positions {
    let mut positions = Positions::empty();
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
            positions.entries.insert(path.clone(), record.clone());

            if record.is_tree() {
                let projection = *record.projection();
                if ancestors.contains(&projection) || ancestors.len() >= MAX_DEPTH {
                    continue;
                }
                let Ok(inner) = TreeReader::new(store, projection).structure().await else {
                    continue;
                };
                let mut next = ancestors.clone();
                next.push(projection);
                stack.push((path, inner, next));
            }
        }
    }

    positions
}

/// Reads the work at `root` against `positions`, including positions inside pinned trees.
///
/// The reading asks `rules` about each path, and a path the rules ignore is left out even when it
/// is there, unless `include_ignored` says the run wants it. What is under a tree, and the
/// Workspace's own data, are never read: a nested tree is one entry of its own, and a conflict copy
/// is what a merge left behind rather than work.
///
/// A path `positions` holds is read as the position it is when the work there is the content that
/// position pins, and as ordinary work otherwise. A position inside a pinned tree is read before the
/// pinned tree is collapsed into the position that pins it, so a tree target holding positions keeps
/// them when its work is put back.
///
/// A file whose time and length are what the cache holds is not read again; the rest are read, and
/// what was read is the cache a caller writes back. A file that cannot be read is recorded rather
/// than failing the whole reading.
///
/// A workspace-mode `rules` reads each directory's own rules as the walk enters it, so one pass
/// finds both the rules and the work they govern. Rules loaded ahead of the walk are used as they
/// are.
///
/// # Errors
///
/// Returns [`TreeError::Io`] when a rules file of a directory the walk enters cannot be read,
/// [`TreeError::Path`] when a name is not one a tree may hold, and [`TreeError::Conflict`] when two
/// names make one path.
#[allow(clippy::too_many_lines)]
pub fn scan_positions(
    root: &Path,
    rules: &TreeRules,
    previous: &Cache,
    positions: &Positions,
    include_ignored: bool,
) -> Result<Scanned, TreeError> {
    let mut entries: Vec<TreeEntry> = Vec::new();
    let mut cache = Cache::empty();
    let mut failed: Vec<FailedPath> = Vec::new();

    // The positions pinning a tree, whose place the walk reads as an ordinary directory until it is
    // known whether the work under it is that tree.
    let mut pinning: Vec<(String, EntryRecord)> = Vec::new();

    // The tree's own rules in effect for the directory being read, root first. A set loaded ahead
    // of the walk already holds each directory's rules, so the walk adds none here.
    let walking = !include_ignored && rules.walks();
    let mut own: Vec<(String, rorolala_ignore::IgnoreRuleSet)> = Vec::new();
    let mut stack = vec![Step::Enter(root.to_path_buf(), String::new())];

    while let Some(step) = stack.pop() {
        let (directory, prefix) = match step {
            Step::Leave(rules_before) => {
                own.truncate(rules_before);
                continue;
            }
            Step::Enter(directory, prefix) => (directory, prefix),
        };

        // A directory's rules decide its own entries and those below it, so they are read before
        // the entries and taken back once the directory and its subtree are left.
        if walking {
            let rules_before = own.len();
            TreeRules::enter(&directory, &prefix, &mut own)?;
            stack.push(Step::Leave(rules_before));
        }

        let held = match fs::read_dir(&directory) {
            Ok(held) => held,
            Err(error) => {
                failed.push(FailedPath::new(
                    directory.display().to_string(),
                    error.to_string(),
                ));
                continue;
            }
        };

        for entry in held {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    failed.push(FailedPath::new(
                        directory.display().to_string(),
                        error.to_string(),
                    ));
                    continue;
                }
            };

            let Ok(relative) = entry.path().strip_prefix(root).map(Path::to_path_buf) else {
                continue;
            };
            let Some(name) = relative.file_name().and_then(|name| name.to_str()) else {
                failed.push(FailedPath::new(
                    entry.path().display().to_string(),
                    "the name does not read as UTF-8".to_owned(),
                ));
                continue;
            };

            // A name a tree never holds is left out rather than reported: it is what the Workspace
            // and the merge put there, not something a person recorded.
            if name == DATA || name == MARK || name.contains(CONFLICT_MARK) {
                continue;
            }

            let path = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };

            if TreeRules::is_control(&path) {
                continue;
            }

            let disk = entry.path();
            let Ok(kind) = entry.file_type() else {
                failed.push(FailedPath::new(
                    disk.display().to_string(),
                    "its kind cannot be read".to_owned(),
                ));
                continue;
            };

            if kind.is_dir() {
                // A directory that is another tree of its own is not work of this one, and a
                // directory that holds a Workspace is not this Workspace's either.
                if disk.join(MARK).is_dir() || disk.join(DATA).is_dir() {
                    continue;
                }

                if !include_ignored && ignored(rules, &own, &path, true) {
                    continue;
                }

                // A position pinning a tree holds the work of that tree, so the directory is read
                // as one when what it holds is that tree, and as a directory otherwise.
                if let Some(record) = positions.record(&path).filter(|record| record.is_tree()) {
                    pinning.push((path.clone(), record.clone()));
                }

                entries.push(TreeEntry::directory(path.clone()));
                stack.push(Step::Enter(disk, path));
                continue;
            }

            // `.rolaignore` is work like any other file, and it is always read, since it is the file
            // that says what the rest of the rules are.
            let keep = name == crate::consts::IGNORE
                || include_ignored
                || !ignored(rules, &own, &path, false);
            if !keep {
                continue;
            }

            if kind.is_symlink() {
                match fs::read_link(&disk) {
                    Ok(target) => match target.to_str() {
                        Some(target) => {
                            entries.push(TreeEntry::symlink(path, target));
                        }
                        None => failed.push(FailedPath::new(
                            path,
                            "the link's target does not read as UTF-8".to_owned(),
                        )),
                    },
                    Err(error) => failed.push(FailedPath::new(path, error.to_string())),
                }

                continue;
            }

            if !kind.is_file() {
                continue;
            }

            match read_file(&disk, &path, previous, &mut cache) {
                Ok((mode, digest)) => {
                    let key = Key::new(digest);
                    match positions.record(&path) {
                        // The work here is the content the position pins, so the path is the
                        // position it was rather than a file that happens to hold that content.
                        Some(record) if !record.is_tree() && *record.projection() == key => {
                            entries.push(TreeEntry::entry(path, record.clone()));
                        }
                        _ => entries.push(TreeEntry::file(path, mode, key)),
                    }
                }
                Err(error) => failed.push(FailedPath::new(path, error)),
            }
        }
    }

    // The reading is sorted and its directories are made entries of their own by the structure
    // itself, so what comes back is one shape however the filesystem handed the paths over.
    collapse(&mut entries, &pinning);

    let structure = TreeStructure::build(None, entries)?;
    let cache_changed = !cache.same_entries(previous);

    Ok(Scanned {
        structure,
        cache,
        cache_changed,
        failed,
    })
}

/// One step of the walk over a tree's directories.
enum Step {
    /// Read the directory, whose rules are read first when the walk reads them as it goes.
    Enter(PathBuf, String),
    /// Leave a directory and take its rules back off the stack, down to `rules_before`.
    Leave(usize),
}

/// Whether `path` is ignored by `rules`, with `own` the tree rules the walk is inside.
///
/// A loaded rules set already holds every directory's rules and answers on its own. A workspace-mode
/// set has only the Workspace's rules of its own, so the walk supplies the directory rules it has
/// read so far.
fn ignored(
    rules: &TreeRules,
    own: &[(String, rorolala_ignore::IgnoreRuleSet)],
    path: &str,
    is_dir: bool,
) -> bool {
    if rules.walks() {
        rules.ignored_with(own, path, is_dir)
    } else {
        rules.ignored(path, is_dir)
    }
}

/// Replaces every directory holding a pinned tree with the position that pins it.
///
/// A position is decided from the inside out: the deepest one first, so that a position held inside
/// another is the one the outer reading sees, exactly as the outer tree version records it. What
/// decides it is the root node of the work under the path, built with the description the pinned
/// version names and compared with the key that position projects to.
///
/// A directory whose work is not that tree stays the directory and the entries under it, which is
/// what says the position was changed.
fn collapse(entries: &mut Vec<TreeEntry>, pinning: &[(String, EntryRecord)]) {
    let mut deepest: Vec<&(String, EntryRecord)> = pinning.iter().collect();
    deepest.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));

    for (path, record) in deepest {
        let prefix = format!("{path}/");
        let inner: Vec<TreeEntry> = entries
            .iter()
            .filter(|entry| entry.path().starts_with(&prefix))
            .map(|entry| entry.rebased(&entry.path()[prefix.len()..]))
            .collect();

        let Ok(structure) = TreeStructure::build(None, inner) else {
            continue;
        };
        let structure = structure.with_description(record.pinned_description().copied());
        let Ok(nodes) = crate::node::TreeNodes::from_structure(&structure) else {
            continue;
        };
        if nodes.root() != *record.projection() {
            continue;
        }

        entries.retain(|entry| !entry.path().starts_with(&prefix));
        if let Some(at) = entries.iter().position(|entry| entry.path() == path) {
            entries[at] = TreeEntry::entry(path.clone(), record.clone());
        }
    }
}

/// What one file holds: its mode, and the digest of its content.
///
/// A file whose stamp is what `previous` wrote down, and that is older than the cache itself, is not
/// read again. What is read is recorded in `cache`, with the spans a move of it may be guessed from.
fn read_file(
    disk: &Path,
    path: &str,
    previous: &Cache,
    cache: &mut Cache,
) -> Result<(FileMode, [u8; 32]), String> {
    let meta = fs::metadata(disk).map_err(|error| error.to_string())?;
    let stamp = Stamp::of(disk, &meta);

    let layout_path = LayoutPath::new(path).map_err(|error| error.to_string())?;

    let reused = if previous.reusable(&layout_path, &stamp) {
        previous.get(&layout_path)
    } else {
        None
    };

    let (digest, spans) = if let Some(entry) = reused {
        (entry.digest(), entry.spans().map(<[(u32, u32)]>::to_vec))
    } else {
        let found = fingerprint::read(disk).map_err(|error| error.to_string())?;
        (found.digest(), found.into_spans())
    };

    cache.insert(layout_path, Entry::from_stamp(stamp, digest, spans));

    Ok((mode_of(&meta), digest))
}

/// Whether the file at `meta` is executable, in the two modes a tree writes down.
#[cfg(unix)]
pub fn mode_of(meta: &fs::Metadata) -> FileMode {
    use std::os::unix::fs::PermissionsExt as _;

    if meta.permissions().mode() & 0o100 != 0 {
        FileMode::Executable
    } else {
        FileMode::Regular
    }
}

/// Whether the file at `meta` is executable, in the two modes a tree writes down.
///
/// A platform without Unix permission bits has no executable mode of its own, so every file is
/// regular there. The function is constant on those platforms, which is why it stays so.
#[cfg(not(unix))]
pub const fn mode_of(_: &fs::Metadata) -> FileMode {
    FileMode::Regular
}

/// The cache path a tree keeps what its reading found under.
#[must_use]
pub fn cache_path(tree_root: &Path) -> PathBuf {
    tree_root
        .join(MARK)
        .join(crate::consts::BASELINE)
        .join(crate::consts::BASELINE_ENTRIES)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_ignore::IgnoreRuleSet;
    use rorolala_layout::{EntryKind as TargetKind, MutableData};
    use rorolala_workspace_analyze::Cache;
    use uuid::Uuid;

    use super::scan;
    use crate::rules::TreeRules;
    use crate::structure::{EntryKind, EntryRecord, TreeEntry, TreeStructure};

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-tree-scan-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// What reading the tree at `root` with no rules finds.
    fn read(root: &Path) -> crate::Scanned {
        read_pinned(root, &TreeStructure::empty())
    }

    /// What reading the tree at `root` finds, with the positions `pinned` holds.
    fn read_pinned(root: &Path, pinned: &TreeStructure) -> crate::Scanned {
        let rules = TreeRules::load(root, IgnoreRuleSet::empty()).unwrap();

        scan(root, &rules, &Cache::empty(), pinned, false).unwrap()
    }

    #[test]
    fn a_file_a_directory_and_an_empty_directory_are_all_entries() {
        let root = scratch("shape");
        fs::write(root.join("a.psd"), b"a").unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/b.psd"), b"b").unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();
        fs::create_dir_all(root.join(".rola-tree")).unwrap();

        let scanned = read(&root);
        let paths: Vec<&str> = scanned
            .structure
            .entries()
            .iter()
            .map(crate::TreeEntry::path)
            .collect();

        assert_eq!(paths, ["a.psd", "empty", "sub", "sub/b.psd"]);
        assert_eq!(
            scanned.structure.entry("empty").map(crate::TreeEntry::kind),
            Some(EntryKind::Directory)
        );
        assert!(scanned.failed.is_empty(), "{:?}", scanned.failed);
    }

    #[test]
    fn what_belongs_to_the_workspace_or_a_merge_is_not_work() {
        let root = scratch("control");
        fs::write(root.join("work.psd"), b"work").unwrap();
        fs::write(root.join("raw~theirs.psd"), b"theirs").unwrap();
        fs::create_dir_all(root.join(".rola")).unwrap();
        fs::create_dir_all(root.join(".rola-tree")).unwrap();

        let scanned = read(&root);
        let paths: Vec<&str> = scanned
            .structure
            .entries()
            .iter()
            .map(crate::TreeEntry::path)
            .collect();

        assert_eq!(paths, ["work.psd"]);
    }

    #[test]
    fn a_nested_tree_is_not_part_of_the_tree_that_holds_it() {
        let root = scratch("nested");
        fs::write(root.join("outer.psd"), b"outer").unwrap();
        fs::create_dir_all(root.join("inner/.rola-tree")).unwrap();
        fs::write(root.join("inner/inside.psd"), b"inside").unwrap();

        let scanned = read(&root);
        let paths: Vec<&str> = scanned
            .structure
            .entries()
            .iter()
            .map(crate::TreeEntry::path)
            .collect();

        assert_eq!(paths, ["outer.psd"]);
    }

    #[test]
    fn the_rules_of_the_tree_are_part_of_its_work() {
        let root = scratch("ignore");
        fs::write(root.join(".rolaignore"), "*.mb\n").unwrap();
        fs::write(root.join("scene.mb"), b"ignored").unwrap();
        fs::write(root.join("keep.psd"), b"kept").unwrap();

        let scanned = read(&root);
        let paths: Vec<&str> = scanned
            .structure
            .entries()
            .iter()
            .map(crate::TreeEntry::path)
            .collect();

        // The rules file itself is work; what its rules cover is not.
        assert_eq!(paths, [".rolaignore", "keep.psd"]);
    }

    #[test]
    fn one_reading_can_include_what_the_rules_ignore() {
        let root = scratch("include-ignored");
        fs::write(root.join(".rolaignore"), "*.mb\n").unwrap();
        fs::write(root.join("scene.mb"), b"ignored").unwrap();

        let rules = TreeRules::load(&root, IgnoreRuleSet::empty()).unwrap();
        let scanned = scan(
            &root,
            &rules,
            &Cache::empty(),
            &TreeStructure::empty(),
            true,
        )
        .unwrap();

        assert!(scanned.structure.entry("scene.mb").is_some());
    }

    /// A directory whose work is the tree a position pins is that position, and the same directory
    /// holding other work is a directory again.
    #[test]
    fn a_path_pinning_the_tree_it_holds_is_read_as_the_position() {
        let root = scratch("pinned-tree");
        fs::create_dir_all(root.join("pinned")).unwrap();
        fs::write(root.join("pinned/a.psd"), b"a scene").unwrap();

        let plain = read(&root);
        let description = rorolala_storage::Key::new([9; 32]);
        let subtree = plain
            .structure
            .subtree("pinned")
            .with_description(Some(description));
        let projection = crate::node::TreeNodes::from_structure(&subtree)
            .unwrap()
            .root();

        let data = MutableData::new(Some("alice".to_owned()), [3; 32], "a scene".to_owned())
            .with_kind(TargetKind::Tree);
        let record = EntryRecord::of(Uuid::from_u128(8), &data, projection)
            .unwrap()
            .with_pinned_description(Some(description));
        let pinned = TreeStructure::build(None, [TreeEntry::entry("pinned", record)]).unwrap();

        let scanned = read_pinned(&root, &pinned);
        assert_eq!(
            scanned
                .structure
                .entries()
                .iter()
                .map(TreeEntry::path)
                .collect::<Vec<_>>(),
            ["pinned"]
        );
        assert_eq!(
            scanned.structure.entry("pinned").map(TreeEntry::kind),
            Some(EntryKind::Entry)
        );

        // The work under the position changed, so the place is a directory holding what it holds:
        // the position no longer names it.
        fs::write(root.join("pinned/a.psd"), b"another scene").unwrap();
        let scanned = read_pinned(&root, &pinned);
        assert_eq!(
            scanned
                .structure
                .entries()
                .iter()
                .map(TreeEntry::path)
                .collect::<Vec<_>>(),
            ["pinned", "pinned/a.psd"]
        );
        assert_eq!(
            scanned.structure.entry("pinned").map(TreeEntry::kind),
            Some(EntryKind::Directory)
        );

        // The description the pinned version names is what makes the root compare: without it the
        // work could never rebuild a tree version that says anything.
        let without = TreeStructure::build(
            None,
            [TreeEntry::entry(
                "pinned",
                EntryRecord::of(Uuid::from_u128(8), &data, projection).unwrap(),
            )],
        )
        .unwrap();
        let scanned = read_pinned(&root, &without);
        assert_eq!(
            scanned.structure.entry("pinned").map(TreeEntry::kind),
            Some(EntryKind::Directory)
        );
    }

    /// A path whose work is the content a position pins is that position; the same path holding
    /// other content is a plain file, which is what says the position was changed.
    #[test]
    fn a_path_pinning_the_content_it_holds_is_read_as_the_position() {
        let root = scratch("pinned-file");
        fs::write(root.join("a.psd"), b"a scene").unwrap();

        let plain = read(&root);
        let held = plain
            .structure
            .entry("a.psd")
            .and_then(TreeEntry::storage)
            .copied()
            .unwrap();

        let data = MutableData::new(Some("alice".to_owned()), [3; 32], "a scene".to_owned())
            .with_kind(TargetKind::File);
        let record = EntryRecord::of(Uuid::from_u128(7), &data, held).unwrap();
        let pinned = TreeStructure::build(None, [TreeEntry::entry("a.psd", record)]).unwrap();

        let scanned = read_pinned(&root, &pinned);
        assert_eq!(
            scanned.structure.entry("a.psd").map(TreeEntry::kind),
            Some(EntryKind::Entry)
        );
        assert_eq!(
            scanned.structure.entry("a.psd").and_then(TreeEntry::record),
            pinned.entry("a.psd").and_then(TreeEntry::record)
        );

        fs::write(root.join("a.psd"), b"another scene").unwrap();
        let scanned = read_pinned(&root, &pinned);
        assert_eq!(
            scanned.structure.entry("a.psd").map(TreeEntry::kind),
            Some(EntryKind::File)
        );
    }

    /// Walking the tree with workspace-mode rules reads the same work as loading every rules file
    /// first and walking with that, including nested rules that take back a root rule.
    #[test]
    fn a_walk_reads_the_same_rules_as_a_loaded_set() {
        let root = scratch("walk-rules");
        fs::write(root.join("a.psd"), b"a").unwrap();
        fs::write(root.join("a.mb"), b"a").unwrap();
        fs::write(root.join("notes.tmp"), b"tmp").unwrap();
        fs::create_dir_all(root.join("sub/deep")).unwrap();
        fs::write(root.join("sub/.rolaignore"), "!keep.mb\n/anchored.ma\n").unwrap();
        fs::write(root.join("sub/a.psd"), b"b").unwrap();
        fs::write(root.join("sub/keep.mb"), b"keep").unwrap();
        fs::write(root.join("sub/deep/keep.mb"), b"deep keep").unwrap();
        fs::write(root.join("sub/anchored.ma"), b"anchored").unwrap();
        fs::write(root.join("sub/deep/anchored.ma"), b"deep").unwrap();
        fs::create_dir_all(root.join("sub/scratch")).unwrap();
        fs::write(root.join("sub/scratch/x.psd"), b"scratch").unwrap();
        fs::create_dir_all(root.join("ignored")).unwrap();
        fs::write(root.join("ignored/.rolaignore"), "!*.psd\n").unwrap();
        fs::write(root.join("ignored/held.psd"), b"held").unwrap();
        fs::create_dir_all(root.join("inner/.rola-tree")).unwrap();
        fs::write(root.join("inner/.rolaignore"), "!*\n").unwrap();
        fs::write(root.join("inner/inside.psd"), b"inside").unwrap();
        fs::write(root.join(".rolaignore"), "*.mb\nignored/\n").unwrap();

        let workspace = IgnoreRuleSet::from_text(&root, "*.tmp\nsub/scratch/\n").unwrap();
        let loaded = TreeRules::load(&root, workspace.clone()).unwrap();
        let walked = TreeRules::workspace(&root, workspace);
        let by_loaded = scan(
            &root,
            &loaded,
            &Cache::empty(),
            &TreeStructure::empty(),
            false,
        )
        .unwrap();
        let by_walk = scan(
            &root,
            &walked,
            &Cache::empty(),
            &TreeStructure::empty(),
            false,
        )
        .unwrap();

        assert_eq!(by_walk.structure, by_loaded.structure);
        assert_eq!(by_walk.failed, by_loaded.failed);
        assert_eq!(by_walk.cache_changed, by_loaded.cache_changed);
        assert!(by_walk.cache.same_entries(&by_loaded.cache));

        let paths: Vec<&str> = by_walk
            .structure
            .entries()
            .iter()
            .map(TreeEntry::path)
            .collect();
        assert_eq!(
            paths,
            [
                ".rolaignore",
                "a.psd",
                "sub",
                "sub/.rolaignore",
                "sub/a.psd",
                "sub/deep",
                "sub/deep/anchored.ma",
                "sub/deep/keep.mb",
                "sub/keep.mb",
            ]
        );
    }

    /// A rules file the walk cannot read is the same failure a loaded set gives, so a walk that
    /// reads rules as it goes does not quietly leave a broken rule file out.
    #[test]
    fn a_rules_file_the_walk_cannot_read_fails_as_loading_it_does() {
        let root = scratch("walk-rules-error");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/.rolaignore"), [0xff_u8, 0xfe]).unwrap();
        fs::write(root.join("sub/a.psd"), b"a").unwrap();

        let load_error = TreeRules::load(&root, IgnoreRuleSet::empty()).err();
        let walk_error = scan(
            &root,
            &TreeRules::workspace(&root, IgnoreRuleSet::empty()),
            &Cache::empty(),
            &TreeStructure::empty(),
            false,
        )
        .err();

        assert!(matches!(load_error, Some(crate::TreeError::Io(_))));
        assert!(matches!(walk_error, Some(crate::TreeError::Io(_))));
    }
}
