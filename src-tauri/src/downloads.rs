//! Download records, aria2 submission, live synchronisation and per-download commands.

use crate::{
    connection, platform,
    settings::{aria2_server_connections, Settings},
    staging,
    state::AppState,
    util::{self, clean_text, file_name_from_source, sanitize_file_name, unix_now},
};
use base64::Engine as _;
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tauri::{Manager, State};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadOptions {
    /// Explicit folder; empty means "route by category".
    pub directory: String,
    pub file_name: String,
    pub category: String,
    pub referer: String,
    pub cookie: String,
    pub user_agent: String,
    pub headers: Vec<String>,
    pub username: String,
    pub password: String,
    /// aria2 checksum syntax, e.g. `sha-256=abc…`.
    pub checksum: String,
    pub connections: u8,
    pub speed_limit_kib: u64,
    pub start_paused: bool,
    pub mirrors: Vec<String>,
    pub description: String,
    /// Queue to put the download in (empty = none).
    pub queue: String,
    /// When the file already exists: "rename" keeps both, "overwrite"
    /// replaces it. Empty follows the setting.
    pub duplicate: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub gid: String,
    pub source: String,
    #[serde(default)]
    pub is_torrent: bool,
    pub name: String,
    pub status: String,
    pub completed_length: u64,
    pub total_length: u64,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub path: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub files: Vec<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub added_at: u64,
    #[serde(default)]
    pub completed_at: u64,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub connections: u32,
    #[serde(default)]
    pub queue_position: Option<u32>,
    #[serde(default)]
    pub options: DownloadOptions,
    /// Private folder that holds this download until it finishes. Empty when
    /// it is written straight to `output_dir`.
    #[serde(default)]
    pub temp_dir: String,
    /// Everything arrived, but it couldn't be moved to `output_dir`.
    #[serde(default)]
    pub move_failed: bool,
    /// Torrent metadata files saved next to the download, deleted with it done.
    #[serde(default)]
    pub leftovers: Vec<String>,
    /// Paused because the internet went away; carries on when it is back.
    #[serde(default)]
    pub offline: bool,
    /// There is internet, but it is mobile data: waits for Wi-Fi.
    #[serde(default)]
    pub wants_wifi: bool,
}

impl Download {
    pub fn waits_for_internet(&self) -> bool { self.offline && self.status == "paused" }

    /// A torrent that has everything and only uploads.
    fn is_seeding(&self) -> bool { self.total_length > 0 && self.completed_length >= self.total_length }
}

/// Whether files are downloading, and whether any are paused or waiting their turn.
pub fn activity(state: &AppState) -> (bool, bool) {
    state.downloads.lock().map(|entries| (
        entries.values().any(|item| item.status == "active" && !item.is_seeding()),
        entries.values().any(|item| matches!(item.status.as_str(), "waiting" | "paused")),
    )).unwrap_or_default()
}

pub const LIVE_STATES: [&str; 4] = ["active", "waiting", "paused", "recovering"];

pub fn is_live(status: &str) -> bool { LIVE_STATES.contains(&status) }

fn is_metadata_file(path: &Path) -> bool {
    matches!(util::extension_of(&path.to_string_lossy()).as_deref(), Some("torrent" | "meta4" | "metalink"))
}

fn is_missing_gid_error(error: &str) -> bool {
    let normalized = error.to_ascii_lowercase();
    normalized.contains("gid") && normalized.contains("not found")
}

pub fn validate_source(input: &str) -> Result<(), String> {
    if input.len() > 8192 { return Err("Download address is too long".into()); }
    if input.is_empty() { return Err("Paste a download link, magnet link or choose a .torrent file".into()); }
    if input.chars().any(|ch| matches!(ch, '\n' | '\r' | '\0')) { return Err("Download address contains invalid characters".into()); }
    if let Some(query) = input.strip_prefix("magnet:?") {
        let has_hash = query.split('&').any(|part| {
            part.strip_prefix("xt=urn:btih:").or_else(|| part.strip_prefix("xt=urn:btmh:")).is_some_and(|hash| !hash.is_empty())
        });
        return if has_hash { Ok(()) } else { Err("Magnet link has no BitTorrent info hash".into()) };
    }
    if input.contains("://") {
        let parsed = url::Url::parse(input).map_err(|_| "This is not a valid download link")?;
        match parsed.scheme() {
            "http" | "https" | "ftp" | "sftp" => {
                if parsed.host_str().is_none() { return Err("Download link has no host".into()); }
            }
            "file" => {
                let path = parsed.to_file_path().map_err(|_| "Invalid local file link")?;
                if !is_metadata_file(&path) { return Err("Only .torrent and .metalink files can be opened from disk".into()); }
            }
            _ => return Err("Supported: HTTP, HTTPS, FTP, SFTP, magnet links and .torrent/.metalink files".into()),
        }
    } else if !is_metadata_file(Path::new(input)) {
        return Err("Enter a link (http, https, ftp, magnet) or choose a .torrent/.metalink file".into());
    }
    Ok(())
}

fn header_safe(value: &str, max: usize) -> bool {
    value.len() <= max && !value.chars().any(|ch| matches!(ch, '\r' | '\n' | '\0'))
}

pub fn validate_options(options: &DownloadOptions) -> Result<(), String> {
    if options.directory.len() > 4096 { return Err("Folder path is too long".into()); }
    if !options.file_name.is_empty() && sanitize_file_name(&options.file_name) != options.file_name.trim() {
        return Err("File name cannot contain / \\ : * ? \" < > |".into());
    }
    for (label, value, max) in [
        ("Referrer", &options.referer, 4096), ("Cookie", &options.cookie, 16384),
        ("User agent", &options.user_agent, 512), ("User name", &options.username, 512),
        ("Password", &options.password, 512), ("Description", &options.description, 2048),
    ] {
        if !header_safe(value, max) { return Err(format!("{label} is invalid or too long")); }
    }
    if options.headers.len() > 32 || options.headers.iter().any(|header| !header_safe(header, 4096) || !header.contains(':')) {
        return Err("Custom headers must look like 'Name: value', one per line".into());
    }
    if !options.checksum.is_empty() {
        let (algorithm, digest) = options.checksum.split_once('=').ok_or("Checksum must look like sha-256=<hex>")?;
        if !matches!(algorithm, "md5" | "sha-1" | "sha-224" | "sha-256" | "sha-384" | "sha-512" | "adler32")
            || digest.is_empty() || !digest.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return Err("Checksum must look like sha-256=<hex digest>".into());
        }
    }
    if options.connections > 32 { return Err("Connections must be 1–32".into()); }
    if options.queue.len() > 64 { return Err("Invalid queue".into()); }
    if !matches!(options.duplicate.as_str(), "" | "rename" | "overwrite") { return Err("Invalid duplicate file action".into()); }
    if options.mirrors.len() > 16 { return Err("At most 16 mirror links".into()); }
    for mirror in &options.mirrors {
        let parsed = url::Url::parse(mirror).map_err(|_| format!("Invalid mirror link: {mirror}"))?;
        if !matches!(parsed.scheme(), "http" | "https" | "ftp" | "sftp") { return Err("Mirror links must be HTTP, HTTPS or FTP".into()); }
    }
    Ok(())
}

/// Folder for a new download: explicit, else category folder.
pub fn destination_for(settings: &Settings, name_hint: &str, options: &DownloadOptions) -> (PathBuf, String) {
    let category = if !options.category.is_empty() && settings.category_extensions.contains_key(&options.category) {
        Some(options.category.clone())
    } else {
        settings.category_for(name_hint)
    };
    let category_name = category.clone().unwrap_or_default();
    if !options.directory.trim().is_empty() {
        return (PathBuf::from(options.directory.trim()), category_name);
    }
    (settings.category_dir(category.as_deref()), category_name)
}

/// `resume` carries on from a partial file already on disk. Only a retry of
/// the same download may do that: a new download that happens to have the
/// name of an older file would otherwise keep the old file's bytes and only
/// fetch the rest, which leaves a broken file of the right size.
fn aria2_options(settings: &Settings, source: &str, options: &DownloadOptions, destination: &Path, torrent: bool, resume: bool) -> Value {
    let connections = if options.connections > 0 { options.connections } else { settings.connections };
    let mut value = json!({
        "dir": destination.to_string_lossy(),
        "split": connections.to_string(),
        "max-connection-per-server": aria2_server_connections(connections).to_string(),
        "min-split-size": format!("{}M", settings.min_split_size_mib),
        "continue": resume.to_string(),
        "user-agent": if options.user_agent.trim().is_empty() { settings.effective_user_agent().to_string() } else { options.user_agent.trim().to_string() },
    });
    let duplicate = if options.duplicate.is_empty() { settings.duplicate_action.as_str() } else { options.duplicate.as_str() };
    if duplicate == "overwrite" {
        value["allow-overwrite"] = json!("true");
    } else {
        value["auto-file-renaming"] = json!("true");
    }
    if !options.file_name.trim().is_empty() { value["out"] = json!(options.file_name.trim()); }
    if options.speed_limit_kib > 0 { value["max-download-limit"] = json!(format!("{}K", options.speed_limit_kib)); }
    let mut headers: Vec<String> = options.headers.iter().map(|header| header.trim().to_string()).filter(|header| !header.is_empty()).collect();
    if !options.cookie.trim().is_empty() { headers.push(format!("Cookie: {}", options.cookie.trim())); }
    if !headers.is_empty() { value["header"] = json!(headers); }
    if !options.referer.trim().is_empty() { value["referer"] = json!(options.referer.trim()); }
    let parsed = url::Url::parse(source).ok();
    let (user, pass) = if !options.username.is_empty() {
        (options.username.clone(), options.password.clone())
    } else if let Some(login) = parsed.as_ref().and_then(|url| url.host_str()).and_then(|host| settings.login_for(host)) {
        (login.username.clone(), login.password.clone())
    } else { (String::new(), String::new()) };
    if !user.is_empty() {
        let ftp = parsed.as_ref().is_some_and(|url| matches!(url.scheme(), "ftp" | "sftp"));
        value[if ftp { "ftp-user" } else { "http-user" }] = json!(user);
        value[if ftp { "ftp-passwd" } else { "http-passwd" }] = json!(pass);
    }
    if !options.checksum.is_empty() { value["checksum"] = json!(options.checksum); }
    if options.start_paused { value["pause"] = json!("true"); }
    if torrent {
        value["seed-time"] = json!(settings.seed_minutes.to_string());
        if settings.seed_ratio > 0.0 { value["seed-ratio"] = json!(format!("{:.2}", settings.seed_ratio)); }
    }
    value
}

