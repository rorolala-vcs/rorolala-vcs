//! The local names a Workspace gives the trees it tracks.
//!
//! A tree at the Workspace root has no path of its own, so the Layout cannot name it the way it
//! names every other tree. Two files give it a name instead: `current` holds the name a root tree
//! will be created under in a Vault, and `refs/<name>` holds the `Uuid` a name points at once the
//! entry exists upstream. Neither goes to a Vault: a ref is this Workspace's own label, and a
//! collecting run reads the refs as roots so that a tree only a ref names is kept rather than
//! collected.
//!
//! A ref points at a `Uuid`, not at a version. The object written beside it is the `Uuid`'s current
//! object, kept so that a ref can be read without fetching the Vault it came from; it follows the
//! entry whenever the entry records a new version.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr as _;

use rorolala_layout::LayoutPath;
use rorolala_storage::{Blake3Hash, Key};
use rorolala_utils_constants::{WORKSPACE_TREE_CURRENT_FILE, WORKSPACE_TREE_REFS_DIR};
use uuid::Uuid;

/// Why a word cannot be a local tree name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefNameError {
    /// The name is empty, or every component of it is empty.
    Empty,
    /// The name is absolute, or holds a `.` or `..` component.
    Shape,
    /// The name starts with `@`, the marker a Vault-side name carries.
    Reserved,
}

impl fmt::Display for RefNameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Empty => "a tree name cannot be empty",
            Self::Shape => "a tree name is a relative path with no `.` or `..` component",
            Self::Reserved => "a tree name cannot start with `@`",
        })
    }
}

impl std::error::Error for RefNameError {}

/// A name a Workspace gives a tree of its own.
///
/// It is a relative path of at least one component, `/` separating the components, with no `.` or
/// `..` component and no leading `@`. The text is normalized the way a [`LayoutPath`] is, so one
/// name has one spelling, and its components become directories under the Workspace's refs
/// directory: `feature/dev` is kept in `refs/feature/dev`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RefName {
    /// The components joined by `/`, normalized.
    text: String,
}

impl RefName {
    /// Reads `text` as a local tree name.
    ///
    /// # Errors
    ///
    /// Returns [`RefNameError::Empty`] when the text names no component,
    /// [`RefNameError::Shape`] when it is absolute or holds a `.` or `..` component, and
    /// [`RefNameError::Reserved`] when it starts with `@`.
    pub fn new(text: &str) -> Result<Self, RefNameError> {
        if text.is_empty() {
            return Err(RefNameError::Empty);
        }
        if text.starts_with('@') {
            return Err(RefNameError::Reserved);
        }
        if text.starts_with('/') || text.starts_with('\\') || Path::new(text).is_absolute() {
            return Err(RefNameError::Shape);
        }

        let mut components: Vec<&str> = Vec::new();
        for part in text.split(['/', '\\']) {
            match part {
                "" => {}
                "." | ".." => return Err(RefNameError::Shape),
                other => {
                    if other.chars().any(char::is_control) {
                        return Err(RefNameError::Shape);
                    }
                    components.push(other);
                }
            }
        }
        if components.is_empty() {
            return Err(RefNameError::Empty);
        }

        let joined = components.join("/");
        let path = LayoutPath::new(&joined).map_err(|_| RefNameError::Shape)?;

        Ok(Self {
            text: path.as_str().to_owned(),
        })
    }

    /// The name as it is compared and stored: components joined by `/`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for RefName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

/// A local name and the tree it points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRef {
    /// The name the Workspace knows the tree by.
    pub name: RefName,
    /// The `Uuid` the name points at.
    pub id: Uuid,
    /// The object the `Uuid` recorded when this ref was last written or aligned.
    pub cached: Blake3Hash,
}

/// Why a local tree name could not be read or written.
#[derive(Debug)]
pub enum RefError {
    /// The files under the Workspace's tree data could not be reached.
    Io(String),
    /// A file under `refs/` does not hold `<UUID> <HASH>` in one line.
    Malformed {
        /// The file that does not read.
        path: String,
    },
    /// A name on disk cannot be a tree name.
    Name(RefNameError),
}

