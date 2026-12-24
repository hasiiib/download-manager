//! Browser-extension bridge: a loopback-only HTTP endpoint that accepts
//! download hand-offs from the Namao browser extension.
//!
//! Requests must carry the `X-Namao-Client` header and, when present, an
//! extension Origin. Web pages cannot add custom headers to cross-origin
//! requests without a CORS preflight, which this server always refuses, so
//! ordinary websites cannot inject downloads.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::io::Read;
use tauri::{AppHandle, Manager};

pub const PORT: u16 = 51760;
const CLIENT_HEADER: &str = "x-namao-client";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalLink { pub url: String, pub text: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ExternalRequest {
    /// "download", "media" or "links".
    pub kind: String,
    pub url: String,
    pub referrer: String,
    pub cookies: String,
    pub user_agent: String,
    pub file_name: String,
    pub file_size: u64,
    pub mime: String,
    pub page_url: String,
    pub page_title: String,
    pub links: Vec<ExternalLink>,
    /// Video quality picked on the page, like "1080p" or "mp3". Empty = ask.
    pub format: String,
}

impl ExternalRequest {
    /// True when nothing is left to ask, so the window doesn't need to open.
    pub fn starts_quietly(&self, ask_first: bool) -> bool {
        match self.kind.as_str() {
            // With asking turned off a video without a chosen quality gets the best one.
            "media" => !self.format.is_empty() || !ask_first,
            "download" => !ask_first,
            _ => false,
        }
    }

    pub fn validate(&mut self) -> Result<(), String> {
        if !matches!(self.kind.as_str(), "download" | "media" | "links") { return Err("Unknown request type".into()); }
        let long = |value: &str, max: usize| value.len() > max;
        if long(&self.url, 8192) || long(&self.referrer, 8192) || long(&self.cookies, 32768) || long(&self.user_agent, 512)
            || long(&self.file_name, 400) || long(&self.page_url, 8192) || long(&self.page_title, 400) || self.links.len() > 5000 {
            return Err("Request is too large".into());
        }
        for value in [&self.url, &self.referrer, &self.cookies, &self.user_agent, &self.page_url] {
            if value.contains(['\r', '\n', '\0']) { return Err("Invalid characters in request".into()); }
        }
        if !self.format.is_empty() && (self.kind != "media" || self.format.contains(':') || crate::media::format_args(&self.format, true).is_err()) {
            return Err("Unknown video quality".into());
        }
        self.file_name = crate::util::sanitize_file_name(&self.file_name);
        self.page_title = crate::util::clean_text(&self.page_title, 200);
        self.links.retain(|link| link.url.len() <= 8192 && (link.url.starts_with("http://") || link.url.starts_with("https://") || link.url.starts_with("ftp://") || link.url.starts_with("magnet:?")));
        for link in &mut self.links { link.text = crate::util::clean_text(&link.text, 200); }
        if self.kind != "links" { crate::downloads::validate_source(self.url.trim())?; }
        Ok(())
    }
}

pub fn origin_allowed(origin: Option<&str>) -> bool {
    match origin {
        None => true,
        Some(origin) => ["chrome-extension://", "moz-extension://", "safari-web-extension://", "extension://"].iter().any(|prefix| origin.starts_with(prefix)),
    }
}

fn respond(request: tiny_http::Request, status: u16, body: String) {
    let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).expect("static header");
    let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header));
}

