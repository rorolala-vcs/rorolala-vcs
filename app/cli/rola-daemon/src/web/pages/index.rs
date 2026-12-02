//! The Index tab: the server's object table, grouped by kind.

use std::{collections::BTreeMap, fmt::Write as _};

use librorolala::{
    layout::EntryKind,
    storage::{Key, StorageSet},
    tree::{NodeSource as _, read_storage},
    vcs::{Hash, VCSIndex, VCSIndexObject, Variant, Version},
};
use rorolala_vault::INDEX_DIR;
use rust_i18n::t;

use crate::web::{
    page::{Shell, Tab, escape, hash_link, short},
    pages::{ViewQuery, entries_count, version_label},
    text::WebText,
    view::VaultView,
};

/// Why the Index tab could not be drawn.
pub enum IndexError {
    /// The objects are there and one of them could not be read.
    Unreadable,
}

/// The Index tab of one Vault.
///
/// # Errors
///
/// Returns [`IndexError::Unreadable`] when the index is there and its objects cannot be read.
pub async fn render(
    view: &VaultView,
    shell: &Shell<'_>,
    _query: &ViewQuery,
) -> Result<String, IndexError> {
    let text = shell.text();
    let Some(index) = VCSIndex::at(view.root().join(INDEX_DIR)) else {
        let body = format!(
            "<section class=\"panel\"><div class=\"panel-head\"><h2>{}</h2></div><p class=\"note\">{}</p></section>",
            escape(&text.index_title),
            escape(&text.index_empty)
        );

        return Ok(shell.vault(&view.namespace, &view.config, Tab::Index, &body));
    };

    let objects = index
        .read_objects()
        .await
        .map_err(|_| IndexError::Unreadable)?;

    let mut versions: Vec<(Hash, Version)> = Vec::new();
    let mut variants: Vec<(Hash, Variant)> = Vec::new();
    let mut creators: Vec<(Hash, String)> = Vec::new();
    let mut messages: Vec<(Hash, String)> = Vec::new();

    for (hash, object) in objects {
        match object {
            VCSIndexObject::Version(version) => versions.push((hash, version)),
            VCSIndexObject::Variant(variant) => variants.push((hash, variant)),
            VCSIndexObject::Creator(creator) => {
                creators.push((hash, creator.read_to_string().to_owned()));
            }
            VCSIndexObject::Message(message) => {
                messages.push((hash, message.read_to_string().to_owned()));
            }
        }
    }

    let mut numbers: BTreeMap<Hash, u64> = BTreeMap::new();
    for (hash, version) in &versions {
        if let Ok(number) = index.version_num(version).await {
            numbers.insert(*hash, number);
        }
    }

    let creator_text: BTreeMap<Hash, &str> = creators
        .iter()
        .map(|(hash, text)| (*hash, text.as_str()))
        .collect();
    let message_text: BTreeMap<Hash, &str> = messages
        .iter()
        .map(|(hash, text)| (*hash, text.as_str()))
        .collect();

    let storage = view.vault.storage_set().ok();
    let keys = match &storage {
        Some(store) => store.list_all_keys().await.ok(),
        None => None,
    };
    let manifests = match &storage {
        Some(store) => store.list_manifest_keys().await.ok(),
        None => None,
    };

    let mut references: BTreeMap<Key, usize> = BTreeMap::new();
    for (_, variant) in &variants {
        *references
            .entry(Key::new(*variant.storage_hash()))
            .or_default() += 1;
    }

    let trees = tree_roots(view, &index, storage.as_ref()).await;

    let mut body = String::new();
    write_versions(&mut body, text, &versions, &numbers);
    write_variants(
        &mut body,
        text,
        &variants,
        &numbers,
        &creator_text,
        &message_text,
    );
    write_texts(&mut body, text, &text.index_creators, &creators);
    write_texts(&mut body, text, &text.index_messages, &messages);
    write_storage(&mut body, text, keys.as_deref(), &references);
    write_manifests(&mut body, text, manifests.as_deref());
    write_trees(&mut body, text, &trees);

    Ok(shell.vault(&view.namespace, &view.config, Tab::Index, &body))
}

/// One tree entry, with the root node its current version names.
struct TreeRoot {
    /// The Layout path the entry is at, or nothing when it has none.
    path: Option<String>,
    /// The root node's key, when the index and store can answer.
    root: Option<Key>,
    /// How many entries the root node holds.
    count: Option<usize>,
}

/// The tree entries of the Layout, with their root nodes and direct child counts.
async fn tree_roots(
    view: &VaultView,
    index: &VCSIndex,
    storage: Option<&StorageSet>,
) -> Vec<TreeRoot> {
    let Some(layout) = &view.layout else {
        return Vec::new();
    };

    let mut trees = Vec::new();
    for (id, data) in layout.entries() {
        if data.kind() != EntryKind::Tree {
            continue;
        }

        let version = data.version();
        let root = read_storage(index, &version).await.ok();
        let count = match (storage, root) {
            (Some(store), Some(root)) => store
                .node(&root)
                .await
                .ok()
                .map(|node| node.entries().len()),
            _ => None,
        };

        trees.push(TreeRoot {
            path: layout.path_of(id).map(|path| path.to_string()),
            root,
            count,
        });
    }

    trees
}

/// How many objects a section holds, in the run's language.
fn summary(count: usize) -> String {
    if count == 1 {
        t!("web.index.object").to_string()
    } else {
        t!("web.index.summary", count = count).to_string()
    }
}

/// A panel head with a heading and a count.
fn head(out: &mut String, title: &str, summary: &str) {
    let _ = write!(
        out,
        "<section class=\"panel\"><div class=\"panel-head\"><h2>{}</h2><span class=\"muted\">{}</span></div>",
        escape(title),
        escape(summary)
    );
}

