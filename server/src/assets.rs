// Modified in this fork: theme selection for `/`, admin UI entry with security headers.
use axum::{
    extract::Query,
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;
use std::collections::HashMap;

use crate::G_CONFIG;

#[derive(RustEmbed)]
#[folder = "../web"]
#[prefix = "/"]
pub struct Asset;

fn theme_index(theme: &str) -> &'static str {
    match theme {
        "hotaru" => "/themes/hotaru/index.html",
        _ => "/index.html",
    }
}

pub fn theme_available(theme: &str) -> bool {
    Asset::get(theme_index(theme)).is_some()
}

/// `/` serves the theme chosen in `[web] theme`; `/?theme=<id>` previews another one.
/// A theme whose files are missing falls back to the default page.
pub async fn index_handler(Query(q): Query<HashMap<String, String>>) -> Response {
    let configured = G_CONFIG.get().map(|c| c.web.theme.clone()).unwrap_or_default();
    let theme = q.get("theme").cloned().unwrap_or(configured);
    if theme != "default" && theme_available(&theme) {
        let path = theme_index(&theme);
        let html = Asset::get(path).map(|c| String::from_utf8_lossy(&c.data).into_owned()).unwrap_or_default();
        // the theme is built with relative URLs; anchor them in its own directory
        let base = &path[..path.rfind('/').unwrap_or(0) + 1];
        let html = html.replacen("<head>", &format!("<head><base href=\"{base}\">"), 1);
        return (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            html,
        )
            .into_response();
    }
    if theme != "default" {
        warn!("theme `{theme}` not available, serving default");
    }
    static_handler(&"/index.html".parse::<Uri>().unwrap()).into_response()
}

pub async fn admin_index_handler() -> Response {
    match Asset::get("/admin/index.html") {
        Some(content) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                (header::X_FRAME_OPTIONS, "DENY"),
                (header::REFERRER_POLICY, "no-referrer"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; frame-ancestors 'none'",
                ),
            ],
            content.data,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "404").into_response(),
    }
}

pub fn static_handler(uri: &Uri) -> impl IntoResponse {
    let path = uri.path().to_string();
    StaticFile(path)
}

pub struct StaticFile<T>(pub T);

impl<T> IntoResponse for StaticFile<T>
where
    T: Into<String>,
{
    fn into_response(self) -> Response {
        let path = self.0.into();
        // templates are rendered server-side only
        if path.starts_with("/jinja/") {
            return (StatusCode::NOT_FOUND, "404").into_response();
        }
        match Asset::get(path.as_str()) {
            Some(content) => {
                let mime = mime_guess::from_path(&path).first_or_octet_stream();
                ([(header::CONTENT_TYPE, mime.as_ref())], content.data).into_response()
            }
            None => (StatusCode::NOT_FOUND, "404").into_response(),
        }
    }
}