enum Payload { Uris(Vec<String>), Torrent(Vec<u8>), Metalink(Vec<u8>) }

fn gid_from(value: &Value) -> Result<String, String> {
    value.as_str().map(str::to_string)
        .or_else(|| value.as_array().and_then(|list| list.first()).and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| "The engine returned an unexpected download id".into())
}

async fn submit(state: &AppState, payload: Payload, source: String, display_name: String, mut options: DownloadOptions, resume: Option<String>) -> Result<Download, String> {
    validate_options(&options)?;
    options.file_name = options.file_name.trim().to_string();
    let settings = state.settings_snapshot()?;
    let name_hint = if !options.file_name.is_empty() { options.file_name.clone() } else if !display_name.is_empty() { display_name.clone() } else { source.clone() };
    let torrent = matches!(payload, Payload::Torrent(_)) || source.starts_with("magnet:")
        || util::extension_of(source.split(['?', '#']).next().unwrap_or(&source)).as_deref() == Some("torrent");
    let (destination, category) = destination_for(&settings, &name_hint, &options);
    fs::create_dir_all(&destination).map_err(|error| format!("Could not create folder {}: {error}", destination.display()))?;
    // Metalink files can hold several downloads that aren't all tracked, so they are never staged.
    let temp_dir = match &resume {
        Some(previous) => previous.clone(),
        None if matches!(payload, Payload::Metalink(_)) => String::new(),
        None => staging::create(&settings.temp_dir).map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    let folder = if temp_dir.is_empty() { destination.clone() } else { PathBuf::from(&temp_dir) };
    fs::create_dir_all(&folder).map_err(|error| format!("Could not create folder {}: {error}", folder.display()))?;
    let leftovers = match &payload {
        // The engine keeps a copy of an added torrent, named after its hash.
        Payload::Torrent(bytes) | Payload::Metalink(bytes) if temp_dir.is_empty() => {
            let hash: String = <sha1::Sha1 as sha2::Digest>::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
            ["torrent", "meta4", "metalink"].map(|ext| folder.join(format!("{hash}.{ext}")).to_string_lossy().into_owned()).to_vec()
        }
        _ => Vec::new(),
    };
    let aria_options = aria2_options(&settings, &source, &options, &folder, torrent, resume.is_some());
    let submitted = match payload {
        Payload::Uris(uris) => state.engine.rpc("addUri", vec![json!(uris), aria_options]).await,
        Payload::Torrent(bytes) => state.engine.rpc("addTorrent", vec![json!(base64::engine::general_purpose::STANDARD.encode(bytes)), json!([]), aria_options]).await,
        Payload::Metalink(bytes) => state.engine.rpc("addMetalink", vec![json!(base64::engine::general_purpose::STANDARD.encode(bytes)), aria_options]).await,
    };
    let gid = match submitted.and_then(|result| gid_from(&result)) {
        Ok(gid) => gid,
        Err(error) => {
            if resume.is_none() { staging::discard(&temp_dir); }
            return Err(error);
        }
    };
    let name = if !options.file_name.is_empty() { options.file_name.clone() }
        else if !display_name.is_empty() { display_name }
        else if source.starts_with("magnet:") { magnet_name(&source).unwrap_or_else(|| "Magnet link".into()) }
        else { let name = file_name_from_source(&source); if name.is_empty() { "download".into() } else { name } };
    let item = Download {
        gid, source, is_torrent: torrent, name,
        status: if options.start_paused { "paused" } else { "waiting" }.into(),
        output_dir: destination.to_string_lossy().into_owned(),
        added_at: unix_now(), category, options, temp_dir, leftovers,
        ..Default::default()
    };
    {
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        entries.insert(item.gid.clone(), item.clone());
        // aria2 has already accepted the transfer; a failed history write
        // must not be reported as a failed add (that invites duplicates).
        if let Err(error) = util::save_json(&state.history_path(), &*entries) {
            eprintln!("Download started but history could not be saved: {error}");
        }
    }
    let _ = state.engine.rpc("saveSession", vec![]).await;
    if !item.options.queue.is_empty() {
        if let Err(error) = crate::queues::assign(state, &item.options.queue, std::slice::from_ref(&item.gid)) {
            eprintln!("Download added but not queued: {error}");
        }
    }
    state.notify_downloads_changed();
    Ok(item)
}

fn magnet_name(source: &str) -> Option<String> {
    let parsed = url::Url::parse(source).ok()?;
    parsed.query_pairs().find(|(key, _)| key == "dn").map(|(_, value)| clean_text(&value, 200))
}

pub async fn enqueue(state: &AppState, source: String, options: DownloadOptions) -> Result<Download, String> {
    enqueue_inner(state, source, options, None).await
}

async fn enqueue_inner(state: &AppState, source: String, options: DownloadOptions, resume: Option<String>) -> Result<Download, String> {
    let input = source.trim().to_string();
    validate_source(&input)?;
    if input.contains("://") && !input.starts_with("file://") || input.starts_with("magnet:") {
        let mut uris = vec![input.clone()];
        uris.extend(options.mirrors.iter().filter(|mirror| *mirror != &input).cloned());
        return submit(state, Payload::Uris(uris), input, String::new(), options, resume).await;
    }
    let path = if input.starts_with("file://") {
        url::Url::parse(&input).map_err(|e| e.to_string())?.to_file_path().map_err(|_| "Invalid file link")?
    } else { PathBuf::from(&input) };
    let bytes = read_metadata_file(&path)?;
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("Torrent").to_string();
    let payload = if util::extension_of(&input).as_deref() == Some("torrent") { Payload::Torrent(bytes) } else { Payload::Metalink(bytes) };
    submit(state, payload, path.to_string_lossy().into_owned(), stem, options, resume).await
}

fn read_metadata_file(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|_| format!("File not found: {}", path.display()))?;
    if !metadata.is_file() { return Err("Choose a .torrent or .metalink file".into()); }
    if metadata.len() > 32 * 1024 * 1024 { return Err("Torrent/metalink file is larger than 32 MB".into()); }
    fs::read(path).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn add_download(state: State<'_, AppState>, source: String, options: Option<DownloadOptions>) -> Result<Download, String> {
    enqueue(&state, source, options.unwrap_or_default()).await
}

/// Add a torrent/metalink whose bytes came from drag-and-drop.
#[tauri::command]
pub async fn add_metadata_bytes(state: State<'_, AppState>, file_name: String, data: String, options: Option<DownloadOptions>) -> Result<Download, String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|_| "Invalid file data")?;
    if bytes.len() > 32 * 1024 * 1024 { return Err("Torrent/metalink file is larger than 32 MB".into()); }
    let name = sanitize_file_name(&file_name);
    let payload = match util::extension_of(&name).as_deref() {
        Some("torrent") => Payload::Torrent(bytes),
        Some("meta4" | "metalink") => Payload::Metalink(bytes),
        _ => return Err("Only .torrent and .metalink files can be dropped".into()),
    };
    let stem = Path::new(&name).file_stem().and_then(|stem| stem.to_str()).unwrap_or("Torrent").to_string();
    submit(&state, payload, name, stem, options.unwrap_or_default(), None).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchResult { pub added: usize, pub errors: Vec<String> }

#[tauri::command]
pub async fn add_batch(state: State<'_, AppState>, sources: Vec<String>, options: Option<DownloadOptions>) -> Result<BatchResult, String> {
    if sources.is_empty() || sources.len() > 1000 { return Err("A batch must contain 1–1000 links".into()); }
    let options = options.unwrap_or_default();
    validate_options(&options)?;
    let mut result = BatchResult { added: 0, errors: Vec::new() };
    for (index, source) in sources.into_iter().enumerate() {
        let mut item_options = options.clone();
        item_options.file_name.clear();
        match enqueue(&state, source, item_options).await {
            Ok(_) => result.added += 1,
            Err(error) => result.errors.push(format!("Line {}: {error}", index + 1)),
        }
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// Probing a link before it is added (size, name, resume support).

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub final_url: String,
    pub file_name: String,
    pub size: Option<u64>,
    pub mime: String,
    pub resumable: Option<bool>,
    pub category: String,
    pub directory: String,
    pub file_exists: bool,
    pub duplicate: Option<Download>,
    pub error: Option<String>,
}

pub fn content_disposition_name(value: &str) -> Option<String> {
    let mut plain = None;
    for part in value.split(';').map(str::trim) {
        let lower = part.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let raw = &part[10..];
            let encoded = raw.splitn(3, '\'').nth(2).unwrap_or(raw).trim_matches('"');
            let decoded = percent_encoding::percent_decode_str(encoded).decode_utf8_lossy().into_owned();
            let name = sanitize_file_name(&decoded);
            if !name.is_empty() { return Some(name); }
        } else if lower.starts_with("filename=") {
            let name = sanitize_file_name(part[9..].trim().trim_matches('"'));
            if !name.is_empty() { plain = Some(name); }
        }
    }
    plain
}

pub fn http_client(settings: &Settings, timeout: Duration) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent(settings.effective_user_agent().to_string());
    if settings.proxy.mode == "manual" && !settings.proxy.url.trim().is_empty() {
        let mut proxy = reqwest::Proxy::all(settings.proxy.url.trim()).map_err(|error| format!("Invalid proxy: {error}"))?;
        if !settings.proxy.username.is_empty() { proxy = proxy.basic_auth(&settings.proxy.username, &settings.proxy.password); }
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|error| error.to_string())
}

fn find_duplicate(state: &AppState, source: &str) -> Option<Download> {
    state.downloads.lock().ok()?.values().find(|item| item.source == source).cloned()
}

#[tauri::command]
pub async fn probe_url(state: State<'_, AppState>, url: String, options: Option<DownloadOptions>) -> Result<Probe, String> {
    let url = url.trim().to_string();
    validate_source(&url)?;
    let options = options.unwrap_or_default();
    let settings = state.settings_snapshot()?;
    let mut probe = Probe { final_url: url.clone(), duplicate: find_duplicate(&state, &url), ..Default::default() };
    let is_http = url.starts_with("http://") || url.starts_with("https://");
    if is_http {
        match probe_http(&settings, &url, &options).await {
            Ok((final_url, name, size, mime, resumable)) => {
                probe.final_url = final_url;
                probe.file_name = name;
                probe.size = size;
                probe.mime = mime;
                probe.resumable = resumable;
            }
            Err(error) => probe.error = Some(error),
        }
    }
    if probe.file_name.is_empty() {
        probe.file_name = if url.starts_with("magnet:") { magnet_name(&url).unwrap_or_default() } else { file_name_from_source(&url) };
    }
    if !options.file_name.trim().is_empty() { probe.file_name = options.file_name.trim().to_string(); }
    let (directory, category) = destination_for(&settings, if probe.file_name.is_empty() { &url } else { &probe.file_name }, &options);
    probe.category = category;
    probe.file_exists = !probe.file_name.is_empty() && directory.join(&probe.file_name).exists();
    if probe.duplicate.is_none() && !probe.file_name.is_empty() {
        // A different link that saves to the same file counts as well.
        let target = directory.join(&probe.file_name);
        probe.duplicate = state.downloads.lock().ok()
            .and_then(|entries| entries.values().find(|item| final_path(item).is_some_and(|path| path == target)).cloned());
    }
    probe.directory = directory.to_string_lossy().into_owned();
    Ok(probe)
}

async fn probe_http(settings: &Settings, url: &str, options: &DownloadOptions) -> Result<(String, String, Option<u64>, String, Option<bool>), String> {
    let client = http_client(settings, Duration::from_secs(12))?;
    let mut request = client.get(url).header("Range", "bytes=0-0");
    if !options.user_agent.trim().is_empty() { request = request.header("User-Agent", options.user_agent.trim()); }
    if !options.referer.trim().is_empty() { request = request.header("Referer", options.referer.trim()); }
    if !options.cookie.trim().is_empty() { request = request.header("Cookie", options.cookie.trim()); }
    for header in &options.headers {
        if let Some((name, value)) = header.split_once(':') { request = request.header(name.trim(), value.trim()); }
    }
    let host = url::Url::parse(url).ok().and_then(|parsed| parsed.host_str().map(str::to_string)).unwrap_or_default();
    if !options.username.is_empty() {
        request = request.basic_auth(&options.username, Some(&options.password));
    } else if let Some(login) = settings.login_for(&host) {
        request = request.basic_auth(&login.username, Some(&login.password));
    }
    let response = request.send().await.map_err(|error| format!("Could not reach the server: {error}"))?;
    let status = response.status();
    if !status.is_success() { return Err(format!("Server replied HTTP {}", status.as_u16())); }
    let headers = response.headers();
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or("").to_string();
    let final_url = response.url().to_string();
    let mut name = content_disposition_name(&header("content-disposition")).unwrap_or_default();
    if name.is_empty() { name = file_name_from_source(&final_url); }
    let (size, resumable) = if status.as_u16() == 206 {
        (header("content-range").rsplit('/').next().and_then(|total| total.trim().parse::<u64>().ok()), Some(true))
    } else {
        (header("content-length").parse::<u64>().ok(), Some(header("accept-ranges").eq_ignore_ascii_case("bytes")))
    };
    let mime = clean_text(header("content-type").split(';').next().unwrap_or(""), 100);
    if name.is_empty() || !name.contains('.') {
        if let Some(ext) = extension_for_mime(&mime) {
            if name.is_empty() { name = format!("download.{ext}"); } else { name = format!("{name}.{ext}"); }
        }
    }
    Ok((final_url, name, size, mime, resumable))
}

fn extension_for_mime(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "application/zip" => "zip", "application/pdf" => "pdf", "application/x-7z-compressed" => "7z",
        "application/vnd.rar" | "application/x-rar-compressed" => "rar", "application/gzip" => "gz",
        "video/mp4" => "mp4", "video/webm" => "webm", "video/x-matroska" => "mkv", "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a", "image/jpeg" => "jpg", "image/png" => "png", "image/gif" => "gif",
        "application/x-msdownload" | "application/vnd.microsoft.portable-executable" => "exe",
        "application/x-apple-diskimage" => "dmg", "application/vnd.debian.binary-package" => "deb",
        "application/x-bittorrent" => "torrent", "text/plain" => "txt",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Live synchronisation with aria2 (3 RPCs per tick instead of one per row).

const SYNC_KEYS: [&str; 14] = ["gid", "status", "totalLength", "completedLength", "downloadSpeed", "uploadSpeed",
    "connections", "files", "bittorrent", "errorMessage", "followedBy", "following", "dir", "infoHash"];

#[derive(Default)]
pub struct SyncOutcome {
    pub changed: bool,
    pub finished: Vec<Download>,
    pub failed: Vec<Download>,
    pub download_speed: u64,
    pub upload_speed: u64,
    pub active: usize,
}

fn number(status: &Value, key: &str) -> u64 {
    status.get(key).and_then(Value::as_str).and_then(|raw| raw.parse().ok()).unwrap_or(0)
}

pub fn apply_status(item: &mut Download, status: &Value) {
    item.status = status.get("status").and_then(Value::as_str).unwrap_or("unknown").to_string();
    if status.get("bittorrent").is_some() { item.is_torrent = true; }
    item.completed_length = number(status, "completedLength");
    item.total_length = number(status, "totalLength");
    item.download_speed = number(status, "downloadSpeed");
    item.upload_speed = number(status, "uploadSpeed");
    item.connections = number(status, "connections") as u32;
    if let Some(name) = status.pointer("/bittorrent/info/name").and_then(Value::as_str) {
        item.name = clean_text(name, 250);
    }
    if let Some(files) = status.get("files").and_then(Value::as_array) {
        let torrent = item.is_torrent;
        let paths: Vec<String> = files.iter()
            // Never record unselected torrent files: they may be unrelated local files.
            .filter(|entry| !torrent || entry.get("selected").and_then(Value::as_str) == Some("true"))
            .filter_map(|entry| entry.get("path").and_then(Value::as_str))
            .filter(|path| !path.trim().is_empty() && !path.starts_with("[METADATA]"))
            .map(str::to_string).collect();
        if !paths.is_empty() {
            item.path = paths[0].clone();
            if !torrent && item.options.file_name.is_empty() {
                if let Some(name) = Path::new(&paths[0]).file_name().and_then(|name| name.to_str()) { item.name = name.to_string(); }
            }
            item.files = paths;
        }
    }
    // A download in a private folder keeps showing where it will end up.
    if let Some(dir) = status.get("dir").and_then(Value::as_str).filter(|dir| !dir.is_empty() && item.temp_dir.is_empty()) {
        item.output_dir = dir.to_string();
    }
    if item.status == "error" {
        item.error = status.get("errorMessage").and_then(Value::as_str).map(|message| clean_text(message, 500));
    } else {
        item.error = None;
    }
    // Not by speed: the engine shows the last one for a while after a pause.
    if !is_live(&item.status) { item.offline = false; }
    if item.status != "active" { item.download_speed = 0; item.upload_speed = 0; item.connections = 0; }
}

/// Lifecycle changes are written immediately; progress is checkpointed.
pub fn requires_immediate_save(old: &Download, new: &Download) -> bool {
    old.status != new.status || old.source != new.source || old.name != new.name || old.is_torrent != new.is_torrent
        || old.path != new.path || old.output_dir != new.output_dir || old.files != new.files || old.error != new.error
}

fn child_from(parent: &Download, gid: &str) -> Download {
    let mut leftovers = parent.leftovers.clone();
    // The .torrent file that was downloaded to start this one.
    leftovers.extend(parent.files.iter().filter(|path| is_metadata_file(Path::new(path))).cloned());
    Download {
        gid: gid.to_string(), source: parent.source.clone(), is_torrent: true, name: parent.name.clone(),
        status: "waiting".into(), output_dir: parent.output_dir.clone(), added_at: parent.added_at,
        category: parent.category.clone(), options: parent.options.clone(),
        temp_dir: parent.temp_dir.clone(), leftovers, ..Default::default()
    }
}

pub async fn sync(state: &AppState) -> Result<SyncOutcome, String> {
    let keys = json!(SYNC_KEYS);
    let (active, waiting) = futures_util::join!(
        state.engine.rpc("tellActive", vec![keys.clone()]),
        state.engine.rpc("tellWaiting", vec![json!(0), json!(5000), keys.clone()]),
    );
    let active = active?;
    let waiting = waiting?;
    let mut live: BTreeMap<String, (Value, Option<u32>)> = BTreeMap::new();
    for entry in active.as_array().into_iter().flatten() {
        if let Some(gid) = entry.get("gid").and_then(Value::as_str) { live.insert(gid.to_string(), (entry.clone(), None)); }
    }
    for (position, entry) in waiting.as_array().into_iter().flatten().enumerate() {
        if let Some(gid) = entry.get("gid").and_then(Value::as_str) { live.insert(gid.to_string(), (entry.clone(), Some(position as u32))); }
    }
    let tracked: Vec<(String, String)> = state.downloads.lock().map_err(|e| e.to_string())?
        .values().map(|item| (item.gid.clone(), item.status.clone())).collect();
    let known: BTreeSet<String> = tracked.iter().map(|(gid, _)| gid.clone()).collect();

    // Rows that left the live lists: ask aria2 directly (finished, failed, or gone).
    let missing: Vec<String> = tracked.iter()
        .filter(|(gid, status)| is_live(status) && !live.contains_key(gid))
        .map(|(gid, _)| gid.clone()).collect();
    let mut resolved: BTreeMap<String, Option<Value>> = BTreeMap::new();
    let lookups: Vec<(String, Result<Value, String>)> = stream::iter(missing.into_iter().map(|gid| async move {
        let result = state.engine.rpc("tellStatus", vec![json!(gid.clone()), json!(SYNC_KEYS)]).await;
        (gid, result)
    })).buffer_unordered(8).collect().await;
    for (gid, result) in lookups {
        match result {
            Ok(status) => { resolved.insert(gid, Some(status)); }
            Err(error) if is_missing_gid_error(&error) => { resolved.insert(gid, None); }
            Err(_) => {} // Unknown: leave untouched until the next tick.
        }
    }
    // Follow-up transfers (torrent payload after metadata) that finished
    // between ticks never appear in the live lists; fetch them explicitly.
    let mut follow_ups: Vec<String> = Vec::new();
    for status in resolved.values().flatten().chain(live.values().map(|(status, _)| status)) {
        for child in status.get("followedBy").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !known.contains(child) && !live.contains_key(child) && !follow_ups.iter().any(|gid| gid == child) {
                follow_ups.push(child.to_string());
            }
        }
    }
    let mut follow_status: BTreeMap<String, Value> = BTreeMap::new();
    for gid in follow_ups {
        if let Ok(status) = state.engine.rpc("tellStatus", vec![json!(gid.clone()), json!(SYNC_KEYS)]).await {
            follow_status.insert(gid, status);
        }
    }

    let mut outcome = SyncOutcome::default();
    for (status, _) in live.values() {
        if status.get("status").and_then(Value::as_str) == Some("active") {
            outcome.active += 1;
            outcome.download_speed += number(status, "downloadSpeed");
            outcome.upload_speed += number(status, "uploadSpeed");
        }
    }

    let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
    let mut urgent = false;
    let mut changed = false;
    let mut remove_parents: Vec<String> = Vec::new();
    let mut adopt: Vec<(String, Value, Option<u32>)> = Vec::new();
    let mut heirs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (gid, (status, position)) in &live {
        if !entries.contains_key(gid) {
            if let Some(parent) = status.get("following").and_then(Value::as_str) {
                if entries.contains_key(parent) { adopt.push((gid.clone(), status.clone(), *position)); }
            }
        }
    }
    for (gid, status) in &follow_status {
        if let Some(parent) = status.get("following").and_then(Value::as_str) {
            if entries.contains_key(parent) && !entries.contains_key(gid) { adopt.push((gid.clone(), status.clone(), None)); }
        }
    }
    for (gid, status, position) in adopt {
        let parent_gid = status.get("following").and_then(Value::as_str).unwrap_or_default().to_string();
        let Some(parent) = entries.get(&parent_gid).cloned() else { continue };
        let mut child = child_from(&parent, &gid);
        apply_status(&mut child, &status);
        // The engine saves a magnet link's metadata under its hash.
        if let Some(hash) = status.get("infoHash").and_then(Value::as_str).filter(|_| child.source.starts_with("magnet:") && child.temp_dir.is_empty()) {
            child.leftovers.push(Path::new(&child.output_dir).join(format!("{hash}.torrent")).to_string_lossy().into_owned());
        }
        child.queue_position = position;
        heirs.entry(parent_gid.clone()).or_default().push(gid.clone());
        entries.insert(gid, child);
        remove_parents.push(parent_gid);
        urgent = true;
        changed = true;
    }
    for (parent, children) in &heirs { crate::queues::replace_member(state, parent, children); }
    let now = unix_now();
    let gids: Vec<String> = entries.keys().cloned().collect();
    for gid in gids {
        let Some(old) = entries.get(&gid).cloned() else { continue };
        let mut next = old.clone();
        if let Some((status, position)) = live.get(&gid) {
            apply_status(&mut next, status);
            next.queue_position = *position;
        } else if let Some(result) = resolved.get(&gid) {
            match result {
                Some(status) => { apply_status(&mut next, status); next.queue_position = None; }
                None => {
                    next.status = "interrupted".into();
                    next.download_speed = 0;
                    next.upload_speed = 0;
                    next.connections = 0;
                    next.queue_position = None;
                }
            }
            // A metadata-only transfer that handed off to a payload transfer.
            if let Some(status) = result {
                if status.get("followedBy").and_then(Value::as_array).is_some_and(|list| !list.is_empty()) && next.status == "complete" {
                    let has_child = status["followedBy"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|child| entries.contains_key(child));
                    if has_child { remove_parents.push(gid.clone()); }
                    // Its follow-up isn't known yet; look again on the next tick.
                    else if !next.temp_dir.is_empty() { continue; }
                }
            }
        } else {
            continue;
        }
        if next.status == "complete" && old.status != "complete" {
            next.completed_at = now;
            if !remove_parents.contains(&gid) {
                // Finished in its private folder: it is done once it has been moved.
                if !next.temp_dir.is_empty() { next.status = "moving".into(); }
                else { remove_leftovers(&next); outcome.finished.push(next.clone()); }
            }
        }
        if next.status == "error" && old.status != "error" {
            // Before the lock on the list is released, so queues never see it as failed too early.
            if let Ok(mut failing) = state.failing.lock() { failing.insert(gid.clone()); }
            outcome.failed.push(next.clone());
        }
        if next != old {
            urgent |= requires_immediate_save(&old, &next);
            changed = true;
            entries.insert(gid, next);
        }
    }
    for parent in remove_parents {
        if entries.remove(&parent).is_some() { changed = true; urgent = true; }
    }
    for item in std::mem::take(&mut *state.moved.lock().map_err(|e| e.to_string())?) {
        if item.move_failed { outcome.failed.push(item); } else { outcome.finished.push(item); }
        changed = true;
    }
    // Also picks up moves that were cut off when Namao closed.
    for item in entries.values().filter(|item| item.status == "moving") { start_move(state, item); }
    if changed {
        if let Ok(mut last) = state.last_history_save.lock() {
            if urgent || last.elapsed() >= Duration::from_secs(10) {
                match util::save_json(&state.history_path(), &*entries) {
                    Ok(()) => *last = Instant::now(),
                    Err(error) => eprintln!("Unable to save download history: {error}"),
                }
            }
        }
    }
    outcome.changed = changed;
    Ok(outcome)
}

fn start_move(state: &AppState, item: &Download) {
    if !state.moving.lock().is_ok_and(|mut moving| moving.insert(item.gid.clone())) { return; }
    let overwrite = match item.options.duplicate.as_str() {
        "" => state.settings_snapshot().is_ok_and(|settings| settings.duplicate_action == "overwrite"),
        choice => choice == "overwrite",
    };
    let (app, item) = (state.app.clone(), item.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let result = staging::move_into(&item.files, Path::new(&item.temp_dir), Path::new(&item.output_dir), overwrite);
        if let Some(state) = app.try_state::<AppState>() { finish_move(&state, &item.gid, result); }
    });
}

