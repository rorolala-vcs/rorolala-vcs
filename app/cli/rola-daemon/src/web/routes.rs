//! The routes the web view answers.

use std::fmt::Write as _;

use axum::{
    Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::get,
};
use rorolala_daemon::Namespaces;
use rust_i18n::t;
use uuid::Uuid;

use crate::{
    web::{
        assets,
        page::{Shell, Theme, escape, query_escape},
        pages::{self, LayoutQuery, ViewQuery, entry::EntryTab, index::IndexError},
        state::WebState,
        view::{OpenError, VaultView},
    },
    web_options::WebStyle,
};

/// The router every request is answered by.
pub fn router(state: WebState) -> Router {
    Router::new()
        .route("/", get(machine))
        .route("/{namespace}/", get(layout))
        .route("/{namespace}/members/", get(members))
        .route("/{namespace}/index/", get(index))
        .route("/{namespace}/entries/{uuid}/", get(entry))
        .route("/{namespace}/entries/{uuid}/versions/", get(versions))
        .route("/{namespace}/entries/{uuid}/tree/", get(tree))
        .route("/assets/style.css", get(css_default))
        .route("/assets/style-drafting.css", get(css_drafting))
        .route("/assets/style-retro.css", get(css_retro))
        .route("/assets/override.css", get(css_override))
        .fallback(not_found)
        .with_state(state)
}

/// The machine's namespaces, with the Vault each one names.
async fn machine(State(state): State<WebState>, Query(query): Query<ViewQuery>) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::from_query(query.theme.as_deref()),
    };
    let text = shell.text();

    let Ok(namespaces) = Namespaces::read_serving(&state.registry, &state.preference) else {
        return internal(&shell, &text.err_namespaces);
    };

    let mut rows = String::new();
    for (namespace, path) in namespaces.iter() {
        let vault = rorolala_vault::read(path);
        let _ = write!(
            rows,
            "<tr><td><a href=\"/{}/\">{}</a></td>",
            escape(&query_escape(namespace)),
            escape(namespace)
        );
        if let Some(config) = vault {
            let mut admins = String::new();
            for at in 0..config.admin_count() {
                if !admins.is_empty() {
                    admins.push_str(", ");
                }
                admins.push_str(&config.admin_at(at));
            }
            let _ = write!(
                rows,
                "<td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(&config.name()),
                escape(&config.description()),
                escape(&admins)
            );
        } else {
            let _ = write!(
                rows,
                "<td>{}</td><td></td><td></td></tr>",
                escape(&text.vault_unreachable)
            );
        }
    }

    let body = format!(
        "<section class=\"panel\"><div class=\"panel-head\"><h2>{}</h2></div>
         <div class=\"scroll\"><table class=\"listing\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>
         <tbody>{rows}</tbody></table></div></section>",
        escape(&text.namespaces),
        escape(&text.col_namespace),
        escape(&text.col_vault),
        escape(&text.col_description),
        escape(&text.col_admins)
    );

    Html(shell.page(&text.namespaces, "", &body)).into_response()
}

/// The Layout tab of one namespace.
async fn layout(
    Path(namespace): Path<String>,
    State(state): State<WebState>,
    Query(query): Query<LayoutQuery>,
) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::from_query(query.theme.as_deref()),
    };
    let view = match open(&shell, &namespace) {
        Ok(view) => view,
        Err(response) => return response,
    };

    Html(pages::layout::render(&view, &shell, &query)).into_response()
}

/// The Members tab of one namespace.
async fn members(
    Path(namespace): Path<String>,
    State(state): State<WebState>,
    Query(query): Query<ViewQuery>,
) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::from_query(query.theme.as_deref()),
    };
    let view = match open(&shell, &namespace) {
        Ok(view) => view,
        Err(response) => return response,
    };

    Html(pages::members::render(&view, &shell, &query)).into_response()
}

