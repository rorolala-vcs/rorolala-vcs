//! The pages a namespace serves.

pub mod entry;
pub mod index;
pub mod layout;
pub mod members;

use librorolala::{layout::MutableData, storage::Key};
use rust_i18n::t;
use uuid::Uuid;

use crate::web::{
    page::{escape, hash_link, query_escape},
    text::WebText,
    view::Row,
};

/// The query a Layout page reads.
#[derive(Debug, serde::Deserialize)]
pub struct LayoutQuery {
    /// The holder to keep.
    pub(crate) owner: Option<String>,
    /// The kind to keep.
    pub(crate) kind: Option<String>,
    /// The colour scheme.
    pub(crate) theme: Option<String>,
}

/// The query every other page reads.
#[derive(Debug, serde::Deserialize)]
pub struct ViewQuery {
    /// The colour scheme.
    pub(crate) theme: Option<String>,
}

/// The route of one entry's Entry tab.
pub fn entry_href(namespace: &str, id: Uuid) -> String {
    format!("/{}/entries/{id}/", query_escape(namespace))
}

/// The route of one entry's Versions tab.
pub fn versions_href(namespace: &str, id: Uuid) -> String {
    format!("/{}/entries/{id}/versions/", query_escape(namespace))
}

/// The route of the Layout tab, keeping only one holder.
pub fn owner_href(namespace: &str, owner: &str) -> String {
    format!(
        "/{}/?owner={}",
        query_escape(namespace),
        query_escape(owner)
    )
}

/// The name a row is drawn with, and the slash a directory carries.
pub fn row_name(row: &Row) -> String {
    let mut name = if row.path.is_empty() {
        ".".to_owned()
    } else {
        row.path
            .rsplit('/')
            .next()
            .map_or_else(String::new, ToOwned::to_owned)
    };

    if row.directory {
        name.push('/');
    }

    name
}

/// The kind a row is, or the muted word for a directory only the paths make.
pub fn row_kind(row: &Row, text: &WebText) -> String {
    row.data.as_ref().map_or_else(
        || {
            format!(
                "<span class=\"muted\">{}</span>",
                escape(&text.kind_directory)
            )
        },
        |data| escape(kind_name(data, text)),
    )
}

/// The word an entry's kind is drawn with.
pub fn kind_name<'a>(data: &MutableData, text: &'a WebText) -> &'a str {
    match data.kind() {
        librorolala::layout::EntryKind::File => &text.kind_file,
        librorolala::layout::EntryKind::Tree => &text.kind_tree,
    }
}

/// The holder of `data`, as a link to the Layout tab that keeps it.
pub fn owner_cell(namespace: &str, data: &MutableData, text: &WebText) -> String {
    data.owner().map_or_else(
        || format!("<span class=\"muted\">{}</span>", escape(&text.owner_free)),
        |owner| {
            format!(
                "<a href=\"{}\">{}</a>",
                escape(&owner_href(namespace, owner)),
                escape(owner)
            )
        },
    )
}

/// The version hash of `data`, drawn short and linked to its Versions tab.
pub fn version_cell(namespace: &str, id: Uuid, data: &MutableData) -> String {
    hash_link(
        &Key::new(data.version()).hex(),
        Some(&versions_href(namespace, id)),
    )
}

/// The UUID of an entry, drawn short and linked to its Entry tab.
pub fn uuid_cell(namespace: &str, id: Uuid) -> String {
    let full = id.to_string();
    let shown = full.get(..8).unwrap_or(&full);

    format!(
        "<a class=\"hash\" href=\"{}\" title=\"{full}\">{shown}</a>",
        escape(&entry_href(namespace, id))
    )
}

/// The chunking preference of `data`, or the muted word for none.
pub fn preference_cell(data: &MutableData, text: &WebText) -> String {
    data.preference().map_or_else(
        || format!("<span class=\"muted\">{}</span>", escape(&text.none)),
        |preference| format!("<code>{}</code>", escape(preference)),
    )
}

/// The name a version number is drawn with, with the root named rather than numbered.
pub fn version_label(number: u64, text: &WebText) -> String {
    if number == librorolala::vcs::ROOT_VERSION {
        text.root.clone()
    } else {
        format!("V{number}")
    }
}

/// How many entries a heading counts, in the run's language.
pub fn entries_count(count: usize) -> String {
    if count == 1 {
        t!("web.count.entry").to_string()
    } else {
        t!("web.count.entries", count = count).to_string()
    }
}

/// One filter chip.
pub fn chip(label: &str, href: &str, active: bool) -> String {
    let class = if active { "chip is-on" } else { "chip" };

    format!(
        "<a class=\"{class}\" href=\"{}\">{}</a>",
        escape(href),
        escape(label)
    )
}
