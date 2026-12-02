//! The shell every page is drawn in: its head, its top bar and its stylesheets.

use std::fmt::Write as _;

use rorolala_vault::Config;

use crate::{
    web::{state::WebState, text::WebText},
    web_options::WebStyle,
};

/// Which main tab a page belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// The Layout tree.
    Layout,
    /// The entries grouped by holder.
    Members,
    /// The version index.
    Index,
}

/// The colour scheme a request asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    /// The light palette.
    Light,
    /// The dark palette.
    Dark,
    /// Whatever the reader's system prefers.
    Auto,
}

impl Theme {
    /// The theme `query` names, or the system's when it names none this build knows.
    pub fn from_query(query: Option<&str>) -> Self {
        match query {
            Some("light") => Self::Light,
            Some("dark") => Self::Dark,
            _ => Self::Auto,
        }
    }

    /// The `data-theme` value, or nothing when the system decides.
    const fn attribute(self) -> Option<&'static str> {
        match self {
            Self::Light => Some("light"),
            Self::Dark => Some("dark"),
            Self::Auto => None,
        }
    }
}

/// One page, drawn with the run's style and words.
pub struct Shell<'a> {
    /// The listener's state: its style, its override sheet and its words.
    pub(crate) state: &'a WebState,
    /// The colour scheme this request asked for.
    pub(crate) theme: Theme,
}

impl Shell<'_> {
    /// The words this shell draws with.
    pub(crate) const fn text(&self) -> &WebText {
        &self.state.text
    }

    /// A bare page around `body`: the top bar, the stylesheets and nothing else.
    pub fn page(&self, title: &str, crumb: &str, body: &str) -> String {
        let mut sheets = String::from("<link rel=\"stylesheet\" href=\"/assets/style.css\">");
        match self.state.options.style {
            WebStyle::Default => {}
            WebStyle::Drafting => {
                sheets.push_str("<link rel=\"stylesheet\" href=\"/assets/style-drafting.css\">");
            }
            WebStyle::Retro => {
                sheets.push_str("<link rel=\"stylesheet\" href=\"/assets/style-retro.css\">");
            }
        }
        if self.state.override_css.is_some() {
            sheets.push_str("<link rel=\"stylesheet\" href=\"/assets/override.css\">");
        }

        let theme = self
            .theme
            .attribute()
            .map_or_else(String::new, |theme| format!(" data-theme=\"{theme}\""));

        let mut theme_links = String::from("<div class=\"theme\">");
        self.theme_link(&mut theme_links, Theme::Light, &self.state.text.theme_light);
        self.theme_link(&mut theme_links, Theme::Dark, &self.state.text.theme_dark);
        theme_links.push_str("</div>");

        format!(
            "<!doctype html>
<html lang=\"{lang}\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>{title}</title>
{sheets}
</head>
<body{theme}>
<a class=\"skip\" href=\"#main\">{skip}</a>
<header class=\"top\">
<div class=\"brand\"><a href=\"/\">{brand}</a></div>
<nav class=\"crumbs\" aria-label=\"Breadcrumb\">{crumb}</nav>
{theme_links}
</header>
<main id=\"main\">
{body}
</main>
</body>
</html>",
            lang = escape(&self.state.text.lang),
            title = escape(title),
            skip = escape(&self.state.text.skip),
            brand = escape(&self.state.text.brand),
        )
    }

    /// One vault page: the Vault bar, the main tabs and `body`.
    pub fn vault(&self, namespace: &str, config: &Config, active: Tab, body: &str) -> String {
        let text = self.text();
        let mut inner = String::new();

        let description = config.description();
        let _ = write!(
            inner,
            "<section class=\"vaultbar\"><div><h1>{namespace}</h1>",
            namespace = escape(namespace)
        );
        if !description.is_empty() {
            let _ = write!(inner, "<p class=\"muted\">{}</p>", escape(&description));
        }
        inner.push_str("</div><ul class=\"facts\">");
        let _ = write!(
            inner,
            "<li><span class=\"muted\">{}</span> {}</li>",
            escape(&text.vault_name),
            escape(&config.name())
        );
        let _ = write!(
            inner,
            "<li><span class=\"muted\">{}</span> {}</li>",
            escape(&text.vault_admins),
            escape(&admins(config))
        );
        let _ = write!(
            inner,
            "<li><span class=\"badge\">{}</span></li></ul></section>",
            escape(&text.read_only)
        );

        let mut tabs = String::from("<nav class=\"tabs\" aria-label=\"Sections\">");
        Self::tab(
            &mut tabs,
            namespace,
            "",
            &text.tab_layout,
            active == Tab::Layout,
        );
        Self::tab(
            &mut tabs,
            namespace,
            "members/",
            &text.tab_members,
            active == Tab::Members,
        );
        Self::tab(
            &mut tabs,
            namespace,
            "index/",
            &text.tab_index,
            active == Tab::Index,
        );
        tabs.push_str("</nav>\n");

        inner.push_str(&tabs);
        inner.push_str(body);

        let crumb = format!(
            "<a href=\"/{}/\">{}</a>",
            escape(&query_escape(namespace)),
            escape(namespace)
        );
        self.page(&format!("{namespace} / {}", text.brand), &crumb, &inner)
    }

    /// One error page: a heading and the sentence that says what failed.
    pub fn error(&self, title: &str, message: &str) -> String {
        self.page(
            title,
            "",
            &format!("<h1>{}</h1><p>{}</p>", escape(title), escape(message)),
        )
    }

    /// The page a request names nothing on.
    pub fn not_found(&self) -> String {
        self.error(&self.text().err_not_found, &self.text().err_not_found_help)
    }

    /// One theme link, marked when it is the one this page is drawn in.
    fn theme_link(&self, out: &mut String, theme: Theme, label: &str) {
        let class = if self.theme == theme {
            "chip is-on"
        } else {
            "chip"
        };
        let name = match theme {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Auto => "auto",
        };
        let _ = write!(
            out,
            "<a class=\"{class}\" href=\"?theme={name}\">{label}</a>",
            label = escape(label)
        );
    }

    /// One main tab, marked when it is the open one.
    fn tab(out: &mut String, namespace: &str, route: &str, label: &str, active: bool) {
        let class = if active { "tab is-on" } else { "tab" };
        let _ = write!(
            out,
            "<a class=\"{class}\" href=\"/{namespace}/{route}\">{label}</a>",
            namespace = escape(&query_escape(namespace)),
            label = escape(label)
        );
    }
}

