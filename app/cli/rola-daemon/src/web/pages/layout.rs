//! The Layout tab: one tree of every path, drawn in one pass.

use std::{collections::BTreeSet, fmt::Write as _};

use librorolala::layout::{EntryKind, Layout};
use rust_i18n::t;

use crate::web::{
    page::{Shell, Tab, depth, escape, query_escape},
    pages::{
        LayoutQuery, chip, entry_href, owner_cell, preference_cell, row_kind, row_name, uuid_cell,
        version_cell,
    },
    text::WebText,
    view::{Filter, Owner, VaultView, layout_rows},
};

/// The Layout tab of one Vault.
pub fn render(view: &VaultView, shell: &Shell<'_>, query: &LayoutQuery) -> String {
    let text = shell.text();
    let mut body = String::from("<section class=\"panel\">");

    let _ = write!(
        body,
        "<div class=\"panel-head\"><h2>{}</h2></div>",
        escape(&text.tab_layout)
    );

    write_filters(&mut body, view, text, query);

    match &view.layout {
        Some(layout) => {
            let rows = layout_rows(layout, &filter_of(query));
            write_table(&mut body, view, text, &rows);
            write_orphans(&mut body, layout, text);
        }
        None => {
            let _ = write!(body, "<p class=\"note\">{}</p>", escape(&text.layout_empty));
        }
    }

    body.push_str("</section>");

    shell.vault(&view.namespace, &view.config, Tab::Layout, &body)
}

/// The owner and kind a page keeps, from its query.
fn filter_of(query: &LayoutQuery) -> Filter {
    let owner = match query.owner.as_deref() {
        Some("free") => Owner::Free,
        Some(name) if name != "all" && !name.is_empty() => Owner::Named(name.to_owned()),
        _ => Owner::All,
    };

    let kind = match query.kind.as_deref() {
        Some("file") => Some(EntryKind::File),
        Some("tree") => Some(EntryKind::Tree),
        _ => None,
    };

    Filter { owner, kind }
}

/// The holder and kind chips above the tree.
fn write_filters(out: &mut String, view: &VaultView, text: &WebText, query: &LayoutQuery) {
    let owner = query.owner.as_deref().unwrap_or("all");
    let kind = query.kind.as_deref();

    let mut owners = BTreeSet::new();
    if let Some(layout) = &view.layout {
        for (_, data) in layout.entries() {
            if let Some(owner) = data.owner() {
                owners.insert(owner.to_owned());
            }
        }
    }

    out.push_str("<div class=\"filters\">");
    let _ = write!(
        out,
        "<span class=\"label\">{}</span>",
        escape(&text.col_owner)
    );
    out.push_str(&chip(
        &text.owner_all,
        &filter_href("all", kind, query.theme.as_deref()),
        owner == "all",
    ));
    out.push_str(&chip(
        &text.owner_free,
        &filter_href("free", kind, query.theme.as_deref()),
        owner == "free",
    ));
    for name in owners {
        out.push_str(&chip(
            &name,
            &filter_href(&name, kind, query.theme.as_deref()),
            owner == name,
        ));
    }

    let _ = write!(
        out,
        "<span class=\"label\">{}</span>",
        escape(&text.col_kind)
    );
    for (name, label, wanted) in [
        (None, text.owner_all.as_str(), kind.is_none()),
        (Some("file"), text.kind_file.as_str(), kind == Some("file")),
        (Some("tree"), text.kind_tree.as_str(), kind == Some("tree")),
    ] {
        out.push_str(&chip(
            label,
            &filter_href(owner, name, query.theme.as_deref()),
            wanted,
        ));
    }
    out.push_str("</div>");
}

/// One filter link, keeping the other filters and the theme the request named.
fn filter_href(owner: &str, kind: Option<&str>, theme: Option<&str>) -> String {
    let mut href = format!("?owner={}", query_escape(owner));
    if let Some(kind) = kind {
        let _ = write!(href, "&kind={}", query_escape(kind));
    }
    if let Some(theme) = theme {
        let _ = write!(href, "&theme={}", query_escape(theme));
    }

    href
}

/// The tree table.
fn write_table(out: &mut String, view: &VaultView, text: &WebText, rows: &[crate::web::view::Row]) {
    out.push_str("<div class=\"scroll\"><table class=\"listing tree\"><thead><tr>");
    for header in [
        &text.col_path,
        &text.col_kind,
        &text.col_owner,
        &text.col_version,
        &text.col_uuid,
        &text.col_preference,
        &text.col_description,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for row in rows {
        write_row(out, view, text, row);
    }

    out.push_str("</tbody></table></div>");
}

/// One row, with the cells only an entry has.
fn write_row(out: &mut String, view: &VaultView, text: &WebText, row: &crate::web::view::Row) {
    let name = row_name(row);
    let _ = write!(out, "<tr><td style=\"{}\">", depth(row.depth));
    match (row.id, row.data.as_ref()) {
        (Some(id), Some(_)) => {
            let _ = write!(
                out,
                "<a href=\"{}\">{}</a>",
                escape(&entry_href(&view.namespace, id)),
                escape(&name)
            );
        }
        _ => {
            let _ = write!(out, "<span class=\"muted\">{}</span>", escape(&name));
        }
    }
    out.push_str("</td>");

    let _ = write!(out, "<td>{}</td>", row_kind(row, text));

    if let (Some(id), Some(data)) = (row.id, row.data.as_ref()) {
        let _ = write!(out, "<td>{}</td>", owner_cell(&view.namespace, data, text));
        let _ = write!(out, "<td>{}</td>", version_cell(&view.namespace, id, data));
        let _ = write!(out, "<td>{}</td>", uuid_cell(&view.namespace, id));
        let _ = write!(out, "<td>{}</td>", preference_cell(data, text));
        let _ = write!(out, "<td>{}</td>", escape(data.description()));
    } else {
        out.push_str("<td></td><td></td><td></td><td></td><td></td>");
    }

    out.push_str("</tr>");
}

/// The line and lists for the entries and paths that are half-made.
fn write_orphans(out: &mut String, layout: &Layout, text: &WebText) {
    let orphans = layout.orphans();
    if orphans.without_path.is_empty() && orphans.without_entry.is_empty() {
        return;
    }

    let entries = if orphans.without_path.len() == 1 {
        t!("web.orphans.entry_without_path").to_string()
    } else {
        t!(
            "web.orphans.entries_without_path",
            count = orphans.without_path.len()
        )
        .to_string()
    };
    let paths = if orphans.without_entry.len() == 1 {
        t!("web.orphans.path_without_entry").to_string()
    } else {
        t!(
            "web.orphans.paths_without_entry",
            count = orphans.without_entry.len()
        )
        .to_string()
    };
    let line = t!("web.orphans.line", entries = entries, paths = paths).to_string();

    let _ = write!(
        out,
        "<p class=\"note\">{} {}</p>",
        escape(&text.orphans),
        escape(&line)
    );

    if !orphans.without_path.is_empty() || !orphans.without_entry.is_empty() {
        out.push_str("<ul class=\"note muted\">");
        for id in &orphans.without_path {
            let _ = write!(out, "<li><code>{id}</code></li>");
        }
        for path in &orphans.without_entry {
            let _ = write!(out, "<li><code>{}</code></li>", escape(&path.to_string()));
        }
        out.push_str("</ul>");
    }
}