impl fmt::Display for RefError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(cause) => write!(formatter, "the tree names could not be reached: {cause}"),
            Self::Malformed { path } => write!(
                formatter,
                "the tree ref at `{path}` does not read as `<UUID> <HASH>`"
            ),
            Self::Name(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for RefError {}

/// The `current` file of the Workspace rooted at `root`.
fn current_path(root: &Path) -> PathBuf {
    root.join(WORKSPACE_TREE_CURRENT_FILE)
}

/// The refs directory of the Workspace rooted at `root`.
fn refs_dir(root: &Path) -> PathBuf {
    root.join(WORKSPACE_TREE_REFS_DIR)
}

/// The path of `name` under the refs directory of the Workspace rooted at `root`.
fn ref_path(root: &Path, name: &RefName) -> PathBuf {
    let mut path = refs_dir(root);
    for part in name.as_str().split('/') {
        path.push(part);
    }

    path
}

/// The failure of an operation on `path` that reached the filesystem and did not finish.
fn io_error(path: &Path, error: &io::Error) -> RefError {
    RefError::Io(format!("{}: {error}", path.display()))
}

/// The refusal of a ref file that does not hold a `Uuid` and a hash.
fn malformed(path: &Path) -> RefError {
    RefError::Malformed {
        path: path.display().to_string(),
    }
}

/// The name a root tree will be created under in a Vault, when one is waiting.
///
/// The file is read only for this Workspace's root tree; a name written by an earlier sync stays
/// on disk and is not deleted, since the entry it named exists by then and the name is no longer
/// needed rather than wrong.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the file cannot be read, and [`RefError::Name`] when its content
/// is not a tree name.
pub fn current(root: &Path) -> Result<Option<RefName>, RefError> {
    let path = current_path(root);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(&path, &error)),
    };
    let text = text.trim_end();
    if text.is_empty() {
        return Ok(None);
    }

    RefName::new(text).map(Some).map_err(RefError::Name)
}

/// Writes `name` as the name a root tree will be created under in a Vault.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the directory cannot be made or the file cannot be written.
pub fn write_current(root: &Path, name: &RefName) -> Result<(), RefError> {
    let path = current_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io_error(parent, &error))?;
    }

    fs::write(&path, format!("{name}\n")).map_err(|error| io_error(&path, &error))
}

/// Removes the name a root tree would be created under, if one is waiting.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the file exists and cannot be removed.
pub fn clear_current(root: &Path) -> Result<(), RefError> {
    let path = current_path(root);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(&path, &error)),
    }
}

