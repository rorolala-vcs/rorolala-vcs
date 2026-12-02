//! The Members tab: the same entries, grouped by the account that holds them.

use std::fmt::Write as _;

use crate::web::{
    page::{Shell, Tab, depth, escape},
    pages::{ViewQuery, entries_count, entry_href, row_kind, row_name, version_cell},
    text::WebText,
    view::{Group, Row, VaultView, member_groups},
};

/// The Members tab of one Vault.
pub fn render(view: &VaultView, shell: &Shell<'_>, _query: &ViewQuery) -> String {
    let text = shell.text();
    let mut body = String::from("<section class=\"panel\">");

    let _ = write!(
        body,
        "<div class=\"panel-head\"><h2>{}</h2></div>",
        escape(&text.members_title)
    );

    match &view.layout {
        Some(layout) => {
            let admins: Vec<String> = (0..view.config.admin_count())
                .map(|at| view.config.admin_at(at))
                .collect();
            let groups = member_groups(layout, &admins);
            if groups.is_empty() {
                let _ = write!(
                    body,
                    "<p class=\"note\">{}</p>",
                    escape(&text.members_empty)
                );
            } else {
                write_table(&mut body, view, text, &groups);
            }
        }
        None => {
            let _ = write!(body, "<p class=\"note\">{}</p>", escape(&text.layout_empty));
        }
    }

    body.push_str("</section>");

    shell.vault(&view.namespace, &view.config, Tab::Members, &body)
}

/// The grouped tree.
fn write_table(out: &mut String, view: &VaultView, text: &WebText, groups: &[Group]) {
    out.push_str("<div class=\"scroll\"><table class=\"listing tree\"><thead><tr>");
    for header in [
        &text.col_path,
        &text.col_kind,
        &text.col_version,
        &text.col_description,
    ] {
        let _ = write!(out, "<th>{}</th>", escape(header));
    }
    out.push_str("</tr></thead><tbody>");

    for group in groups {
        write_head(out, text, group);
        for row in &group.rows {
            write_row(out, view, text, row);
        }
    }

    out.push_str("</tbody></table></div>");
}

/// One member's row, above the tree they hold.
fn write_head(out: &mut String, text: &WebText, group: &Group) {
    let name = group
        .owner
        .as_ref()
        .map_or_else(|| "?/".to_owned(), |owner| format!("{owner}/"));

    let _ = write!(
        out,
        "<tr class=\"member-row\"><td style=\"{}\"><strong>{}</strong>",
        depth(0),
        escape(&name)
    );
    if group.owner.is_none() {
        let _ = write!(
            out,
            " <span class=\"muted\">{}</span>",
            escape(&text.members_free)
        );
    }
    out.push_str("</td>");

    let _ = write!(
        out,
        "<td>{}</td><td><span class=\"muted\">{}</span></td><td>",
        escape(&text.members_member),
        escape(&entries_count(group.count))
    );
    if group.admin {
        out.push_str(&escape(&text.members_admin));
    } else if group.owner.is_none() {
        let _ = write!(
            out,
            "<span class=\"muted\">{}</span>",
            escape(&text.members_no_holder)
        );
    }
    out.push_str("</td></tr>");
}

/// One row of a member's tree.
fn write_row(out: &mut String, view: &VaultView, text: &WebText, row: &Row) {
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
        let _ = write!(out, "<td>{}</td>", version_cell(&view.namespace, id, data));
        let _ = write!(out, "<td>{}</td>", escape(data.description()));
    } else {
        out.push_str("<td></td><td></td>");
    }

    out.push_str("</tr>");
}
