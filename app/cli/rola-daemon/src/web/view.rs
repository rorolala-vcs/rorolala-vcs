//! What a namespace page reads, and the trees the Layout and Members tabs draw.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use librorolala::layout::{EntryKind, Layout, LayoutPath, MutableData};
use rorolala_daemon::Namespaces;
use rorolala_utils_location::Locate as _;
use rorolala_vault::{CONFIG_PATH, Config, Vault};
use uuid::Uuid;

use crate::web::state::WebState;

/// A Vault a namespace names, with what the pages read from it.
pub struct VaultView {
    /// The name the registry serves it under.
    pub(crate) namespace: String,
    /// The Vault's configuration.
    pub(crate) config: Config,
    /// The Vault itself.
    pub(crate) vault: Vault,
    /// The Layout, when the Vault has one.
    pub(crate) layout: Option<Layout>,
}

/// Why a namespace could not be opened.
pub enum OpenError {
    /// The registry names no such Vault.
    NotFound,
    /// The registry itself could not be read.
    Namespaces,
    /// The Vault's configuration could not be read.
    Vault {
        /// The directory the registry named.
        path: PathBuf,
    },
    /// The Layout is there and could not be read.
    Layout,
}

impl VaultView {
    /// Opens the Vault `namespace` names.
    pub fn open(state: &WebState, namespace: &str) -> Result<Self, OpenError> {
        let namespaces = Namespaces::read_serving(&state.registry, &state.preference)
            .map_err(|_| OpenError::Namespaces)?;
        let Some(path) = namespaces.get(namespace) else {
            return Err(OpenError::NotFound);
        };

        if !path.join(CONFIG_PATH).is_file() {
            return Err(OpenError::NotFound);
        }

        let Some(config) = rorolala_vault::read(path) else {
            return Err(OpenError::Vault {
                path: path.to_path_buf(),
            });
        };

        let vault = Vault::at(path.to_path_buf());
        let layout = vault.layout_if_there().map_err(|_| OpenError::Layout)?;

        Ok(Self {
            namespace: namespace.to_owned(),
            config,
            vault,
            layout,
        })
    }

    /// The directory the Vault is kept in.
    pub fn root(&self) -> &Path {
        self.vault.get_root()
    }
}

/// Which entries a Layout page keeps.
pub struct Filter {
    /// The holder the page keeps.
    pub(crate) owner: Owner,
    /// The kind the page keeps, when it keeps one.
    pub(crate) kind: Option<EntryKind>,
}

impl Filter {
    /// Whether `data` is one this filter keeps.
    fn matches(&self, data: &MutableData) -> bool {
        let owner = match &self.owner {
            Owner::All => true,
            Owner::Free => data.owner().is_none(),
            Owner::Named(name) => data.owner() == Some(name.as_str()),
        };

        owner && self.kind.is_none_or(|kind| data.kind() == kind)
    }
}

/// The holder a page keeps.
pub enum Owner {
    /// Every holder.
    All,
    /// The entries no account holds.
    Free,
    /// One named holder.
    Named(String),
}

/// One row of a Layout or Members tree.
pub struct Row {
    /// The Layout path, or nothing at the root.
    pub(crate) path: String,
    /// The entry the path names, when it names one.
    pub(crate) id: Option<Uuid>,
    /// What the entry holds, when it holds anything.
    pub(crate) data: Option<MutableData>,
    /// How deep the row sits.
    pub(crate) depth: usize,
    /// Whether the row has children, which the page draws as a directory.
    pub(crate) directory: bool,
}

/// One member of a Members page, with the tree they hold.
pub struct Group {
    /// The holder, or nothing for the entries no account holds.
    pub(crate) owner: Option<String>,
    /// The rows under this member, at depth one and deeper.
    pub(crate) rows: Vec<Row>,
    /// How many entries the member holds.
    pub(crate) count: usize,
    /// Whether the member is an administrator of the Vault.
    pub(crate) admin: bool,
}

/// The tree a node builds from the paths under it.
struct Node {
    /// The Layout path this node names, or nothing at the root.
    path: String,
    /// The entry at the path, when one is there.
    id: Option<Uuid>,
    /// What the entry holds.
    data: Option<MutableData>,
    /// The names below this one, in name order.
    children: BTreeMap<String, Self>,
}

impl Node {
    /// A node at `path` with nothing below it.
    fn new(path: String) -> Self {
        Self {
            path,
            id: None,
            data: None,
            children: BTreeMap::new(),
        }
    }

    /// Puts `data`, named by `id`, at `path`.
    fn insert(&mut self, path: &LayoutPath, id: Uuid, data: MutableData) {
        if path.is_root() {
            self.id = Some(id);
            self.data = Some(data);
            return;
        }

        let mut node = self;
        let mut full = String::new();
        for part in path.as_str().split('/') {
            if !full.is_empty() {
                full.push('/');
            }
            full.push_str(part);
            node = node
                .children
                .entry(part.to_owned())
                .or_insert_with(|| Self::new(full.clone()));
        }
        node.id = Some(id);
        node.data = Some(data);
    }

    /// Whether this node or anything below it is kept by `filter`.
    fn keeps(&self, filter: &Filter) -> bool {
        self.data.as_ref().is_some_and(|data| filter.matches(data))
            || self.children.values().any(|child| child.keeps(filter))
    }

    /// Adds this node and everything kept below it, starting at `depth`.
    fn push(&self, depth: usize, filter: &Filter, rows: &mut Vec<Row>) {
        if !self.keeps(filter) {
            return;
        }

        rows.push(Row {
            path: self.path.clone(),
            id: self.id,
            data: self.data.clone(),
            depth,
            directory: !self.children.is_empty(),
        });

        for child in self.children.values() {
            child.push(depth + 1, filter, rows);
        }
    }

