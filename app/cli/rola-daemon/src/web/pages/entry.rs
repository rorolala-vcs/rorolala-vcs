//! The entry page: one entry's fields, its version chain, and its tree.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use librorolala::{
    layout::{EntryKind, LayoutPath, MutableData},
    storage::Key,
    tree::{NodeEntryKind, NodeSource as _, read_storage},
    vcs::{Hash, VCSIndex, VCSIndexObject, VCSWrite as _, Variant, Version},
};
use rorolala_vault::INDEX_DIR;
use uuid::Uuid;

use crate::web::{
    page::{Shell, Tab, escape, hash_link, query_escape, short},
    pages::{ViewQuery, entries_count, kind_name, owner_cell, preference_cell, version_label},
    text::WebText,
    view::VaultView,
};

/// Which tab of an entry page is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryTab {
    /// The entry's fields.
    Entry,
    /// The entry's version chain.
    Versions,
    /// The root node of a tree entry.
    Tree,
}

/// Why an entry page could not be drawn.
pub enum EntryError {
    /// The UUID names nothing in the Layout.
    NotFound,
    /// The Tree tab was asked for an entry that is a file.
    NoTree,
}

/// The entry page of one UUID, with `tab` open.
///
/// # Errors
///
/// Returns [`EntryError::NotFound`] when the UUID names no entry, and [`EntryError::NoTree`] when
/// the Tree tab is asked for a file entry.
pub async fn render(
    view: &VaultView,
    shell: &Shell<'_>,
    uuid: Uuid,
    tab: EntryTab,
    _query: &ViewQuery,
) -> Result<String, EntryError> {
    let text = shell.text();
    let Some(layout) = &view.layout else {
        return Err(EntryError::NotFound);
    };
    let Some(data) = layout.entry(uuid) else {
        return Err(EntryError::NotFound);
    };
    if tab == EntryTab::Tree && data.kind() != EntryKind::Tree {
        return Err(EntryError::NoTree);
    }

    let path = layout.path_of(uuid);
    let index = VCSIndex::at(view.root().join(INDEX_DIR));

    let mut body = String::from("<section class=\"panel\">");
    let name = path.as_ref().map_or_else(
        || uuid.to_string(),
        |path| {
            if path.is_root() {
                ".".to_owned()
            } else {
                path.as_str().to_owned()
            }
        },
    );
    let short_id = uuid.to_string();
    let _ = write!(
        body,
        "<div class=\"panel-head\"><h2>{}</h2><span class=\"muted\">{}</span></div>",
        escape(&name),
        escape(short_id.get(..8).unwrap_or(&short_id))
    );

    write_subtabs(&mut body, view, text, uuid, data.kind(), tab);

    match tab {
        EntryTab::Entry => {
            write_entry(
                &mut body,
                view,
                text,
                uuid,
                path.as_ref(),
                &data,
                index.as_ref(),
            )
            .await;
        }
        EntryTab::Versions => {
            write_versions(&mut body, view, text, &data, index.as_ref()).await;
        }
        EntryTab::Tree => {
            write_tree(&mut body, view, text, &data).await;
        }
    }

    body.push_str("</section>");

    Ok(shell.vault(&view.namespace, &view.config, Tab::Layout, &body))
}

/// The Entry, Versions and Tree tabs of an entry page.
fn write_subtabs(
    out: &mut String,
    view: &VaultView,
    text: &WebText,
    uuid: Uuid,
    kind: EntryKind,
    active: EntryTab,
) {
    let base = format!("/{}/entries/{uuid}/", query_escape(&view.namespace));

    out.push_str("<nav class=\"subtabs\" aria-label=\"Entry views\">");
    subtab(out, &base, &text.entry_entry, active == EntryTab::Entry);
    subtab(
        out,
        &format!("{base}versions/"),
        &text.entry_versions,
        active == EntryTab::Versions,
    );
    if kind == EntryKind::Tree {
        subtab(
            out,
            &format!("{base}tree/"),
            &text.entry_tree,
            active == EntryTab::Tree,
        );
    }
    out.push_str("</nav>");
}