/// The Index tab of one namespace.
async fn index(
    Path(namespace): Path<String>,
    State(state): State<WebState>,
    Query(query): Query<ViewQuery>,
) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::from_query(query.theme.as_deref()),
    };
    let view = match open(&shell, &namespace) {
        Ok(view) => view,
        Err(response) => return response,
    };

    match pages::index::render(&view, &shell, &query).await {
        Ok(page) => Html(page).into_response(),
        Err(IndexError::Unreadable) => internal(&shell, &shell.text().err_index),
    }
}

/// The Entry tab of one entry.
async fn entry(
    Path((namespace, uuid)): Path<(String, String)>,
    State(state): State<WebState>,
    Query(query): Query<ViewQuery>,
) -> Response {
    entry_tab(namespace, uuid, state, query, EntryTab::Entry).await
}

/// The Versions tab of one entry.
async fn versions(
    Path((namespace, uuid)): Path<(String, String)>,
    State(state): State<WebState>,
    Query(query): Query<ViewQuery>,
) -> Response {
    entry_tab(namespace, uuid, state, query, EntryTab::Versions).await
}

/// The Tree tab of one entry.
async fn tree(
    Path((namespace, uuid)): Path<(String, String)>,
    State(state): State<WebState>,
    Query(query): Query<ViewQuery>,
) -> Response {
    entry_tab(namespace, uuid, state, query, EntryTab::Tree).await
}

/// One entry page, with `tab` open.
async fn entry_tab(
    namespace: String,
    uuid: String,
    state: WebState,
    query: ViewQuery,
    tab: EntryTab,
) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::from_query(query.theme.as_deref()),
    };
    let view = match open(&shell, &namespace) {
        Ok(view) => view,
        Err(response) => return response,
    };
    let Ok(uuid) = uuid.parse::<Uuid>() else {
        return not_found_page(&shell);
    };

    match pages::entry::render(&view, &shell, uuid, tab, &query).await {
        Ok(page) => Html(page).into_response(),
        Err(pages::entry::EntryError::NotFound) => (
            StatusCode::NOT_FOUND,
            Html(shell.error(
                &shell.text().err_not_found,
                &t!("web.err.entry", uuid = uuid),
            )),
        )
            .into_response(),
        Err(pages::entry::EntryError::NoTree) => not_found_page(&shell),
    }
}

/// Opens the Vault a namespace names, or answers with the page that says why it could not.
fn open(shell: &Shell<'_>, namespace: &str) -> Result<VaultView, Response> {
    match VaultView::open(shell.state, namespace) {
        Ok(view) => Ok(view),
        Err(OpenError::NotFound) => Err(not_found_page(shell)),
        Err(OpenError::Namespaces) => Err(internal(shell, &shell.text().err_namespaces)),
        Err(OpenError::Vault { path }) => Err(internal(
            shell,
            &t!("web.err.vault", path = path.display().to_string()),
        )),
        Err(OpenError::Layout) => Err(internal(shell, &shell.text().err_layout)),
    }
}

/// A page about a request that named nothing this listener serves.
fn not_found_page(shell: &Shell<'_>) -> Response {
    (StatusCode::NOT_FOUND, Html(shell.not_found())).into_response()
}

/// A page about a Vault that is there and could not be read.
fn internal(shell: &Shell<'_>, message: &str) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Html(shell.error(&shell.text().err_title, message)),
    )
        .into_response()
}

/// The page a request names nothing on.
async fn not_found(State(state): State<WebState>) -> Response {
    let shell = Shell {
        state: &state,
        theme: Theme::Auto,
    };

    not_found_page(&shell)
}

/// The neutral stylesheet.
async fn css_default() -> Response {
    assets::response(assets::style(WebStyle::Default))
}

/// The serif, engineering drawing stylesheet.
async fn css_drafting() -> Response {
    assets::response(assets::style(WebStyle::Drafting))
}

/// The retro stylesheet.
async fn css_retro() -> Response {
    assets::response(assets::style(WebStyle::Retro))
}

/// The extra CSS file, when the run or the machine named one.
async fn css_override(State(state): State<WebState>) -> Response {
    state.override_css.as_ref().map_or_else(
        || StatusCode::NOT_FOUND.into_response(),
        |css| assets::response(css),
    )
}