    /// Adds the children of this node, starting at `depth`.
    fn push_children(&self, depth: usize, filter: &Filter, rows: &mut Vec<Row>) {
        for child in self.children.values() {
            child.push(depth, filter, rows);
        }
    }
}

/// The rows a Layout page draws, in tree order.
pub fn layout_rows(layout: &Layout, filter: &Filter) -> Vec<Row> {
    let root = tree_of(layout);
    let mut rows = Vec::new();
    // A Layout's own root is an entry only when a tree was recorded there; the paths below it are
    // where a page starts, so the empty root is a container rather than a row.
    if root.data.is_some() {
        root.push(0, filter, &mut rows);
    } else {
        root.push_children(0, filter, &mut rows);
    }

    rows
}

/// The members a Members page draws, named holders first and the unheld entries last.
pub fn member_groups(layout: &Layout, admins: &[String]) -> Vec<Group> {
    let mut named: BTreeMap<String, Vec<(LayoutPath, Uuid, MutableData)>> = BTreeMap::new();
    let mut free = Vec::new();

    for (path, id) in layout.paths() {
        let Some(data) = layout.entry(id) else {
            continue;
        };

        match data.owner() {
            Some(owner) => named
                .entry(owner.to_owned())
                .or_default()
                .push((path, id, data)),
            None => free.push((path, id, data)),
        }
    }

    let mut groups: Vec<Group> = named
        .into_iter()
        .map(|(owner, entries)| {
            let admin = admins.iter().any(|name| name == &owner);

            group(Some(owner), &entries, admin)
        })
        .collect();

    if !free.is_empty() {
        groups.push(group(None, &free, false));
    }

    groups
}

/// The tree a Layout's paths make.
fn tree_of(layout: &Layout) -> Node {
    let mut root = Node::new(String::new());
    for (path, id) in layout.paths() {
        if let Some(data) = layout.entry(id) {
            root.insert(&path, id, data);
        }
    }

    root
}

/// One member's group, from the entries they hold.
fn group(owner: Option<String>, entries: &[(LayoutPath, Uuid, MutableData)], admin: bool) -> Group {
    let mut root = Node::new(String::new());
    for (path, id, data) in entries {
        root.insert(path, *id, data.clone());
    }

    let mut rows = Vec::new();
    // The root entry of a layout is a real entry like any other, and sits beside the first component
    // rather than above it, since a member's tree starts at their own root.
    if root.data.is_some() {
        rows.push(Row {
            path: String::new(),
            id: root.id,
            data: root.data.clone(),
            depth: 1,
            directory: !root.children.is_empty(),
        });
    }
    root.push_children(
        1,
        &Filter {
            owner: Owner::All,
            kind: None,
        },
        &mut rows,
    );

    Group {
        owner,
        rows,
        count: entries.len(),
        admin,
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Node, Owner, group};
    use librorolala::layout::{EntryKind, LayoutPath, MutableData};
    use uuid::Uuid;

    /// An entry held by `owner`, of `kind`.
    fn data(owner: Option<&str>, kind: EntryKind) -> MutableData {
        MutableData::new(owner.map(ToOwned::to_owned), [0; 32], String::new()).with_kind(kind)
    }

    /// A tree with one held file under a directory and one free file at the top.
    fn tree() -> Node {
        let mut root = Node::new(String::new());
        root.insert(
            &LayoutPath::new("Props/hero.psd").expect("a path"),
            Uuid::from_u128(1),
            data(Some("alice"), EntryKind::File),
        );
        root.insert(
            &LayoutPath::new("Notes.txt").expect("a path"),
            Uuid::from_u128(2),
            data(None, EntryKind::File),
        );

        root
    }

    #[test]
    fn a_tree_is_one_pass_in_name_order() {
        let root = tree();
        let mut rows = Vec::new();
        root.push_children(
            0,
            &Filter {
                owner: Owner::All,
                kind: None,
            },
            &mut rows,
        );

        let paths: Vec<&str> = rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, ["Notes.txt", "Props", "Props/hero.psd"]);
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[2].depth, 1);
        assert!(rows[1].directory);
    }

    #[test]
    fn a_filter_keeps_the_directories_above_a_match() {
        let root = tree();

        let mut free = Vec::new();
        root.push_children(
            0,
            &Filter {
                owner: Owner::Free,
                kind: None,
            },
            &mut free,
        );
        let paths: Vec<&str> = free.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, ["Notes.txt"]);

        let mut held = Vec::new();
        root.push_children(
            0,
            &Filter {
                owner: Owner::Named("alice".to_owned()),
                kind: Some(EntryKind::File),
            },
            &mut held,
        );
        let paths: Vec<&str> = held.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, ["Props", "Props/hero.psd"]);
    }

    #[test]
    fn a_group_puts_the_paths_of_one_holder_under_them() {
        let entries = vec![(
            LayoutPath::new("Props/hero.psd").expect("a path"),
            Uuid::from_u128(1),
            data(Some("alice"), EntryKind::File),
        )];
        let group = group(Some("alice".to_owned()), &entries, true);

        assert_eq!(group.count, 1);
        assert!(group.admin);
        assert_eq!(group.rows.len(), 2);
        assert_eq!(group.rows[0].path, "Props");
        assert_eq!(group.rows[0].depth, 1);
        assert_eq!(group.rows[1].path, "Props/hero.psd");
        assert_eq!(group.rows[1].depth, 2);
    }
}