/// One entry subtab.
fn subtab(out: &mut String, href: &str, label: &str, active: bool) {
    let class = if active { "tab is-on" } else { "tab" };
    let _ = write!(
        out,
        "<a class=\"{class}\" href=\"{}\">{}</a>",
        escape(href),
        escape(label)
    );
}

/// The Entry tab: the fields the Layout and the index keep.
async fn write_entry(
    out: &mut String,
    view: &VaultView,
    text: &WebText,
    uuid: Uuid,
    path: Option<&LayoutPath>,
    data: &MutableData,
    index: Option<&VCSIndex>,
) {
    let version = Key::new(data.version());
    let number = match index {
        Some(index) => match read_version(index, version).await {
            Some(version) => index.version_num(&version).await.ok(),
            None => None,
        },
        None => None,
    };
    let content = match index {
        Some(index) => read_storage(index, &data.version()).await.ok(),
        None => None,
    };

    out.push_str("<dl class=\"fields\">");
    field(
        out,
        &text.field_path,
        &path.map_or_else(|| text.none.clone(), ToString::to_string),
    );
    field(out, &text.field_uuid, &uuid.to_string());
    field(out, &text.field_kind, kind_name(data, text));
    field_html(
        out,
        &text.field_owner,
        &owner_cell(&view.namespace, data, text),
    );
    field_html(
        out,
        &text.field_version,
        &format!(
            "{} <span class=\"muted\">{}</span>",
            hash_link(&version.hex(), None),
            number.map_or_else(|| text.unknown.clone(), |number| format!("V{number}"))
        ),
    );
    field(out, &text.field_description, data.description());
    field_html(out, &text.field_preference, &preference_cell(data, text));
    field_html(
        out,
        &text.field_content,
        &content.map_or_else(
            || format!("<span class=\"muted\">{}</span>", escape(&text.none)),
            |key| {
                hash_link(
                    &key.hex(),
                    Some(&format!(
                        "/{}/index/#storage",
                        query_escape(&view.namespace)
                    )),
                )
            },
        ),
    );
    out.push_str("</dl>");
}

/// One field with text that is escaped here.
fn field(out: &mut String, label: &str, value: &str) {
    field_html(out, label, &escape(value));
}

/// One field with markup that is already safe.
fn field_html(out: &mut String, label: &str, value: &str) {
    let _ = write!(out, "<dt>{}</dt><dd>{value}</dd>", escape(label));
}

/// The version stored under `key`, when it reads as one.
async fn read_version(index: &VCSIndex, key: Hash) -> Option<Version> {
    index
        .read(key)
        .await
        .ok()
        .and_then(|object| object.expect_version().ok())
}

/// The variant stored under `key`, when it reads as one.
async fn read_variant(index: &VCSIndex, key: Hash) -> Option<Variant> {
    index
        .read(key)
        .await
        .ok()
        .and_then(|object| object.expect_variant().ok())
}

/// The versions an entry has, from the one it is at back to the first.
struct ChainRow {
    /// The hash of the version.
    version: Hash,
    /// The variant the version points at.
    variant: Variant,
}

/// The text objects and variants one page needs, read in one pass.
struct Objects {
    /// The creator text, by hash.
    creators: BTreeMap<Hash, String>,
    /// The message text, by hash.
    messages: BTreeMap<Hash, String>,
    /// Every variant, by hash.
    variants: BTreeMap<Hash, Variant>,
    /// Every variant some version points at.
    referenced: BTreeSet<Hash>,
}