fn finish_move(state: &AppState, gid: &str, result: Result<Vec<String>, String>) {
    if let Ok(mut entries) = state.downloads.lock() {
        let mut emptied = None;
        if let Some(item) = entries.get_mut(gid) {
            emptied = apply_move(item, result);
            if let Ok(mut moved) = state.moved.lock() { moved.push(item.clone()); }
        }
        if let Some(folder) = emptied { discard_unshared(&entries, &folder); }
        if let Err(error) = util::save_json(&state.history_path(), &*entries) { eprintln!("History save failed: {error}"); }
    }
    if let Ok(mut moving) = state.moving.lock() { moving.remove(gid); }
    state.notify_downloads_changed();
}

/// Record how a move ended. Returns the private folder when it is no longer needed.
fn apply_move(item: &mut Download, result: Result<Vec<String>, String>) -> Option<String> {
    match result {
        Ok(files) => {
            item.status = "complete".into();
            item.path = files[0].clone();
            // The name changes when a file with the same name was there already.
            if !item.is_torrent {
                if let Some(name) = Path::new(&item.path).file_name() { item.name = name.to_string_lossy().into_owned(); }
            } else if files.len() > 1 {
                if let Some(root) = Path::new(&item.path).strip_prefix(&item.output_dir).ok().and_then(|path| path.components().next()) {
                    item.name = root.as_os_str().to_string_lossy().into_owned();
                }
            }
            item.files = files;
            item.completed_at = unix_now();
            Some(std::mem::take(&mut item.temp_dir))
        }
        Err(error) => {
            item.status = "error".into();
            item.error = Some(clean_text(&error, 500));
            item.move_failed = true;
            None
        }
    }
}

