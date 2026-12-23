//! Site grabber: collect downloadable links from a page (optionally following
//! same-site pages one or two levels deep).

use crate::{downloads::http_client, state::AppState, util::{self, clean_text}};
use regex::Regex;
use serde::Serialize;
use std::{collections::{BTreeSet, VecDeque}, sync::OnceLock, time::Duration};
use tauri::State;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GrabbedLink {
    pub url: String,
    pub name: String,
    pub extension: String,
    pub category: String,
    pub text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrabResult {
    pub title: String,
    pub pages_scanned: usize,
    pub links: Vec<GrabbedLink>,
}

fn link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r#"(?is)<(a|img|source|video|audio|link|embed|iframe)\b[^>]*?\b(href|src|data-src|data-href)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))[^>]*>(?:([^<]{0,200}))?"#).expect("valid link pattern"))
}

fn title_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?is)<title[^>]*>([^<]{0,300})</title>").expect("valid title pattern"))
}

fn decode_entities(value: &str) -> String {
    value.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">")
}

/// Extract absolute links (with their anchor text) from HTML.
pub fn extract_links(html: &str, base: &url::Url) -> Vec<(url::Url, String)> {
    let mut found = Vec::new();
    for capture in link_pattern().captures_iter(html) {
        let raw = capture.get(3).or_else(|| capture.get(4)).or_else(|| capture.get(5)).map(|m| m.as_str()).unwrap_or("");
        let raw = decode_entities(raw.trim());
        if raw.is_empty() || raw.starts_with('#') || raw.starts_with("javascript:") || raw.starts_with("data:") || raw.starts_with("mailto:") { continue; }
        if raw.starts_with("magnet:?") {
            if let Ok(url) = url::Url::parse(&raw) { found.push((url, String::new())); }
            continue;
        }
        let Ok(mut url) = base.join(&raw) else { continue };
        if !matches!(url.scheme(), "http" | "https" | "ftp") { continue; }
        url.set_fragment(None);
        let text = capture.get(6).map(|m| clean_text(decode_entities(m.as_str()).trim(), 120)).unwrap_or_default();
        found.push((url, text));
    }
    found
}

fn looks_like_page(url: &url::Url) -> bool {
    match util::extension_of(url.path()) {
        None => true,
        Some(ext) => matches!(ext.as_str(), "html" | "htm" | "php" | "asp" | "aspx" | "jsp" | "shtml"),
    }
}

#[tauri::command]
pub async fn grab_links(state: State<'_, AppState>, url: String, depth: u8, same_site: bool) -> Result<GrabResult, String> {
    let start = url::Url::parse(url.trim()).map_err(|_| "Enter a complete web page link")?;
    if !matches!(start.scheme(), "http" | "https") { return Err("The grabber works with HTTP and HTTPS pages".into()); }
    let depth = depth.min(2);
    let settings = state.settings_snapshot()?;
    let client = http_client(&settings, Duration::from_secs(20))?;
    let host = start.host_str().unwrap_or_default().to_string();
    let mut queue: VecDeque<(url::Url, u8)> = VecDeque::from([(start.clone(), 0)]);
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut seen_links: BTreeSet<String> = BTreeSet::new();
    let mut links = Vec::new();
    let mut title = String::new();
    let max_pages = match depth { 0 => 1, 1 => 40, _ => 120 };
    while let Some((page, level)) = queue.pop_front() {
        if visited.len() >= max_pages || !visited.insert(page.to_string()) { continue; }
        let response = match client.get(page.clone()).send().await { Ok(response) => response, Err(error) => {
            if visited.len() == 1 { return Err(format!("Could not open the page: {error}")); }
            continue;
        } };
        let is_html = response.headers().get("content-type").and_then(|value| value.to_str().ok()).is_some_and(|value| value.contains("html"));
        if !is_html {
            if visited.len() == 1 { return Err("That link is a file, not a web page. Add it as a normal download instead.".into()); }
            continue;
        }
        let final_url = response.url().clone();
        let mut body = Vec::new();
        let mut response = response;
        while let Ok(Some(chunk)) = response.chunk().await {
            if body.len() + chunk.len() > 6 * 1024 * 1024 { break; }
            body.extend_from_slice(&chunk);
        }
        let html = String::from_utf8_lossy(&body);
        if title.is_empty() {
            title = title_pattern().captures(&html).and_then(|capture| capture.get(1)).map(|m| clean_text(decode_entities(m.as_str()).trim(), 200)).unwrap_or_default();
        }
        for (link, text) in extract_links(&html, &final_url) {
            let key = link.to_string();
            if link.scheme() == "magnet" || !looks_like_page(&link) {
                if seen_links.insert(key.clone()) {
                    let name = if link.scheme() == "magnet" { link.query_pairs().find(|(k, _)| k == "dn").map(|(_, v)| clean_text(&v, 200)).unwrap_or_else(|| "Magnet link".into()) } else { util::file_name_from_source(&key) };
                    let extension = if link.scheme() == "magnet" { "torrent".into() } else { util::extension_of(&name).unwrap_or_default() };
                    let category = settings.category_for(&name).unwrap_or_else(|| if extension == "torrent" { "Torrents".into() } else { "Other".into() });
                    links.push(GrabbedLink { url: key, name, extension, category, text });
                }
            } else if level < depth && link.scheme() != "ftp" {
                let same = link.host_str() == Some(host.as_str());
                if (!same_site || same) && !visited.contains(&key) { queue.push_back((link, level + 1)); }
            }
            if links.len() >= 5000 { break; }
        }
    }
    Ok(GrabResult { title, pages_scanned: visited.len(), links })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_resolves_links() {
        let base = url::Url::parse("https://example.org/dir/page.html").unwrap();
        let html = r##"<a href="file.zip">Zip file</a> <a href='/abs/doc.pdf'>Doc</a> <img src="https://cdn.test/p.jpg">
            <a href="#top">x</a> <a href="javascript:void(0)">y</a> <a href=next.html>next</a>
            <a href="magnet:?xt=urn:btih:abc&amp;dn=Linux">m</a> <a href="video.mp4?x=1&amp;y=2#frag">v</a>"##;
        let links: Vec<String> = extract_links(html, &base).into_iter().map(|(url, _)| url.to_string()).collect();
        assert!(links.contains(&"https://example.org/dir/file.zip".to_string()));
        assert!(links.contains(&"https://example.org/abs/doc.pdf".to_string()));
        assert!(links.contains(&"https://cdn.test/p.jpg".to_string()));
        assert!(links.contains(&"https://example.org/dir/next.html".to_string()));
        assert!(links.contains(&"https://example.org/dir/video.mp4?x=1&y=2".to_string()));
        assert!(links.iter().any(|link| link.starts_with("magnet:")));
        assert!(!links.iter().any(|link| link.contains("javascript")));
        assert_eq!(extract_links(html, &base)[0].1, "Zip file");
    }

    #[test]
    fn page_detection() {
        assert!(looks_like_page(&url::Url::parse("https://a.test/folder/").unwrap()));
        assert!(looks_like_page(&url::Url::parse("https://a.test/index.php?x=1").unwrap()));
        assert!(!looks_like_page(&url::Url::parse("https://a.test/a.zip").unwrap()));
    }
}