/// The Versions tab: the chain, and the variants based on it that no version points at.
async fn write_versions(
    out: &mut String,
    view: &VaultView,
    text: &WebText,
    data: &MutableData,
    index: Option<&VCSIndex>,
) {
    let Some(index) = index else {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.index_empty));
        return;
    };

    let mut rows: Vec<ChainRow> = Vec::new();
    let mut current = Key::new(data.version());
    let mut complete = false;

    while let Some(version) = read_version(index, current).await {
        if version.is_root() {
            complete = true;
            break;
        }
        let Some(variant) = read_variant(index, Hash::new(*version.variant())).await else {
            break;
        };

        let base = Hash::new(*variant.base_version());
        rows.push(ChainRow {
            version: current,
            variant,
        });
        current = base;
    }

    if rows.is_empty() {
        let _ = write!(
            out,
            "<p class=\"note\">{}</p>",
            escape(&text.versions_empty)
        );
        return;
    }

    // A complete walk reaches the root, so the last row is V0 and the first is the entry's version.
    let numbers: BTreeMap<Hash, u64> = if complete {
        let count = u64::try_from(rows.len()).unwrap_or(u64::MAX);

        rows.iter()
            .enumerate()
            .map(|(at, row)| {
                let at = u64::try_from(at).unwrap_or(u64::MAX);

                (row.version, count.saturating_sub(1).saturating_sub(at))
            })
            .collect()
    } else {
        BTreeMap::new()
    };

    let objects = index.read_objects().await.ok();
    let objects = objects.as_ref().map_or_else(
        || Objects {
            creators: BTreeMap::new(),
            messages: BTreeMap::new(),
            variants: BTreeMap::new(),
            referenced: BTreeSet::new(),
        },
        |objects| collect_objects(objects),
    );

    write_chain(out, view, text, &rows, &numbers, &objects);
    write_unjoined(out, view, text, &rows, &numbers, &objects);
}

/// The text objects and variants, read out of the index in one pass.
fn collect_objects(objects: &[(Hash, VCSIndexObject)]) -> Objects {
    let mut creators = BTreeMap::new();
    let mut messages = BTreeMap::new();
    let mut variants = BTreeMap::new();
    let mut referenced = BTreeSet::new();

    for (hash, object) in objects {
        match object {
            VCSIndexObject::Creator(creator) => {
                creators.insert(*hash, creator.read_to_string().to_owned());
            }
            VCSIndexObject::Message(message) => {
                messages.insert(*hash, message.read_to_string().to_owned());
            }
            VCSIndexObject::Variant(variant) => {
                variants.insert(*hash, variant.clone());
            }
            VCSIndexObject::Version(version) => {
                referenced.insert(Hash::new(*version.variant()));
            }
        }
    }

    Objects {
        creators,
        messages,
        variants,
        referenced,
    }
}

/// The chain table.
fn write_chain(
    out: &mut String,
    view: &VaultView,
    text: &WebText,
    rows: &[ChainRow],
    numbers: &BTreeMap<Hash, u64>,
    objects: &Objects,
) {
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [
        &text.col_number,
        &text.col_version,
        &text.col_variant,
        &text.col_creator,
        &text.col_message,
        &text.col_base,
        &text.col_join,
        &text.col_storage,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for row in rows {
        let hex = row.version.hex();
        let number = numbers.get(&row.version).map_or_else(
            || text.unknown.clone(),
            |number| version_label(*number, text),
        );
        let base = Hash::new(*row.variant.base_version());
        let base_cell = if base == Version::root().hash() {
            format!("<span class=\"muted\">{}</span>", escape(&text.root))
        } else {
            numbers.get(&base).map_or_else(
                || format!("<span class=\"muted\">{}</span>", escape(&text.unknown)),
                |number| format!("<a class=\"hash\" href=\"#{}\">V{number}</a>", base.hex()),
            )
        };

        let _ = write!(
            out,
            "<tr id=\"{hex}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{base_cell}</td><td>{}</td><td>{}</td></tr>",
            escape(&number),
            hash_link(&hex, None),
            hash_link(&row.variant.hash().hex(), None),
            escape(&text_at(*row.variant.creator(), &objects.creators, text)),
            escape(&text_at(*row.variant.message(), &objects.messages, text)),
            row.variant.join().map_or_else(
                || format!("<span class=\"muted\">{}</span>", escape(&text.none)),
                |join| hash_link(&Key::new(*join).hex(), None),
            ),
            hash_link(
                &Key::new(*row.variant.storage_hash()).hex(),
                Some(&format!(
                    "/{}/index/#storage",
                    query_escape(&view.namespace)
                ))
            )
        );
    }

    out.push_str("</tbody></table></div>");
}

/// One text object's text, or its short hash when the index does not hold it.
fn text_at(hash: [u8; 32], texts: &BTreeMap<Hash, String>, text: &WebText) -> String {
    let key = Hash::new(hash);

    texts.get(&key).map_or_else(
        || short(&key.hex()).to_owned(),
        |value| {
            if value.is_empty() {
                text.unknown.clone()
            } else {
                value.clone()
            }
        },
    )
}

/// The variants based on this chain that no version points at.
fn write_unjoined(
    out: &mut String,
    view: &VaultView,
    text: &WebText,
    rows: &[ChainRow],
    numbers: &BTreeMap<Hash, u64>,
    objects: &Objects,
) {
    let chain: BTreeSet<Hash> = rows.iter().map(|row| row.version).collect();

    let unjoined: Vec<(&Hash, &Variant)> = objects
        .variants
        .iter()
        .filter(|(hash, variant)| {
            !objects.referenced.contains(*hash)
                && chain.contains(&Hash::new(*variant.base_version()))
        })
        .collect();

    if unjoined.is_empty() {
        return;
    }

    let _ = write!(out, "<h3>{}</h3>", escape(&text.versions_unjoined));
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [
        &text.versions_based_on,
        &text.col_variant,
        &text.col_creator,
        &text.col_message,
        &text.col_storage,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for (hash, variant) in unjoined {
        let base = Hash::new(*variant.base_version());
        let number = numbers.get(&base).map_or_else(
            || text.unknown.clone(),
            |number| version_label(*number, text),
        );

        let _ = write!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&number),
            hash_link(&hash.hex(), None),
            escape(&text_at(*variant.creator(), &objects.creators, text)),
            escape(&text_at(*variant.message(), &objects.messages, text)),
            hash_link(
                &Key::new(*variant.storage_hash()).hex(),
                Some(&format!(
                    "/{}/index/#storage",
                    query_escape(&view.namespace)
                ))
            )
        );
    }

    out.push_str("</tbody></table></div>");
}