/// Delete a private folder unless another download (from the same metalink) still uses it.
fn discard_unshared(entries: &BTreeMap<String, Download>, folder: &str) {
    if !entries.values().any(|item| item.temp_dir == folder) { staging::discard(folder); }
}

/// Delete the metadata files that a torrent or magnet link left next to it.
fn remove_leftovers(item: &Download) {
    for path in item.leftovers.iter().map(Path::new) {
        if is_metadata_file(path) && !item.files.iter().any(|file| Path::new(file) == path) { let _ = fs::remove_file(path); }
    }
}

#[tauri::command]
pub fn list_downloads(state: State<'_, AppState>) -> Result<Vec<Download>, String> {
    Ok(state.downloads.lock().map_err(|e| e.to_string())?.values().cloned().collect())
}

// ---------------------------------------------------------------------------
// Controls.

fn control_method(action: &str, status: &str) -> Result<&'static str, String> {
    match (action, status) {
        ("pause", "active" | "waiting") => Ok("forcePause"),
        ("resume", "paused") => Ok("unpause"),
        ("cancel", "active" | "waiting" | "paused") => Ok("forceRemove"),
        ("pause", "paused") => Err("Already paused".into()),
        ("resume", "active" | "waiting") => Err("Already downloading or queued".into()),
        (_, "complete") => Err("This download has already finished".into()),
        (_, "error" | "removed") => Err("This download has stopped. Use Resume/Retry.".into()),
        ("pause" | "resume" | "cancel", _) => Err("The download is in an unknown state".into()),
        _ => Err("Unsupported action".into()),
    }
}

async fn control_one(state: &AppState, gid: &str, action: &str) -> Result<(), String> {
    let known_status = state.downloads.lock().map_err(|e| e.to_string())?
        .get(gid).map(|item| item.status.clone()).ok_or("Unknown download")?;
    if action == "resume" && matches!(known_status.as_str(), "error" | "removed" | "interrupted") {
        retry(state, gid, false).await?;
        return Ok(());
    }
    let live = state.engine.rpc("tellStatus", vec![json!(gid), json!(["status"])]).await?;
    let status = live.get("status").and_then(Value::as_str).unwrap_or("unknown");
    if action == "resume" && matches!(status, "error" | "removed") {
        retry(state, gid, false).await?;
        return Ok(());
    }
    let method = control_method(action, status)?;
    match action {
        "pause" => crate::queues::hold(state, [gid.to_string()]),
        _ => crate::queues::release(state, [&gid.to_string()]),
    }
    state.engine.rpc(method, vec![json!(gid)]).await?;
    let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
    if let Some(entry) = entries.get_mut(gid) {
        entry.status = match action { "pause" => "paused", "resume" => "waiting", _ => "removed" }.into();
        entry.offline = false;
        entry.download_speed = 0;
        entry.upload_speed = 0;
        entry.connections = 0;
    }
    if let Err(error) = util::save_json(&state.history_path(), &*entries) { eprintln!("History save failed: {error}"); }
    Ok(())
}

