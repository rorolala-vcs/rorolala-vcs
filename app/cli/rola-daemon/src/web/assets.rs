//! The stylesheets the web view serves.

use axum::{
    body::Body,
    http::{HeaderValue, Response, header},
};

use crate::web_options::WebStyle;

/// The neutral stylesheet.
const DEFAULT: &str = include_str!("../../assets/style.css");
/// The serif, engineering drawing stylesheet.
const DRAFTING: &str = include_str!("../../assets/style-drafting.css");
/// The retro stylesheet.
const RETRO: &str = include_str!("../../assets/style-retro.css");

/// The stylesheet `style` names.
#[must_use]
pub const fn style(style: WebStyle) -> &'static str {
    match style {
        WebStyle::Default => DEFAULT,
        WebStyle::Drafting => DRAFTING,
        WebStyle::Retro => RETRO,
    }
}

/// A response carrying `css`.
#[must_use]
pub fn response(css: &str) -> Response<Body> {
    let mut response = Response::new(Body::from(css.to_owned()));

    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/css; charset=utf-8"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));

    response
}