/// Every local tree name the Workspace rooted at `root` holds, in name order.
///
/// # Errors
///
/// Returns [`RefError::Io`] when a directory cannot be read, [`RefError::Malformed`] when a file
/// does not hold a `Uuid` and a hash, and [`RefError::Name`] when a path on disk is not a name.
pub fn refs(root: &Path) -> Result<Vec<TreeRef>, RefError> {
    let dir = refs_dir(root);
    let mut found = Vec::new();

    match fs::metadata(&dir) {
        Ok(metadata) if metadata.is_dir() => walk_refs(&dir, "", &mut found)?,
        Ok(_) => {
            return Err(RefError::Io(format!(
                "{}: the refs path is not a directory",
                dir.display()
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(io_error(&dir, &error)),
    }

    found.sort_by(|left, right| left.name.cmp(&right.name));

    Ok(found)
}

/// Reads every ref under `dir`, prefixing their names with `prefix`.
fn walk_refs(dir: &Path, prefix: &str, found: &mut Vec<TreeRef>) -> Result<(), RefError> {
    let entries = fs::read_dir(dir).map_err(|error| io_error(dir, &error))?;

    for entry in entries {
        let entry = entry.map_err(|error| io_error(dir, &error))?;
        let path = entry.path();
        let Some(os_name) = path.file_name() else {
            continue;
        };
        let Some(part) = os_name.to_str() else {
            return Err(malformed(&path));
        };
        let name = if prefix.is_empty() {
            part.to_owned()
        } else {
            format!("{prefix}/{part}")
        };
        let file_type = entry.file_type().map_err(|error| io_error(&path, &error))?;

        if file_type.is_dir() {
            walk_refs(&path, &name, found)?;
        } else {
            let name = RefName::new(&name).map_err(RefError::Name)?;
            found.push(read_ref(&path, name)?);
        }
    }

    Ok(())
}

/// The ref read from `path`, named `name`.
fn read_ref(path: &Path, name: RefName) -> Result<TreeRef, RefError> {
    let text = fs::read_to_string(path).map_err(|error| io_error(path, &error))?;

    parse_ref(path, name, &text)
}

/// The ref `text` names, or a refusal naming `path`.
fn parse_ref(path: &Path, name: RefName, text: &str) -> Result<TreeRef, RefError> {
    let mut fields = text.split_whitespace();
    let (Some(id), Some(cached)) = (fields.next(), fields.next()) else {
        return Err(malformed(path));
    };
    if fields.next().is_some() {
        return Err(malformed(path));
    }

    let id = Uuid::parse_str(id).map_err(|_| malformed(path))?;
    let cached = Key::from_str(cached).map_err(|_| malformed(path))?;

    Ok(TreeRef {
        name,
        id,
        cached: *cached.digest(),
    })
}

/// The ref named `name`, when the Workspace rooted at `root` holds one.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the file cannot be read, and [`RefError::Malformed`] when it does
/// not hold a `Uuid` and a hash.
pub fn ref_by_name(root: &Path, name: &RefName) -> Result<Option<TreeRef>, RefError> {
    let path = ref_path(root, name);

    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => read_ref(&path, name.clone()).map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(&path, &error)),
    }
}

/// Writes `tree_ref` under the Workspace rooted at `root`, replacing a ref of the same name.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the directories cannot be made or the file cannot be written.
/// Returns [`RefError::Name`] when the name cannot be a local name, which a [`RefName`] never is.
pub fn write_ref(root: &Path, tree_ref: &TreeRef) -> Result<(), RefError> {
    let path = ref_path(root, &tree_ref.name);
    let Some(parent) = path.parent() else {
        return Err(malformed(&path));
    };
    fs::create_dir_all(parent).map_err(|error| io_error(parent, &error))?;

    fs::write(
        &path,
        format!("{} {}\n", tree_ref.id, Key::new(tree_ref.cached)),
    )
    .map_err(|error| io_error(&path, &error))
}

/// Removes the ref named `name`, when the Workspace rooted at `root` holds one.
///
/// # Errors
///
/// Returns [`RefError::Io`] when the file exists and cannot be removed.
pub fn remove_ref(root: &Path, name: &RefName) -> Result<(), RefError> {
    let path = ref_path(root, name);

    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(&path, &error)),
    }
}