#[tauri::command]
pub async fn control_downloads(state: State<'_, AppState>, gids: Vec<String>, action: String) -> Result<usize, String> {
    if !matches!(action.as_str(), "pause" | "resume" | "cancel") { return Err("Unsupported action".into()); }
    let mut done = 0;
    let mut last_error = None;
    for gid in &gids {
        match control_one(&state, gid, &action).await {
            Ok(()) => done += 1,
            Err(error) => last_error = Some(error),
        }
    }
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
    if done == 0 { if let Some(error) = last_error { return Err(error); } }
    Ok(done)
}

#[tauri::command]
pub async fn control_all_downloads(state: State<'_, AppState>, action: String) -> Result<usize, String> {
    control_all(&state, &action).await
}

pub async fn control_all(state: &AppState, action: &str) -> Result<usize, String> {
    let method = match action { "pause" => "forcePauseAll", "resume" => "unpauseAll", _ => return Err("Unsupported action".into()) };
    let unfinished: Vec<String> = state.downloads.lock().map_err(|e| e.to_string())?.values()
        .filter(|item| matches!(item.status.as_str(), "active" | "waiting" | "paused")).map(|item| item.gid.clone()).collect();
    if action == "pause" { crate::queues::hold(state, unfinished); } else { crate::queues::release(state, &unfinished); }
    let videos = crate::media::control_all(state, action);
    state.engine.rpc(method, vec![]).await?;
    let changed = {
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        let mut changed = 0;
        for entry in entries.values_mut() {
            // From here on it is the user's choice.
            entry.offline = false;
            let eligible = if action == "pause" { matches!(entry.status.as_str(), "active" | "waiting") } else { entry.status == "paused" };
            if eligible {
                entry.status = if action == "pause" { "paused" } else { "waiting" }.into();
                entry.download_speed = 0;
                changed += 1;
            }
        }
        if changed > 0 { let _ = util::save_json(&state.history_path(), &*entries); }
        changed
    };
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
    Ok(changed + videos)
}

/// Pause what is running until the internet is back. Links to this computer or
/// the local network keep going.
pub async fn pause_for_outage(state: &AppState) -> Result<(), String> {
    let running: Vec<String> = state.downloads.lock().map_err(|e| e.to_string())?.values()
        .filter(|item| matches!(item.status.as_str(), "active" | "waiting") && !connection::is_local(&item.source))
        .map(|item| item.gid.clone()).collect();
    // The next ones in a running queue wait as well.
    let next = crate::queues::not_started(state);
    if running.is_empty() && next.is_empty() { return Ok(()); }
    let results: Vec<(String, Result<Value, String>)> = stream::iter(running.into_iter().map(|gid| async move {
        let result = state.engine.rpc("forcePause", vec![json!(gid)]).await;
        (gid, result)
    })).buffer_unordered(8).collect().await;
    {
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        for (gid, result) in results {
            // One that just ended cannot be paused; the next sync sees how it ended.
            let (Ok(_), Some(entry)) = (result, entries.get_mut(&gid)) else { continue };
            entry.status = "paused".into();
            entry.offline = true;
            entry.download_speed = 0;
            entry.upload_speed = 0;
            entry.connections = 0;
        }
        for gid in next {
            if let Some(entry) = entries.get_mut(&gid).filter(|entry| entry.status == "paused" && !connection::is_local(&entry.source)) { entry.offline = true; }
        }
        let _ = util::save_json(&state.history_path(), &*entries);
    }
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
    Ok(())
}

/// Note whether the waiting downloads wait for Wi-Fi or for any internet.
pub fn set_waiting_reason(state: &AppState, wifi: bool) {
    let changed = state.downloads.lock().is_ok_and(|mut entries| {
        let mut changed = false;
        for entry in entries.values_mut().filter(|entry| entry.waits_for_internet() && entry.wants_wifi != wifi) { entry.wants_wifi = wifi; changed = true; }
        changed
    });
    if changed { state.notify_downloads_changed(); }
}

/// Turn a download that failed for lack of internet into a paused one. Its
/// progress is kept. Returns false when it has to stay failed.
pub async fn pause_failed(state: &AppState, item: &Download) -> bool {
    if item.move_failed { return false; }
    let (source, error) = (item.source.clone(), item.error.clone().unwrap_or_default());
    let offline = tauri::async_runtime::spawn_blocking(move || connection::caused_by_outage(&source, &error)).await.unwrap_or(false);
    if !offline { return false; }
    // The engine cannot pause a failed download, so it is added again, paused.
    match restart(state, &item.gid, false, true).await {
        Ok(_) => true,
        Err(error) => { eprintln!("Could not keep {} for later: {error}", item.name); false }
    }
}

pub async fn resume_after_outage(state: &AppState) {
    let gids: Vec<String> = state.downloads.lock().map(|entries| entries.values()
        .filter(|item| item.waits_for_internet()).map(|item| item.gid.clone()).collect()).unwrap_or_default();
    if gids.is_empty() { return; }
    for gid in gids {
        // A running queue starts its own downloads, a few at a time.
        let queued = crate::queues::is_running(state, &gid);
        if !queued && state.engine.rpc("unpause", vec![json!(gid)]).await.is_err() { continue; }
        if let Ok(mut entries) = state.downloads.lock() {
            if let Some(entry) = entries.get_mut(&gid) {
                entry.offline = false;
                if !queued { entry.status = "waiting".into(); }
            }
        }
    }
    if let Ok(entries) = state.downloads.lock() { let _ = util::save_json(&state.history_path(), &*entries); }
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
}

/// The server refused or dropped connections, which servers that limit how
/// many connections one computer may open tend to do.
pub fn refused_for_connections(item: &Download) -> bool {
    !item.is_torrent && !item.move_failed && item.error.as_deref().is_some_and(|error| {
        let error = error.to_ascii_lowercase();
        ["429", "503", "too many", "failed to receive data", "reset by peer", "connection refused", "eof"]
            .iter().any(|sign| error.contains(sign))
    })
}

/// Like IDM: when a server limits connections, continue the same download
/// with half as many instead of failing. Progress is kept. Returns true when
/// the download was restarted.
pub async fn retry_with_fewer_connections(state: &AppState, item: &Download, default_connections: u8) -> bool {
    if !refused_for_connections(item) { return false; }
    let current = if item.options.connections > 0 { item.options.connections } else { default_connections };
    if current <= 1 { return false; }
    let fewer = (current / 2).max(1);
    if let Ok(mut entries) = state.downloads.lock() {
        let Some(entry) = entries.get_mut(&item.gid) else { return false };
        entry.options.connections = fewer;
        // Keep writing into the same file so the downloaded part is reused.
        if entry.options.file_name.is_empty() && !entry.name.is_empty() { entry.options.file_name = entry.name.clone(); }
    }
    match retry(state, &item.gid, false).await {
        Ok(_) => true,
        Err(error) => { eprintln!("Could not continue {} with fewer connections: {error}", item.name); false }
    }
}

async fn retry(state: &AppState, gid: &str, allow_complete: bool) -> Result<Download, String> {
    restart(state, gid, allow_complete, false).await
}

/// With `offline` it is added paused, to carry on once the internet is back.
async fn restart(state: &AppState, gid: &str, allow_complete: bool, offline: bool) -> Result<Download, String> {
    let original = state.downloads.lock().map_err(|e| e.to_string())?.get(gid).cloned().ok_or("Unknown download")?;
    let allowed = matches!(original.status.as_str(), "error" | "removed" | "interrupted") || (allow_complete && original.status == "complete");
    if !allowed { return Err("Only stopped, failed or finished downloads can be restarted".into()); }
    if original.move_failed {
        // Everything is here already; only the move has to be done again.
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        let item = entries.get_mut(gid).ok_or("Unknown download")?;
        item.status = "moving".into();
        item.move_failed = false;
        item.error = None;
        return Ok(item.clone());
    }
    // Never start a duplicate while aria2 still owns the original transfer.
    match state.engine.rpc("tellStatus", vec![json!(gid), json!(["status"])]).await {
        Ok(status) => match status.get("status").and_then(Value::as_str) {
            Some("active" | "waiting" | "paused") => return Err("The original transfer is still running; resume it instead".into()),
            _ => { let _ = state.engine.rpc("removeDownloadResult", vec![json!(gid)]).await; }
        },
        Err(error) if is_missing_gid_error(&error) => {}
        Err(error) => return Err(format!("Cannot check the original transfer: {error}")),
    }
    let mut options = original.options.clone();
    options.start_paused = offline;
    // It takes over the place of the old one below, in whichever queue that is now.
    options.queue.clear();
    if options.directory.is_empty() && !original.output_dir.is_empty() { options.directory = original.output_dir.clone(); }
    if original.is_torrent && original.options.file_name.is_empty() { options.file_name.clear(); }
    // A failed or stopped download carries on from its partial file; a finished one starts over.
    let resume = (original.status != "complete").then(|| original.temp_dir.clone());
    let replacement = enqueue_inner(state, original.source.clone(), options, resume).await?;
    crate::queues::replace_member(state, gid, std::slice::from_ref(&replacement.gid));
    let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
    entries.remove(gid);
    if let Some(entry) = entries.get_mut(&replacement.gid) {
        if offline {
            entry.offline = true;
            entry.options.start_paused = false;
            // Shown until the engine has looked at the partial file.
            entry.completed_length = original.completed_length;
            entry.total_length = original.total_length;
        }
        for path in original.leftovers { if !entry.leftovers.contains(&path) { entry.leftovers.push(path); } }
    }
    let _ = util::save_json(&state.history_path(), &*entries);
    Ok(replacement)
}

#[tauri::command]
pub async fn retry_download(state: State<'_, AppState>, gid: String) -> Result<Download, String> {
    let result = retry(&state, &gid, true).await;
    state.notify_downloads_changed();
    result
}

