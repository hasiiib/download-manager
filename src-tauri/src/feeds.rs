//! RSS / Atom / JSON feed inspection and opt-in automatic enclosure downloads.

use crate::{downloads, state::AppState, util::{self, clean_text, unix_now}};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::State;

pub const FEEDS_FILE: &str = "feeds.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedSubscription {
    pub id: String,
    pub source: String,
    pub title: String,
    #[serde(default)]
    pub auto_download: bool,
    #[serde(default)]
    pub seen_sources: Vec<String>,
    #[serde(default)]
    pub last_checked_unix: u64,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedPreview { pub title: String, pub entries: Vec<FeedEntry> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedEntry { pub title: String, pub source: String, pub enclosure: bool }

pub fn public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0 || a == 10 || a == 127 || a >= 224 || a == 169 && b == 254 || a == 172 && (16..=31).contains(&b)
        || a == 192 && b == 168 || a == 100 && (64..=127).contains(&b) || a == 198 && (b == 18 || b == 19 || b == 51 && c == 100)
        || a == 192 && (b == 0 || b == 88 && c == 99) || a == 203 && b == 0 && c == 113)
}

pub fn validated_feed_url(value: &str) -> Result<(url::Url, String, u16), String> {
    if value.len() > 2048 || value.chars().any(|ch| ch.is_control()) { return Err("Invalid feed link".into()); }
    let url = url::Url::parse(value).map_err(|_| "Enter a complete RSS/Atom feed link")?;
    if !matches!(url.scheme(), "https" | "http") { return Err("Feed must use HTTPS or HTTP".into()); }
    if !url.username().is_empty() || url.password().is_some() { return Err("Feed links must not contain passwords".into()); }
    let host = url.host_str().ok_or("Feed link must have a host")?.to_string();
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || [".localhost", ".local", ".internal", ".test"].iter().any(|suffix| lower.ends_with(suffix)) {
        return Err("Local network feeds are not supported".into());
    }
    let port = url.port_or_known_default().ok_or("Invalid feed port")?;
    if (url.scheme() == "https" && port != 443) || (url.scheme() == "http" && port != 80) {
        return Err("Only standard HTTP/HTTPS ports are supported for feeds".into());
    }
    Ok((url, host, port))
}

pub fn parse_feed(bytes: &[u8]) -> Result<FeedPreview, String> {
    let feed = feed_rs::parser::parse(bytes).map_err(|error| format!("Not a valid RSS/Atom/JSON feed: {error}"))?;
    let entries = feed.entries.iter().take(100).filter_map(|entry| {
        let attachment = entry.links.iter().find(|link| link.rel.as_deref() == Some("enclosure")).map(|link| link.href.clone())
            .or_else(|| entry.content.as_ref().and_then(|content| content.src.as_ref()).map(|link| link.href.clone()))
            .or_else(|| entry.media.iter().flat_map(|media| media.content.iter()).find_map(|content| content.url.as_ref().map(ToString::to_string)));
        let source = attachment.clone().or_else(|| entry.links.iter().find(|link| link.rel.as_deref() == Some("alternate"))
            .or_else(|| entry.links.first()).map(|link| link.href.clone()))?;
        crate::media::media_http_url(&source).ok()?;
        Some(FeedEntry {
            title: clean_text(entry.title.as_ref().map(|title| title.content.as_str()).unwrap_or("Untitled entry"), 160),
            source, enclosure: attachment.is_some(),
        })
    }).collect();
    Ok(FeedPreview { title: feed.title.map(|title| clean_text(&title.content, 160)).unwrap_or_else(|| "RSS feed".into()), entries })
}

/// Fetch a feed pinned to a vetted public IPv4 address with redirects and
/// proxies disabled, so feed content cannot steer requests to local services.
pub async fn fetch_feed(source: &str) -> Result<FeedPreview, String> {
    let (url, host, port) = validated_feed_url(source)?;
    let addr = tokio::task::spawn_blocking(move || {
        use std::net::ToSocketAddrs;
        (host.as_str(), port).to_socket_addrs().map_err(|error| format!("Cannot resolve feed host: {error}"))?
            .find(|address| matches!(address.ip(), std::net::IpAddr::V4(ip) if public_ipv4(ip)))
            .ok_or_else(|| "Feed host has no public IPv4 address".to_string())
    }).await.map_err(|error| error.to_string())??;
    let host = url.host_str().ok_or("Invalid feed host")?.to_string();
    let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .resolve(&host, addr).timeout(Duration::from_secs(15)).build().map_err(|error| error.to_string())?;
    let mut response = client.get(url).send().await.map_err(|error| format!("Feed request failed: {error}"))?;
    if !response.status().is_success() { return Err(format!("Feed returned HTTP {}", response.status().as_u16())); }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if body.len() + chunk.len() > 2 * 1_048_576 { return Err("Feed is larger than 2 MiB".into()); }
        body.extend_from_slice(&chunk);
    }
    parse_feed(&body)
}

#[tauri::command]
pub async fn inspect_feed(source: String) -> Result<FeedPreview, String> { fetch_feed(source.trim()).await }

