//! What every page reads from.

use std::path::PathBuf;
use std::sync::Arc;

use rorolala_daemon::Preference;

use crate::{web::text::WebText, web_options::WebOptions};

/// The state a request is answered from.
#[derive(Debug, Clone)]
pub struct WebState {
    /// The machine's namespace table.
    pub(crate) registry: PathBuf,
    /// The machine's preferences, as the daemon read them.
    pub(crate) preference: Preference,
    /// The web view this run asked for.
    pub(crate) options: WebOptions,
    /// The extra CSS file, read once when the listener starts.
    pub(crate) override_css: Option<Arc<str>>,
    /// The words the pages are drawn with, read once when the listener starts.
    pub(crate) text: WebText,
}