/// The Tree tab: the root node and the names directly under it.
async fn write_tree(out: &mut String, view: &VaultView, text: &WebText, data: &MutableData) {
    let Some(index) = VCSIndex::at(view.root().join(INDEX_DIR)) else {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.index_empty));
        return;
    };
    let Ok(root) = read_storage(&index, &data.version()).await else {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.err_tree));
        return;
    };
    let Ok(store) = view.vault.storage_set() else {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.err_storage));
        return;
    };
    let Ok(node) = store.node(&root).await else {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.err_tree));
        return;
    };

    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [
        &text.col_node,
        &text.col_entry,
        &text.col_kind,
        &text.col_points_to,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    let _ = write!(
        out,
        "<tr><td>{}</td><td>.</td><td>{}</td><td>{}</td></tr>",
        hash_link(&root.hex(), None),
        escape(&text.kind_directory),
        escape(&entries_count(node.entries().len()))
    );

    for entry in node.entries() {
        let (kind, points) = match entry.kind() {
            NodeEntryKind::File { storage, .. } => (
                text.kind_file.as_str(),
                hash_link(
                    &storage.hex(),
                    Some(&format!(
                        "/{}/index/#storage",
                        query_escape(&view.namespace)
                    )),
                ),
            ),
            NodeEntryKind::Directory { node } => (
                text.kind_directory.as_str(),
                hash_link(
                    &node.hex(),
                    Some(&format!("/{}/index/#trees", query_escape(&view.namespace))),
                ),
            ),
            NodeEntryKind::Symlink { target } => (text.kind_symlink.as_str(), escape(target)),
            NodeEntryKind::Entry { record } => (
                text.kind_entry.as_str(),
                hash_link(
                    &record.projection().hex(),
                    Some(&format!(
                        "/{}/index/#{}",
                        query_escape(&view.namespace),
                        if record.is_tree() { "trees" } else { "storage" }
                    )),
                ),
            ),
        };

        let _ = write!(
            out,
            "<tr><td></td><td>{}</td><td>{}</td><td>{points}</td></tr>",
            escape(entry.name()),
            escape(kind)
        );
    }

    out.push_str("</tbody></table></div>");

    if node.entries().is_empty() {
        let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.tree_empty));
    }
}
