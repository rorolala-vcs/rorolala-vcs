//! The routes the web view answers.

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::get,
};
use rorolala_daemon::Namespaces;
use rorolala_vault::Vault;
use std::fmt::Write as _;

use crate::{
    web::{assets, state::WebState},
    web_options::WebStyle,
};

/// The router every request is answered by.
pub fn router(state: WebState) -> Router {
    Router::new()
        .route("/", get(machine))
        .route("/{namespace}/", get(namespace))
        .route("/assets/style.css", get(css_default))
        .route("/assets/style-drafting.css", get(css_drafting))
        .route("/assets/style-retro.css", get(css_retro))
        .route("/assets/override.css", get(css_override))
        .fallback(not_found)
        .with_state(state)
}

/// The machine's namespaces, with the Vault each one names.
async fn machine(
    State(state): State<WebState>,
) -> Result<Html<String>, (StatusCode, Html<String>)> {
    let namespaces =
        Namespaces::read_serving(&state.registry, &state.preference).map_err(|error| {
            fail(
                &state,
                &format!("The namespace table could not be read: {error}"),
            )
        })?;

    let mut rows = String::new();
    for (namespace, path) in namespaces.iter() {
        let vault = rorolala_vault::read(path);
        let (name, description, admins) = vault.map_or_else(
            || ("unreachable".to_owned(), String::new(), 0),
            |config| (config.name(), config.description(), config.admin_count()),
        );

        let _ = write!(
            rows,
            "<tr><td><a href=\"/{}/\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(namespace),
            escape(namespace),
            escape(&name),
            escape(&description),
            admins
        );
    }

    let body = format!(
        "<h1>Namespaces</h1>
         <table><thead><tr><th>Namespace</th><th>Vault</th><th>Description</th><th>Admins</th></tr></thead>
         <tbody>{rows}</tbody></table>"
    );

    Ok(Html(page(
        state.options.style,
        state.override_css.is_some(),
        "rola daemon --web",
        &body,
    )))
}

/// One Vault, with what the Layout records about it.
async fn namespace(
    Path(namespace): Path<String>,
    State(state): State<WebState>,
) -> Result<Html<String>, (StatusCode, Html<String>)> {
    let namespaces =
        Namespaces::read_serving(&state.registry, &state.preference).map_err(|error| {
            fail(
                &state,
                &format!("The namespace table could not be read: {error}"),
            )
        })?;
    let Some(path) = namespaces.get(&namespace) else {
        return Err(not_found().await);
    };

    if !path.join("vault.toml").is_file() {
        return Err(not_found().await);
    }

    let Some(config) = rorolala_vault::read(path) else {
        return Err(fail(&state, "The Vault's configuration could not be read."));
    };

    let vault = Vault::at(path.to_path_buf());
    let layout = vault
        .layout_if_there()
        .map_err(|error| fail(&state, &format!("The Layout could not be read: {error}")))?;
    let (paths, entries, orphans) = layout.as_ref().map_or((0, 0, 0), |layout| {
        (
            layout.paths().len(),
            layout.entries().len(),
            layout.orphans().without_path.len() + layout.orphans().without_entry.len(),
        )
    });

    let mut admins = String::new();
    for at in 0..config.admin_count() {
        if !admins.is_empty() {
            admins.push_str(", ");
        }
        admins.push_str(&escape(&config.admin_at(at)));
    }

    let body = format!(
        "<h1>{}</h1>
         <p>{}</p>
         <dl>
           <dt>Vault</dt><dd>{}</dd>
           <dt>Admins</dt><dd>{}</dd>
           <dt>Paths</dt><dd>{paths}</dd>
           <dt>Entries</dt><dd>{entries}</dd>
           <dt>Orphans</dt><dd>{orphans}</dd>
         </dl>
         <p><a href=\"/\">All namespaces</a></p>",
        escape(&namespace),
        escape(&config.description()),
        escape(&config.name()),
        admins
    );

    Ok(Html(page(
        state.options.style,
        state.override_css.is_some(),
        &format!("{namespace} / rola daemon --web"),
        &body,
    )))
}

/// The page a request names nothing on.
async fn not_found() -> (StatusCode, Html<String>) {
    (
        StatusCode::NOT_FOUND,
        Html(page(
            WebStyle::Default,
            false,
            "Not found",
            "<h1>Not found</h1><p>The request named no page this daemon serves.</p>",
        )),
    )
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

/// A failure that is about the place rather than the request.
fn fail(state: &WebState, reason: &str) -> (StatusCode, Html<String>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Html(page(
            state.options.style,
            state.override_css.is_some(),
            "rola daemon --web",
            &format!("<h1>Not readable</h1><p>{}</p>", escape(reason)),
        )),
    )
}

/// One page around `body`.
fn page(style: WebStyle, override_css: bool, title: &str, body: &str) -> String {
    let mut links = String::from("<link rel=\"stylesheet\" href=\"/assets/style.css\">");

    match style {
        WebStyle::Default => {}
        WebStyle::Drafting => {
            links.push_str("<link rel=\"stylesheet\" href=\"/assets/style-drafting.css\">");
        }
        WebStyle::Retro => {
            links.push_str("<link rel=\"stylesheet\" href=\"/assets/style-retro.css\">");
        }
    }

    if override_css {
        links.push_str("<link rel=\"stylesheet\" href=\"/assets/override.css\">");
    }

    format!(
        "<!doctype html>
<html lang=\"en\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>{title}</title>
{links}
</head>
<body data-style=\"{}\">
<p><strong>rola daemon --web</strong></p>
{body}
</body>
</html>",
        style.name()
    )
}

/// `text` with the characters HTML gives a meaning to written as entities.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }

    escaped
}