#[tauri::command]
pub async fn move_queued_download(state: State<'_, AppState>, gid: String, direction: String, position: Option<u32>) -> Result<(), String> {
    let (offset, how) = match direction.as_str() {
        "top" => (0, "POS_SET"),
        "bottom" => (0, "POS_END"),
        "up" => (-1, "POS_CUR"),
        "down" => (1, "POS_CUR"),
        "position" => (position.filter(|value| *value <= 100_000).ok_or("Invalid queue position")? as i64, "POS_SET"),
        _ => return Err("Unknown queue action".into()),
    };
    let live = state.engine.rpc("tellStatus", vec![json!(gid), json!(["status"])]).await?;
    if !matches!(live.get("status").and_then(Value::as_str), Some("waiting" | "paused")) {
        return Err("Only queued downloads can be moved".into());
    }
    state.engine.rpc("changePosition", vec![json!(gid), json!(offset), json!(how)]).await?;
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
    Ok(())
}

#[tauri::command]
pub async fn set_download_speed_limit(state: State<'_, AppState>, gid: String, kib: u64) -> Result<(), String> {
    if kib > 10_485_760 { return Err("Speed limit is too large".into()); }
    let live = state.downloads.lock().map_err(|e| e.to_string())?.get(&gid).map(|item| is_live(&item.status)).ok_or("Unknown download")?;
    if live {
        state.engine.rpc("changeOption", vec![json!(gid), json!({"max-download-limit": format!("{kib}K")})]).await?;
    }
    let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
    if let Some(entry) = entries.get_mut(&gid) { entry.options.speed_limit_kib = kib; }
    util::save_json(&state.history_path(), &*entries)
}

/// "Refresh download address": point an unfinished download at a new link
/// (expired or temporary links) while keeping the downloaded part.
#[tauri::command]
pub async fn change_download_url(state: State<'_, AppState>, gid: String, url: String) -> Result<(), String> {
    let url = url.trim().to_string();
    validate_source(&url)?;
    if !url.contains("://") || url.starts_with("file://") { return Err("Enter a new HTTP, HTTPS or FTP link".into()); }
    let item = state.downloads.lock().map_err(|e| e.to_string())?.get(&gid).cloned().ok_or("Unknown download")?;
    if item.is_torrent { return Err("Torrent downloads do not use a single address".into()); }
    if item.status == "complete" { return Err("This download has already finished".into()); }
    if matches!(item.status.as_str(), "active" | "waiting" | "paused") {
        let status = state.engine.rpc("tellStatus", vec![json!(gid), json!(["status"])]).await?;
        let was_running = matches!(status.get("status").and_then(Value::as_str), Some("active" | "waiting"));
        if was_running { state.engine.rpc("forcePause", vec![json!(gid)]).await?; }
        let uris = state.engine.rpc("getUris", vec![json!(gid)]).await.unwrap_or(json!([]));
        let old: Vec<String> = uris.as_array().into_iter().flatten()
            .filter_map(|entry| entry.get("uri").and_then(Value::as_str)).map(str::to_string).collect();
        let result = state.engine.rpc("changeUri", vec![json!(gid), json!(1), json!(old), json!([url.clone()])]).await;
        if was_running { let _ = state.engine.rpc("unpause", vec![json!(gid)]).await; }
        result?;
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        if let Some(entry) = entries.get_mut(&gid) { entry.source = url; }
        util::save_json(&state.history_path(), &*entries)?;
    } else {
        {
            let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
            if let Some(entry) = entries.get_mut(&gid) { entry.source = url; }
            util::save_json(&state.history_path(), &*entries)?;
        }
        retry(&state, &gid, false).await?;
    }
    state.notify_downloads_changed();
    Ok(())
}

// ---------------------------------------------------------------------------
// Details / properties.

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentFile { pub index: u32, pub path: String, pub length: u64, pub completed_length: u64, pub selected: bool }

pub fn parse_files(value: &Value) -> Result<Vec<TorrentFile>, String> {
    let entries = value.as_array().ok_or("The engine did not return a file list")?;
    entries.iter().map(|entry| {
        let numeric = |field: &str| -> Result<u64, String> {
            entry.get(field).and_then(Value::as_str).ok_or_else(|| format!("Missing {field}"))
                .and_then(|raw| raw.parse::<u64>().map_err(|_| format!("Invalid {field}")))
        };
        let index = u32::try_from(numeric("index")?).map_err(|_| "Invalid file index")?;
        if index == 0 { return Err("Invalid file index".into()); }
        Ok(TorrentFile {
            index,
            path: entry.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
            length: numeric("length")?,
            completed_length: numeric("completedLength")?,
            selected: entry.get("selected").and_then(Value::as_str) == Some("true"),
        })
    }).collect()
}

pub fn validate_file_selection(selected: &[u32], files: &[TorrentFile]) -> Result<String, String> {
    if selected.is_empty() { return Err("Choose at least one file".into()); }
    let mut values = selected.to_vec();
    values.sort_unstable();
    values.dedup();
    if values.len() != selected.len() { return Err("Duplicate file indexes".into()); }
    if values.iter().any(|index| !files.iter().any(|file| file.index == *index)) { return Err("Selected file does not belong to this download".into()); }
    Ok(values.iter().map(ToString::to_string).collect::<Vec<_>>().join(","))
}

fn ensure_known(state: &AppState, gid: &str) -> Result<Download, String> {
    state.downloads.lock().map_err(|e| e.to_string())?.get(gid).cloned().ok_or_else(|| "Unknown download".into())
}

#[tauri::command]
pub async fn get_download_details(state: State<'_, AppState>, gid: String) -> Result<Value, String> {
    let item = ensure_known(&state, &gid)?;
    let status = match state.engine.rpc("tellStatus", vec![json!(gid)]).await {
        Ok(status) => status,
        Err(_) => return Ok(json!({ "live": false, "item": item })),
    };
    let files = status.get("files").map(parse_files).transpose().unwrap_or_default().unwrap_or_default();
    let uris: Vec<String> = status.pointer("/files/0/uris").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|entry| entry.get("uri").and_then(Value::as_str)).map(str::to_string)
        .collect::<BTreeSet<_>>().into_iter().take(32).collect();
    let mut servers = Vec::new();
    let mut peers = Vec::new();
    let mut trackers = Vec::new();
    if status.get("status").and_then(Value::as_str) == Some("active") {
        if status.get("bittorrent").is_some() {
            if let Ok(list) = state.engine.rpc("getPeers", vec![json!(gid)]).await {
                for peer in list.as_array().into_iter().flatten().take(200) {
                    peers.push(json!({
                        "ip": peer.get("ip"), "port": peer.get("port"),
                        "downloadSpeed": number(peer, "downloadSpeed"), "uploadSpeed": number(peer, "uploadSpeed"),
                        "seeder": peer.get("seeder").and_then(Value::as_str) == Some("true"),
                    }));
                }
            }
        } else if let Ok(list) = state.engine.rpc("getServers", vec![json!(gid)]).await {
            for file in list.as_array().into_iter().flatten() {
                for server in file.get("servers").and_then(Value::as_array).into_iter().flatten().take(64) {
                    servers.push(json!({
                        "uri": server.get("uri"), "currentUri": server.get("currentUri"),
                        "downloadSpeed": number(server, "downloadSpeed"),
                    }));
                }
            }
        }
    }
    if let Some(tiers) = status.pointer("/bittorrent/announceList").and_then(Value::as_array) {
        trackers = tiers.iter().filter_map(Value::as_array).flatten().filter_map(Value::as_str).map(str::to_string).take(64).collect();
    }
    Ok(json!({
        "live": true,
        "item": item,
        "bitfield": status.get("bitfield").and_then(Value::as_str).unwrap_or(""),
        "numPieces": number(&status, "numPieces"),
        "pieceLength": number(&status, "pieceLength"),
        "connections": number(&status, "connections"),
        "numSeeders": number(&status, "numSeeders"),
        "infoHash": status.get("infoHash").and_then(Value::as_str).unwrap_or(""),
        "comment": status.pointer("/bittorrent/comment").and_then(Value::as_str).unwrap_or(""),
        "files": files,
        "uris": uris,
        "servers": servers,
        "peers": peers,
        "trackers": trackers,
    }))
}

#[tauri::command]
pub async fn get_torrent_files(state: State<'_, AppState>, gid: String) -> Result<Vec<TorrentFile>, String> {
    ensure_known(&state, &gid)?;
    let status = state.engine.rpc("tellStatus", vec![json!(gid), json!(["bittorrent"])]).await?;
    if status.get("bittorrent").is_none() { return Err("Waiting for torrent metadata. Try again in a moment.".into()); }
    parse_files(&state.engine.rpc("getFiles", vec![json!(gid)]).await?)
}