pub fn start(app: AppHandle) {
    std::thread::spawn(move || {
        let server = match tiny_http::Server::http(("127.0.0.1", PORT)) {
            Ok(server) => server,
            Err(error) => { eprintln!("Browser integration is unavailable (port {PORT}): {error}"); return; }
        };
        for mut request in server.incoming_requests() {
            let header = |name: &str| request.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().to_string());
            let origin = header("origin");
            if header(CLIENT_HEADER).is_none() || !origin_allowed(origin.as_deref()) || *request.method() == tiny_http::Method::Options {
                respond(request, 403, r#"{"ok":false,"error":"forbidden"}"#.into());
                continue;
            }
            let client = header(CLIENT_HEADER).unwrap_or_default();
            let Some(state) = app.try_state::<AppState>() else { respond(request, 503, r#"{"ok":false,"error":"starting"}"#.into()); continue };
            let settings = match state.settings_snapshot() { Ok(settings) => settings, Err(_) => { respond(request, 500, "{}".into()); continue } };
            crate::extension::seen(&state, &client);
            let method = request.method().clone();
            let path = request.url().split('?').next().unwrap_or("").to_string();
            match (method, path.as_str()) {
                (tiny_http::Method::Get, "/status") => {
                    let extensions = settings.browser_capture_types();
                    let body = serde_json::json!({
                        "ok": true, "app": "Namao", "version": env!("CARGO_PKG_VERSION"),
                        "enabled": settings.browser_integration, "captureAll": settings.capture_all, "captureExtensions": extensions,
                        "excludeHosts": settings.capture_exclude_hosts,
                    });
                    respond(request, 200, body.to_string());
                }
                (tiny_http::Method::Post, "/add") => {
                    // `enabled` only covers taking over the browser's own downloads; what people send themselves always works.
                    let mut body = Vec::new();
                    if request.as_reader().take(4 * 1024 * 1024).read_to_end(&mut body).is_err() { respond(request, 400, "{}".into()); continue; }
                    let mut payload: ExternalRequest = match serde_json::from_slice(&body) { Ok(payload) => payload, Err(_) => { respond(request, 400, r#"{"ok":false,"error":"bad json"}"#.into()); continue } };
                    if let Err(error) = payload.validate() { respond(request, 400, serde_json::json!({"ok": false, "error": error}).to_string()); continue; }
                    state.push_external(payload);
                    respond(request, 200, r#"{"ok":true}"#.into());
                }
                _ => respond(request, 404, r#"{"ok":false}"#.into()),
            }
        }
    });
}

/// Treat command-line arguments / opened files (magnet links, .torrent files)
/// as external download requests.
pub fn requests_from_args(args: impl IntoIterator<Item = String>) -> Vec<ExternalRequest> {
    args.into_iter().filter(|arg| !arg.starts_with("--"))
        .filter_map(|arg| {
            let value = if let Ok(url) = url::Url::parse(&arg) { if url.scheme() == "file" { url.to_file_path().ok()?.to_string_lossy().into_owned() } else { arg } } else { arg };
            let mut request = ExternalRequest { kind: "download".into(), url: value, ..Default::default() };
            request.validate().ok().map(|_| request)
        }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_extension_origins_are_accepted() {
        assert!(origin_allowed(None));
        assert!(origin_allowed(Some("chrome-extension://abcdef")));
        assert!(origin_allowed(Some("moz-extension://1234")));
        assert!(!origin_allowed(Some("https://evil.example")));
        assert!(!origin_allowed(Some("null")));
    }

    #[test]
    fn requests_are_validated_and_sanitized() {
        let mut request = ExternalRequest { kind: "download".into(), url: "https://example.org/a.zip".into(), file_name: "../a.zip".into(), ..Default::default() };
        assert!(request.validate().is_ok());
        assert_eq!(request.file_name, "_a.zip");
        let mut bad = ExternalRequest { kind: "download".into(), url: "https://example.org/a\r\n.zip".into(), ..Default::default() };
        assert!(bad.validate().is_err());
        let mut links = ExternalRequest { kind: "links".into(), links: vec![
            ExternalLink { url: "https://x.test/a.zip".into(), text: "A".into() },
            ExternalLink { url: "javascript:alert(1)".into(), text: String::new() },
        ], ..Default::default() };
        assert!(links.validate().is_ok());
        assert_eq!(links.links.len(), 1);
        let video = |format: &str| ExternalRequest { kind: "media".into(), url: "https://x.test/v".into(), format: format.into(), ..Default::default() };
        assert!(video("1080p").validate().is_ok());
        assert!(video("--exec").validate().is_err());
        assert!(video("id:22").validate().is_err());
        let mut unknown = ExternalRequest { kind: "exec".into(), ..Default::default() };
        assert!(unknown.validate().is_err());
    }

    #[test]
    fn only_settled_requests_stay_in_the_background() {
        let request = |kind: &str, format: &str| ExternalRequest { kind: kind.into(), format: format.into(), ..Default::default() };
        assert!(request("media", "720p").starts_quietly(true));
        assert!(request("media", "").starts_quietly(false));
        assert!(!request("media", "").starts_quietly(true));
        assert!(!request("download", "").starts_quietly(true));
        assert!(request("download", "").starts_quietly(false));
        assert!(!request("links", "").starts_quietly(false));
    }

    #[test]
    fn launch_arguments_become_download_requests() {
        let requests = requests_from_args(vec!["--minimized".into(), "magnet:?xt=urn:btih:abc".into(), "random".into()]);
        assert_eq!(requests.len(), 1);
        assert!(requests[0].url.starts_with("magnet:"));
    }
}