/// Points every ref naming `id` at `version`, and answers how many it changed.
///
/// # Errors
///
/// Returns whatever reading the refs or writing one back returns.
pub fn update_cached_version(
    root: &Path,
    id: Uuid,
    version: Blake3Hash,
) -> Result<usize, RefError> {
    let mut changed = 0;

    for mut tree_ref in refs(root)? {
        if tree_ref.id != id || tree_ref.cached == version {
            continue;
        }
        tree_ref.cached = version;
        write_ref(root, &tree_ref)?;
        changed += 1;
    }

    Ok(changed)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rorolala_storage::Key;
    use uuid::Uuid;

    use super::{
        RefName, RefNameError, TreeRef, clear_current, current, ref_by_name, refs, remove_ref,
        update_cached_version, write_current, write_ref,
    };

    /// A directory of its own, emptied first so a rerun starts clean.
    fn scratch(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);

        let dir = std::env::temp_dir().join(format!(
            "rorolala-tree-refs-{}-{label}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        dir
    }

    /// A `Uuid` to point a ref at.
    fn id() -> Uuid {
        Uuid::parse_str("3f2504e0-4f89-11d3-9a0c-0305e82c3301").unwrap()
    }

    #[test]
    fn current_names_the_root_tree_until_it_is_cleared() {
        let root = scratch("current");
        assert_eq!(current(&root).unwrap(), None);

        let name = RefName::new("main").unwrap();
        write_current(&root, &name).unwrap();
        assert_eq!(current(&root).unwrap(), Some(name));

        fs::write(root.join("./.rola/info/tree/current"), "dev  \n").unwrap();
        assert_eq!(current(&root).unwrap(), Some(RefName::new("dev").unwrap()));

        clear_current(&root).unwrap();
        assert_eq!(current(&root).unwrap(), None);
        clear_current(&root).unwrap();
    }

    #[test]
    fn a_nested_name_lands_in_a_directory() {
        let root = scratch("nested");
        let name = RefName::new("feature/dev").unwrap();
        let tree_ref = TreeRef {
            name: name.clone(),
            id: id(),
            cached: [7_u8; 32],
        };

        write_ref(&root, &tree_ref).unwrap();

        let path = root.join("./.rola/info/tree/refs/feature/dev");
        assert!(path.is_file());
        assert_eq!(ref_by_name(&root, &name).unwrap(), Some(tree_ref));
        assert_eq!(refs(&root).unwrap().len(), 1);

        let text = fs::read_to_string(path).unwrap();
        assert!(text.starts_with(&format!("{} ", id())));
        assert!(text.contains(&Key::new([7_u8; 32]).to_string()));
    }

    #[test]
    fn an_empty_refs_directory_lists_nothing() {
        let root = scratch("empty");
        assert_eq!(refs(&root).unwrap(), Vec::new());

        fs::create_dir_all(root.join("./.rola/info/tree/refs")).unwrap();
        assert_eq!(refs(&root).unwrap(), Vec::new());
    }

    #[test]
    fn a_malformed_file_is_refused_with_its_path() {
        let root = scratch("malformed");
        let path = root.join("./.rola/info/tree/refs/bad");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not a ref\n").unwrap();

        let error = refs(&root).unwrap_err().to_string();
        assert!(error.contains("bad"), "{error}");
    }

    #[test]
    fn a_name_refuses_what_cannot_be_a_local_label() {
        assert_eq!(RefName::new(""), Err(RefNameError::Empty));
        assert_eq!(RefName::new("."), Err(RefNameError::Shape));
        assert_eq!(RefName::new(".."), Err(RefNameError::Shape));
        assert_eq!(RefName::new("a/../b"), Err(RefNameError::Shape));
        assert_eq!(RefName::new("/main"), Err(RefNameError::Shape));
        assert_eq!(RefName::new("@main"), Err(RefNameError::Reserved));
        assert_eq!(
            RefName::new("feature//dev").unwrap().as_str(),
            "feature/dev"
        );
    }

    #[test]
    fn only_refs_to_the_same_id_take_the_new_cache() {
        let root = scratch("cache");
        let name = RefName::new("main").unwrap();
        let other = RefName::new("dev").unwrap();

        for (name, cached) in [(&name, [1_u8; 32]), (&other, [2_u8; 32])] {
            write_ref(
                &root,
                &TreeRef {
                    name: name.clone(),
                    id: id(),
                    cached,
                },
            )
            .unwrap();
        }

        assert_eq!(update_cached_version(&root, id(), [9_u8; 32]).unwrap(), 2);
        for tree_ref in refs(&root).unwrap() {
            assert_eq!(tree_ref.cached, [9_u8; 32]);
        }

        assert_eq!(update_cached_version(&root, id(), [9_u8; 32]).unwrap(), 0);

        remove_ref(&root, &name).unwrap();
        assert_eq!(refs(&root).unwrap().len(), 1);
        remove_ref(&root, &name).unwrap();
    }
}