#[tauri::command]
pub async fn select_torrent_files(state: State<'_, AppState>, gid: String, indexes: Vec<u32>) -> Result<(), String> {
    ensure_known(&state, &gid)?;
    let files = parse_files(&state.engine.rpc("getFiles", vec![json!(gid)]).await?)?;
    let selection = validate_file_selection(&indexes, &files)?;
    state.engine.rpc("changeOption", vec![json!(gid), json!({ "select-file": selection })]).await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Files on disk.

/// The path that best represents a download: the torrent's root folder for
/// multi-file torrents, otherwise the file itself.
pub fn primary_path(item: &Download) -> Option<PathBuf> {
    if item.is_torrent && item.files.len() > 1 && !item.output_dir.is_empty() && !item.name.is_empty() {
        let root = Path::new(&item.output_dir).join(&item.name);
        if root.is_dir() { return Some(root); }
    }
    if !item.path.is_empty() { return Some(PathBuf::from(&item.path)); }
    item.files.first().map(PathBuf::from)
}

/// Where a download's file is, or will be once it is out of its private folder.
fn final_path(item: &Download) -> Option<PathBuf> {
    let path = primary_path(item)?;
    if item.temp_dir.is_empty() { return Some(path); }
    path.strip_prefix(&item.temp_dir).ok().map(|relative| Path::new(&item.output_dir).join(relative))
}

#[tauri::command]
pub async fn open_download(state: State<'_, AppState>, gid: String) -> Result<(), String> {
    let item = ensure_known(&state, &gid)?;
    if item.status != "complete" { return Err("The download is not finished yet".into()); }
    let path = primary_path(&item).ok_or("No file is recorded for this download")?;
    if !path.exists() { return Err(format!("The file was moved or deleted: {}", path.display())); }
    platform::open_path(&path)
}

#[tauri::command]
pub async fn open_download_folder(state: State<'_, AppState>, gid: String) -> Result<(), String> {
    let item = ensure_known(&state, &gid)?;
    if let Some(path) = primary_path(&item).filter(|path| path.exists()) { return platform::reveal_path(&path); }
    let dir = PathBuf::from(&item.output_dir);
    if dir.is_dir() { return platform::open_path(&dir); }
    Err("The download folder no longer exists".into())
}

#[tauri::command]
pub async fn open_path_in_folder(path: String) -> Result<(), String> {
    let path = PathBuf::from(path);
    if path.is_dir() { platform::open_path(&path) } else { platform::reveal_path(&path) }
}

/// Delete the payload of a download: recorded regular files plus aria2
/// control files. Never follows symlinks or removes directories.
pub fn remove_download_files(item: &Download) -> Result<usize, String> {
    let mut paths: Vec<String> = item.files.clone();
    if !item.path.trim().is_empty() && !paths.contains(&item.path) { paths.push(item.path.clone()); }
    let mut control: Vec<String> = paths.iter().map(|path| format!("{path}.aria2")).collect();
    control.extend(torrent_control_file(item));
    paths.extend(control);
    let mut deleted = 0;
    for raw in paths {
        let file = Path::new(&raw);
        let metadata = match fs::symlink_metadata(file) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Could not inspect {}: {error}", file.display())),
        };
        if metadata.file_type().is_file() {
            fs::remove_file(file).map_err(|error| format!("Could not delete {}: {error}", file.display()))?;
            deleted += 1;
        }
    }
    // Remove an emptied multi-file torrent root folder (only if empty).
    if item.is_torrent && item.files.len() > 1 {
        if let Some(root) = primary_path(item).filter(|path| path.is_dir()) { let _ = remove_empty_dirs(&root); }
    }
    Ok(deleted)
}

/// Progress file of a multi-file torrent; it sits next to the torrent's folder.
fn torrent_control_file(item: &Download) -> Option<String> {
    (item.is_torrent && item.files.len() > 1 && !item.output_dir.is_empty() && !item.name.is_empty())
        .then(|| Path::new(&item.output_dir).join(format!("{}.aria2", item.name)).to_string_lossy().into_owned())
}

/// The engine keeps a progress file next to a partial download and deletes it
/// at the end. Without one, the file there is a finished one and not ours to touch.
fn has_partial_data(item: &Download) -> bool {
    item.status != "complete" && item.temp_dir.is_empty() && (
        (!item.path.is_empty() && Path::new(&format!("{}.aria2", item.path)).is_file())
        || torrent_control_file(item).is_some_and(|path| Path::new(&path).is_file()))
}

fn remove_empty_dirs(dir: &Path) -> std::io::Result<bool> {
    let mut empty = true;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && !kind.is_symlink() { if !remove_empty_dirs(&entry.path())? { empty = false; } } else { empty = false; }
    }
    if empty { fs::remove_dir(dir)?; }
    Ok(empty)
}

pub fn forget_entries(entries: &mut BTreeMap<String, Download>, gids: &[String], path: &Path, delete_files: bool) -> Result<usize, String> {
    let mut next = entries.clone();
    let mut removed = 0;
    let mut folders = Vec::new();
    for gid in gids {
        let Some(item) = next.get(gid) else { continue };
        if item.status == "moving" { return Err(format!("\"{}\" is being moved to its folder. Try again in a moment.", item.name)); }
        if matches!(item.status.as_str(), "active" | "waiting" | "paused" | "recovering") {
            return Err(format!("Stop \"{}\" before removing it", item.name));
        }
        // Half a file is of no use once its download is gone from the list.
        if delete_files || has_partial_data(item) { remove_download_files(item)?; }
        if item.status != "complete" { remove_leftovers(item); }
        if let Some(item) = next.remove(gid) { folders.push(item.temp_dir); }
        removed += 1;
    }
    util::save_json(path, &next)?;
    for folder in folders { discard_unshared(&next, &folder); }
    *entries = next;
    Ok(removed)
}

/// Remove downloads from the list, stopping live transfers first. Files are
/// deleted only when asked.
#[tauri::command]
pub async fn remove_downloads(state: State<'_, AppState>, gids: Vec<String>, delete_files: bool) -> Result<usize, String> {
    let live: Vec<String> = {
        let entries = state.downloads.lock().map_err(|e| e.to_string())?;
        gids.iter().filter(|gid| entries.get(*gid).is_some_and(|item| is_live(&item.status))).cloned().collect()
    };
    for gid in &live {
        let _ = state.engine.rpc("forceRemove", vec![json!(gid)]).await;
    }
    if !live.is_empty() {
        // Give aria2 a moment to close file handles before deleting.
        for _ in 0..20 {
            let mut all_stopped = true;
            for gid in &live {
                if let Ok(status) = state.engine.rpc("tellStatus", vec![json!(gid), json!(["status"])]).await {
                    if matches!(status.get("status").and_then(Value::as_str), Some("active" | "waiting" | "paused")) { all_stopped = false; }
                }
            }
            if all_stopped { break; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        for gid in &live { if let Some(item) = entries.get_mut(gid) { item.status = "removed".into(); } }
    }
    for gid in &gids { let _ = state.engine.rpc("removeDownloadResult", vec![json!(gid)]).await; }
    let removed = {
        let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
        forget_entries(&mut entries, &gids, &state.history_path(), delete_files)?
    };
    let _ = state.engine.rpc("saveSession", vec![]).await;
    state.notify_downloads_changed();
    Ok(removed)
}

#[tauri::command]
pub async fn clear_finished_downloads(state: State<'_, AppState>, delete_files: bool) -> Result<usize, String> {
    let mut entries = state.downloads.lock().map_err(|e| e.to_string())?;
    let gids: Vec<String> = entries.values().filter(|item| item.status == "complete").map(|item| item.gid.clone()).collect();
    if gids.is_empty() { return Ok(0); }
    let removed = forget_entries(&mut entries, &gids, &state.history_path(), delete_files)?;
    drop(entries);
    state.notify_downloads_changed();
    Ok(removed)
}

#[tauri::command]
pub async fn compute_file_hash(state: State<'_, AppState>, gid: String, algorithm: String) -> Result<String, String> {
    let item = ensure_known(&state, &gid)?;
    if item.status != "complete" { return Err("Wait until the download finishes".into()); }
    let path = PathBuf::from(if item.path.is_empty() { item.files.first().cloned().unwrap_or_default() } else { item.path.clone() });
    if !path.is_file() { return Err("The downloaded file was not found".into()); }
    tokio::task::spawn_blocking(move || hash_file(&path, &algorithm)).await.map_err(|e| e.to_string())?
}

pub fn hash_file(path: &Path, algorithm: &str) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Read;
    fn run<D: sha2::Digest>(mut hasher: D, path: &Path) -> Result<String, String> {
        let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if read == 0 { break; }
            hasher.update(&buffer[..read]);
        }
        Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
    }
    match algorithm {
        "md5" => run(md5::Md5::new(), path),
        "sha1" => run(sha1::Sha1::new(), path),
        "sha256" => run(sha2::Sha256::new(), path),
        "sha512" => run(sha2::Sha512::new(), path),
        _ => Err("Choose MD5, SHA-1, SHA-256 or SHA-512".into()),
    }
}

#[tauri::command]
pub async fn export_links(state: State<'_, AppState>, path: String, gids: Vec<String>) -> Result<usize, String> {
    let entries = state.downloads.lock().map_err(|e| e.to_string())?;
    let links: Vec<String> = entries.values()
        .filter(|item| gids.is_empty() || gids.contains(&item.gid))
        .filter(|item| item.source.contains("://") || item.source.starts_with("magnet:"))
        .map(|item| item.source.clone()).collect();
    fs::write(&path, links.join("\n") + "\n").map_err(|error| format!("Could not write {path}: {error}"))?;
    Ok(links.len())
}