#[tauri::command]
pub fn list_feed_subscriptions(state: State<'_, AppState>) -> Result<Vec<FeedSubscription>, String> {
    Ok(state.feeds.lock().map_err(|e| e.to_string())?.values().cloned().collect())
}

fn save_feeds(state: &AppState, feeds: &std::collections::BTreeMap<String, FeedSubscription>) -> Result<(), String> {
    util::save_json(&state.data_dir.join(FEEDS_FILE), feeds)
}

#[tauri::command]
pub async fn subscribe_feed(state: State<'_, AppState>, source: String) -> Result<FeedSubscription, String> {
    let source = source.trim().to_string();
    let preview = fetch_feed(&source).await?;
    let mut feeds = state.feeds.lock().map_err(|e| e.to_string())?;
    if feeds.len() >= 50 { return Err("At most 50 feeds can be saved".into()); }
    if feeds.values().any(|item| item.source == source) { return Err("This feed is already saved".into()); }
    let entry = FeedSubscription {
        id: uuid::Uuid::new_v4().to_string(), source, title: preview.title, auto_download: false,
        seen_sources: preview.entries.iter().map(|item| item.source.clone()).collect(), last_checked_unix: unix_now(), error: None,
    };
    let mut next = feeds.clone();
    next.insert(entry.id.clone(), entry.clone());
    save_feeds(&state, &next)?;
    *feeds = next;
    Ok(entry)
}

#[tauri::command]
pub fn set_feed_auto_download(state: State<'_, AppState>, id: String, enabled: bool) -> Result<(), String> {
    let mut feeds = state.feeds.lock().map_err(|e| e.to_string())?;
    let mut next = feeds.clone();
    next.get_mut(&id).ok_or("Unknown feed")?.auto_download = enabled;
    save_feeds(&state, &next)?;
    *feeds = next;
    Ok(())
}

#[tauri::command]
pub fn remove_feed_subscription(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut feeds = state.feeds.lock().map_err(|e| e.to_string())?;
    let mut next = feeds.clone();
    next.remove(&id).ok_or("Unknown feed")?;
    save_feeds(&state, &next)?;
    *feeds = next;
    Ok(())
}

/// Queue new enclosures of feeds with auto-download enabled (every ~15 min).
pub async fn poll(state: &AppState) {
    if crate::connection::is_metered() { return; }
    let due: Vec<FeedSubscription> = match state.feeds.lock() {
        Ok(feeds) => feeds.values().filter(|item| item.auto_download && unix_now().saturating_sub(item.last_checked_unix) >= 900).cloned().collect(),
        Err(_) => return,
    };
    for original in due {
        let mut seen = original.seen_sources.clone();
        let mut last_error = None;
        match fetch_feed(&original.source).await {
            Ok(feed) => for item in feed.entries {
                if !item.enclosure || seen.contains(&item.source) || validated_feed_url(&item.source).is_err() { continue; }
                let duplicate = state.downloads.lock().map(|entries| entries.values().any(|download| download.source == item.source)).unwrap_or(true);
                if duplicate { seen.push(item.source); continue; }
                match downloads::enqueue(state, item.source.clone(), Default::default()).await {
                    Ok(_) => seen.push(item.source),
                    Err(error) => last_error = Some(error),
                }
            },
            Err(error) => last_error = Some(error),
        }
        let excess = seen.len().saturating_sub(1000);
        seen.drain(..excess);
        if let Ok(mut feeds) = state.feeds.lock() {
            if !feeds.get(&original.id).is_some_and(|item| item.auto_download && item.source == original.source) { continue; }
            let mut next = feeds.clone();
            if let Some(item) = next.get_mut(&original.id) {
                item.seen_sources = seen;
                item.last_checked_unix = unix_now();
                item.error = last_error;
            }
            if save_feeds(state, &next).is_ok() { *feeds = next; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_enclosures_are_found_and_private_feeds_blocked() {
        let xml = br#"<rss version="2.0"><channel><title>Updates</title>
            <item><title>File 1</title><enclosure url="https://example.org/file.zip" length="1" type="application/zip"/></item>
            <item><title>Post</title><link>https://example.org/post</link></item></channel></rss>"#;
        let feed = parse_feed(xml).unwrap();
        assert_eq!(feed.title, "Updates");
        assert!(feed.entries[0].enclosure);
        assert!(!feed.entries[1].enclosure);
        assert!(validated_feed_url("https://example.org/feed").is_ok());
        assert!(validated_feed_url("http://localhost/feed").is_err());
        assert!(validated_feed_url("file:///etc/passwd").is_err());
        assert!(validated_feed_url("https://example.org:8443/feed").is_err());
        assert!(!public_ipv4(std::net::Ipv4Addr::new(192, 168, 1, 2)));
        assert!(public_ipv4(std::net::Ipv4Addr::new(1, 1, 1, 1)));
    }

    #[test]
    fn subscriptions_default_to_manual() {
        let feed: FeedSubscription = serde_json::from_str(r#"{"id":"a","source":"https://example.org/rss","title":"x"}"#).unwrap();
        assert!(!feed.auto_download);
        assert!(feed.seen_sources.is_empty());
    }
}