/// The versions, numbered by walking each chain.
fn write_versions(
    out: &mut String,
    text: &WebText,
    versions: &[(Hash, Version)],
    numbers: &BTreeMap<Hash, u64>,
) {
    head(out, &text.index_versions, &summary(versions.len()));
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [&text.col_number, &text.col_version, &text.col_variant] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for (hash, version) in versions {
        let number = numbers.get(hash).map_or_else(
            || text.unknown.clone(),
            |number| version_label(*number, text),
        );
        let variant = if version.is_root() {
            format!("<span class=\"muted\">{}</span>", escape(&text.none))
        } else {
            hash_link(&Key::new(*version.variant()).hex(), Some("#variants"))
        };
        let _ = write!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{variant}</td></tr>",
            escape(&number),
            hash_link(&hash.hex(), None),
        );
    }

    out.push_str("</tbody></table></div></section>");
}

/// The variants, with the text of the creator and message each names.
fn write_variants(
    out: &mut String,
    text: &WebText,
    variants: &[(Hash, Variant)],
    numbers: &BTreeMap<Hash, u64>,
    creators: &BTreeMap<Hash, &str>,
    messages: &BTreeMap<Hash, &str>,
) {
    head(out, &text.index_variants, &summary(variants.len()));
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [
        &text.col_number,
        &text.col_variant,
        &text.col_base,
        &text.col_creator,
        &text.col_message,
        &text.col_storage,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for (hash, variant) in variants {
        let base = Hash::new(*variant.base_version());
        let number = numbers.get(&base).map_or_else(
            || text.unknown.clone(),
            |number| version_label(*number, text),
        );
        let creator = text_at(*variant.creator(), creators);
        let message = text_at(*variant.message(), messages);

        let _ = write!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&number),
            hash_link(&hash.hex(), None),
            hash_link(&base.hex(), Some("#versions")),
            escape(&creator),
            escape(&message),
            hash_link(&Key::new(*variant.storage_hash()).hex(), Some("#storage"))
        );
    }

    out.push_str("</tbody></table></div></section>");
}

/// The text a variant names, or the short hash when the text is not in the index.
fn text_at(hash: [u8; 32], texts: &BTreeMap<Hash, &str>) -> String {
    let key = Hash::new(hash);

    texts
        .get(&key)
        .map_or_else(|| short(&key.hex()).to_owned(), |text| (*text).to_owned())
}

/// The creator and message strings, with the hash each is held under.
fn write_texts(out: &mut String, text: &WebText, title: &str, texts: &[(Hash, String)]) {
    head(out, title, &summary(texts.len()));
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [title, text.col_text.as_str()] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for (hash, value) in texts {
        let _ = write!(
            out,
            "<tr><td>{}</td><td>{}</td></tr>",
            hash_link(&hash.hex(), None),
            escape(value)
        );
    }

    out.push_str("</tbody></table></div></section>");
}

/// The keys the store holds, with how many variants name each.
fn write_storage(
    out: &mut String,
    text: &WebText,
    keys: Option<&[Key]>,
    references: &BTreeMap<Key, usize>,
) {
    let count = keys.map_or(0, <[Key]>::len);

    head(out, &text.index_storage, &summary(count));
    match keys {
        Some(keys) => {
            out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
            for header in [&text.col_storage, &text.col_referenced_by] {
                let _ = write!(out, "<th>{}</th>", escape(header));
            }
            out.push_str("</tr></thead><tbody>");

            for key in keys {
                let count = references.get(key).copied().unwrap_or(0);
                let _ = write!(
                    out,
                    "<tr><td>{}</td><td>{count}</td></tr>",
                    hash_link(&key.hex(), None)
                );
            }

            out.push_str("</tbody></table></div>");
        }
        None => {
            let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.err_storage));
        }
    }
    out.push_str("</section>");
}

/// The manifest keys the store holds.
fn write_manifests(out: &mut String, text: &WebText, manifests: Option<&[Key]>) {
    let count = manifests.map_or(0, <[Key]>::len);

    head(out, &text.index_manifests, &summary(count));
    match manifests {
        Some(manifests) => {
            out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
            let _ = write!(out, "<th>{}</th>", escape(&text.col_storage));
            out.push_str("</tr></thead><tbody>");
            for key in manifests {
                let _ = write!(out, "<tr><td>{}</td></tr>", hash_link(&key.hex(), None));
            }
            out.push_str("</tbody></table></div>");
        }
        None => {
            let _ = write!(out, "<p class=\"note\">{}</p>", escape(&text.err_storage));
        }
    }
    out.push_str("</section>");
}

/// The tree entries of the Layout and the root node each names.
fn write_trees(out: &mut String, text: &WebText, trees: &[TreeRoot]) {
    head(out, &text.index_trees, &entries_count(trees.len()));
    out.push_str("<div class=\"scroll\"><table class=\"listing\"><thead><tr>");
    for header in [&text.col_root_of, &text.col_node, &text.col_entries] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for tree in trees {
        let path = tree.path.as_deref().unwrap_or(".");
        let root = tree.root.map_or_else(
            || format!("<span class=\"muted\">{}</span>", escape(&text.err_tree)),
            |key| hash_link(&key.hex(), None),
        );
        let count = tree.count.map_or_else(
            || format!("<span class=\"muted\">{}</span>", escape(&text.unknown)),
            |count| count.to_string(),
        );

        let _ = write!(
            out,
            "<tr><td>{}</td><td>{root}</td><td>{count}</td></tr>",
            escape(path)
        );
    }

    out.push_str("</tbody></table></div></section>");
}