/// The administrators of `config`, joined for a fact line.
pub fn admins(config: &Config) -> String {
    let mut names = String::new();
    for at in 0..config.admin_count() {
        if !names.is_empty() {
            names.push_str(", ");
        }
        names.push_str(&config.admin_at(at));
    }

    names
}

/// `text` with the characters HTML gives a meaning to written as entities.
pub fn escape(text: &str) -> String {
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

/// `value` with the bytes a query string gives a meaning to written as escapes.
pub fn query_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());

    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }

    escaped
}

/// The first twelve digits of `hex`, which is what a table shows.
pub fn short(hex: &str) -> &str {
    hex.get(..12).unwrap_or(hex)
}

/// A hash as a table cell: the short form, with the whole one on hover and a link when one is given.
pub fn hash_link(hex: &str, href: Option<&str>) -> String {
    let shown = escape(short(hex));
    let title = escape(hex);

    href.map_or_else(
        || format!("<span class=\"hash\" title=\"{title}\">{shown}</span>"),
        |href| {
            format!(
                "<a class=\"hash\" href=\"{}\" title=\"{title}\">{shown}</a>",
                escape(href)
            )
        },
    )
}

/// The indentation a row at `depth` is drawn with, in rem.
pub fn depth(depth: usize) -> String {
    let rem = f64::from(u32::try_from(depth).unwrap_or(u32::MAX)).mul_add(1.2, 0.6);

    format!("padding-left:{rem:.1}rem")
}

#[cfg(test)]
mod tests {
    use super::{escape, query_escape, short};

    #[test]
    fn the_characters_html_gives_a_meaning_to_are_escaped() {
        assert_eq!(
            escape("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;"
        );
    }

    #[test]
    fn a_query_value_is_percent_escaped() {
        assert_eq!(query_escape("a b/c"), "a%20b%2Fc");
        assert_eq!(query_escape("alice"), "alice");
    }

    #[test]
    fn a_hash_is_shortened_to_twelve_digits() {
        assert_eq!(short("0123456789abcdef"), "0123456789ab");
        assert_eq!(short("short"), "short");
    }
}