#[tauri::command]
pub async fn read_link_file(path: String) -> Result<Vec<String>, String> {
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > 8 * 1024 * 1024 { return Err("The file is larger than 8 MB".into()); }
    let text = fs::read_to_string(&path).map_err(|_| "The file is not a UTF-8 text file".to_string())?;
    Ok(text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).take(1000).map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(gid: &str, status: &str) -> Download {
        Download { gid: gid.into(), source: "https://example.org/file".into(), name: gid.into(), status: status.into(), total_length: 10, ..Default::default() }
    }

    #[test]
    fn a_download_remembers_that_it_waits_for_the_internet() {
        let mut entry = Download { offline: true, ..item("a", "paused") };
        // The engine shows the last speed for a while.
        apply_status(&mut entry, &json!({"status": "active", "downloadSpeed": "900"}));
        apply_status(&mut entry, &json!({"status": "paused", "downloadSpeed": "900"}));
        assert!(entry.waits_for_internet());
        apply_status(&mut entry, &json!({"status": "complete"}));
        assert!(!entry.offline);
    }

    #[test]
    fn sources_are_validated() {
        assert!(validate_source("").is_err());
        assert!(validate_source("magnet:?dn=missing").is_err());
        assert!(validate_source("https://example.org/one.zip\ntwo.zip").is_err());
        assert!(validate_source("https://example.org/file.zip").is_ok());
        assert!(validate_source("magnet:?xt=urn:btih:abcdef123").is_ok());
        assert!(validate_source("magnet:?dn=x&xt=urn:btih:abcdef123").is_ok());
        assert!(validate_source("javascript:alert(1)").is_err());
        assert!(validate_source("not-a-url.zip").is_err());
        assert!(validate_source("/tmp/test.TORRENT").is_ok());
        assert!(validate_source("file:///tmp/test.torrent").is_ok());
    }

    #[test]
    fn options_reject_header_injection_and_bad_checksums() {
        let mut options = DownloadOptions::default();
        assert!(validate_options(&options).is_ok());
        options.cookie = "a=b\r\nX-Evil: 1".into();
        assert!(validate_options(&options).is_err());
        options.cookie.clear();
        options.checksum = "sha-256=xyz".into();
        assert!(validate_options(&options).is_err());
        options.checksum = "sha-256=ABCDEF0123".into();
        assert!(validate_options(&options).is_ok());
        options.file_name = "../escape.zip".into();
        assert!(validate_options(&options).is_err());
        options.file_name = "report final.pdf".into();
        assert!(validate_options(&options).is_ok());
        options.headers = vec!["NoColon".into()];
        assert!(validate_options(&options).is_err());
    }

    #[test]
    fn connection_limits_are_recognised() {
        let mut item = Download { error: Some("The response status is not successful. status=429".into()), ..Default::default() };
        assert!(refused_for_connections(&item));
        item.error = Some("404 Not Found".into());
        assert!(!refused_for_connections(&item));
        item.error = Some("Failed to receive data, cause: Unspecified error".into());
        assert!(refused_for_connections(&item));
        item.error = Some("status=503".into());
        item.is_torrent = true;
        assert!(!refused_for_connections(&item));
    }

    #[test]
    fn aria2_options_include_auth_headers_and_limits() {
        let mut settings = Settings::defaults(Path::new("/tmp/dl"));
        settings.site_logins.push(crate::settings::SiteLogin { host: "secure.test".into(), username: "me".into(), password: "pw".into() });
        let options = DownloadOptions { cookie: "sid=1".into(), referer: "https://ref.test/".into(), speed_limit_kib: 300, start_paused: true, file_name: "x.zip".into(), ..Default::default() };
        let value = aria2_options(&settings, "https://files.secure.test/a.zip", &options, Path::new("/tmp/dl"), false, false);
        assert_eq!(value["http-user"], "me");
        assert_eq!(value["header"][0], "Cookie: sid=1");
        assert_eq!(value["max-download-limit"], "300K");
        assert_eq!(value["pause"], "true");
        assert_eq!(value["out"], "x.zip");
        // A new download never continues an unrelated file with the same name.
        assert_eq!(value["continue"], "false");
        assert_eq!(value["auto-file-renaming"], "true");
        let replace = DownloadOptions { duplicate: "overwrite".into(), ..Default::default() };
        let replaced = aria2_options(&settings, "https://files.secure.test/a.zip", &replace, Path::new("/tmp/dl"), false, false);
        assert_eq!(replaced["allow-overwrite"], "true");
        assert_eq!(value["max-connection-per-server"], "8");
        let ftp = aria2_options(&settings, "ftp://secure.test/a.zip", &DownloadOptions::default(), Path::new("/tmp"), false, true);
        assert_eq!(ftp["ftp-user"], "me");
        assert_eq!(ftp["continue"], "true");
    }

    #[test]
    fn content_disposition_names_are_parsed_safely() {
        assert_eq!(content_disposition_name("attachment; filename=\"report.pdf\"").as_deref(), Some("report.pdf"));
        assert_eq!(content_disposition_name("attachment; filename*=UTF-8''na%C3%AFve%20file.txt").as_deref(), Some("naïve file.txt"));
        assert_eq!(content_disposition_name("attachment; filename=\"../../etc/passwd\"").as_deref(), Some("_.._etc_passwd"));
        assert_eq!(content_disposition_name("inline"), None);
    }

    #[test]
    fn status_application_tracks_names_files_and_errors() {
        let mut download = item("a", "waiting");
        apply_status(&mut download, &json!({
            "status": "active", "completedLength": "5", "totalLength": "10", "downloadSpeed": "100", "connections": "4",
            "files": [{"path": "/tmp/real-name.zip", "selected": "true"}], "dir": "/tmp"
        }));
        assert_eq!(download.name, "real-name.zip");
        assert_eq!(download.connections, 4);
        assert_eq!(download.download_speed, 100);
        apply_status(&mut download, &json!({"status": "error", "errorMessage": "404 Not Found"}));
        assert_eq!(download.error.as_deref(), Some("404 Not Found"));
        assert_eq!(download.download_speed, 0);
        let mut torrent = item("t", "waiting");
        apply_status(&mut torrent, &json!({
            "status": "active", "bittorrent": {"info": {"name": "Distro ISO"}},
            "files": [{"path": "/d/one", "selected": "true"}, {"path": "/d/not-selected", "selected": "false"}]
        }));
        assert!(torrent.is_torrent);
        assert_eq!(torrent.name, "Distro ISO");
        assert_eq!(torrent.files, vec!["/d/one"]);
    }

    #[test]
    fn controls_reject_stale_states() {
        assert_eq!(control_method("pause", "active").unwrap(), "forcePause");
        assert_eq!(control_method("resume", "paused").unwrap(), "unpause");
        assert_eq!(control_method("cancel", "waiting").unwrap(), "forceRemove");
        assert!(control_method("resume", "active").is_err());
        assert!(control_method("cancel", "complete").is_err());
        assert!(control_method("dance", "active").is_err());
    }

    #[test]
    fn file_selection_is_validated() {
        let files = parse_files(&json!([
            {"index": "1", "path": "/tmp/one", "length": "100", "completedLength": "25", "selected": "true"},
            {"index": "2", "path": "/tmp/two", "length": "200", "completedLength": "0", "selected": "false"}
        ])).unwrap();
        assert_eq!(validate_file_selection(&[2, 1], &files).unwrap(), "1,2");
        assert!(validate_file_selection(&[], &files).is_err());
        assert!(validate_file_selection(&[3], &files).is_err());
        assert!(validate_file_selection(&[1, 1], &files).is_err());
    }

    #[test]
    fn history_removal_is_atomic_and_refuses_live_rows() {
        let folder = std::env::temp_dir().join(format!("namao-forget-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("downloads.json");
        let mut entries = BTreeMap::from([("done".to_string(), item("done", "complete")), ("live".to_string(), item("live", "active"))]);
        util::save_json(&path, &entries).unwrap();
        assert!(forget_entries(&mut entries, &["done".into()], &folder.join("missing").join("x.json"), false).is_err());
        assert!(entries.contains_key("done"));
        assert!(forget_entries(&mut entries, &["live".into()], &path, false).is_err());
        assert_eq!(forget_entries(&mut entries, &["done".into()], &path, false).unwrap(), 1);
        assert!(!entries.contains_key("done"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn staged_downloads_show_their_destination_and_finish_there() {
        let mut download = Download { temp_dir: "/tmp/t/namao-1".into(), output_dir: "/home/me/Downloads".into(), ..item("a", "active") };
        apply_status(&mut download, &json!({"status": "active", "dir": "/tmp/t/namao-1", "files": [{"path": "/tmp/t/namao-1/a.zip", "selected": "true"}]}));
        assert_eq!(download.output_dir, "/home/me/Downloads");
        assert_eq!(final_path(&download), Some(PathBuf::from("/home/me/Downloads/a.zip")));
        assert_eq!(apply_move(&mut download, Err("No space for eof.zip 503".into())), None);
        assert!(download.move_failed && !refused_for_connections(&download));
        download.move_failed = false;
        assert_eq!(apply_move(&mut download, Ok(vec!["/home/me/Downloads/a.1.zip".into()])).as_deref(), Some("/tmp/t/namao-1"));
        assert_eq!((download.status.as_str(), download.name.as_str(), download.temp_dir.as_str()), ("complete", "a.1.zip", ""));
    }

    #[test]
    fn unfinished_downloads_leave_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("namao-partial-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let text = |name: &str| folder.join(name).to_string_lossy().into_owned();
        for name in ["part.zip", "part.zip.aria2", "mine.zip", "abc.torrent"] { fs::write(folder.join(name), "x").unwrap(); }
        let partial = Download { path: text("part.zip"), files: vec![text("part.zip")], leftovers: vec![text("abc.torrent")], ..item("p", "removed") };
        // Failed before it wrote anything, and a finished file has the same name.
        let failed = Download { path: text("mine.zip"), files: vec![text("mine.zip")], ..item("f", "error") };
        let mut entries = BTreeMap::from([("p".to_string(), partial), ("f".to_string(), failed)]);
        forget_entries(&mut entries, &["p".into(), "f".into()], &folder.join("list.json"), false).unwrap();
        assert!(!folder.join("part.zip").exists() && !folder.join("part.zip.aria2").exists() && !folder.join("abc.torrent").exists());
        assert!(folder.join("mine.zip").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn deleting_files_skips_directories_and_symlinks() {
        let folder = std::env::temp_dir().join(format!("namao-delete-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(folder.join("nested")).unwrap();
        let first = folder.join("first.mkv");
        let second = folder.join("second.srt");
        fs::write(&first, b"video").unwrap();
        fs::write(&second, b"subs").unwrap();
        fs::write(format!("{}.aria2", second.display()), b"ctl").unwrap();
        fs::write(folder.join("nested").join("keep.txt"), b"keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&first, folder.join("link")).unwrap();
        let download = Download {
            gid: "t".into(), is_torrent: true, status: "complete".into(),
            path: first.to_string_lossy().into_owned(),
            files: vec![first.to_string_lossy().into_owned(), second.to_string_lossy().into_owned(), folder.join("nested").to_string_lossy().into_owned()],
            ..Default::default()
        };
        assert_eq!(remove_download_files(&download).unwrap(), 3);
        assert!(!first.exists() && !second.exists());
        assert!(folder.join("nested").join("keep.txt").exists());
        #[cfg(unix)]
        assert!(fs::symlink_metadata(folder.join("link")).unwrap().file_type().is_symlink());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn hashes_match_known_values() {
        let file = std::env::temp_dir().join(format!("namao-hash-{}", uuid::Uuid::new_v4()));
        fs::write(&file, b"abc").unwrap();
        assert_eq!(hash_file(&file, "md5").unwrap(), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hash_file(&file, "sha1").unwrap(), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hash_file(&file, "sha256").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(hash_file(&file, "crc").is_err());
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn legacy_history_entries_still_load() {
        let raw = r#"{"gid":"abc","source":"https://x/a.zip","name":"a.zip","status":"complete","completedLength":3,
            "totalLength":3,"downloadSpeed":0,"uploadSpeed":0,"path":"/tmp/a.zip","error":null}"#;
        let parsed: Download = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.gid, "abc");
        assert!(parsed.output_dir.is_empty());
        assert_eq!(parsed.added_at, 0);
    }
}
