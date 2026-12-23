//! Video and audio downloads through yt-dlp (optional, user-installable helper).

use crate::{platform, state::AppState, util::{self, clean_text, hidden_command, unix_now}};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{atomic::{AtomicBool, AtomicU8, Ordering}, Arc, Mutex},
    time::Duration,
};
use tauri::State;

pub const MEDIA_FILE: &str = "media_jobs.json";
const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaJob {
    pub id: String,
    pub source: String,
    pub title: String,
    pub status: String,
    pub format: String,
    pub playlist: bool,
    pub playlist_items: Vec<u32>,
    pub error: Option<String>,
    pub progress: Option<f32>,
    pub speed: String,
    pub eta: String,
    pub current_item: String,
    pub playlist_index: Option<u32>,
    pub overall_progress: Option<f32>,
    pub output_dir: String,
    pub files: Vec<String>,
    pub subtitles: bool,
    pub cookies_browser: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub added_at: u64,
    pub completed_at: u64,
}

pub struct MediaState {
    pub jobs: Mutex<BTreeMap<String, MediaJob>>,
    controls: Mutex<BTreeMap<String, Arc<AtomicU8>>>,
    pub dirty: AtomicBool,
    pub finished: Mutex<Vec<MediaJob>>,
    path: PathBuf,
}

impl MediaState {
    pub fn load(data_dir: &Path) -> Result<Self, String> {
        let path = data_dir.join(MEDIA_FILE);
        let mut jobs: BTreeMap<String, MediaJob> = util::load_json(&path)?.unwrap_or_default();
        for job in jobs.values_mut() {
            if job.source.is_empty() { job.source = job.title.clone(); }
            if job.status == "downloading" || job.status == "queued" {
                job.status = "interrupted".into();
                job.error = Some("Namao was closed during this download. Resume to continue from the partial file.".into());
            }
            job.speed.clear();
            job.eta.clear();
        }
        Ok(Self { jobs: Mutex::new(jobs), controls: Mutex::new(BTreeMap::new()), dirty: AtomicBool::new(false), finished: Mutex::new(Vec::new()), path })
    }

    pub fn save(&self) {
        if let Ok(jobs) = self.jobs.lock() {
            if let Err(error) = util::save_json(&self.path, &*jobs) { eprintln!("Unable to save media history: {error}"); }
        }
    }

    /// Stop every running helper (application exit).
    pub fn stop_all(&self) {
        if let Ok(controls) = self.controls.lock() {
            for control in controls.values() { control.store(PAUSE, Ordering::Release); }
        }
        for _ in 0..20 {
            if self.controls.lock().map(|controls| controls.is_empty()).unwrap_or(true) { break; }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.save();
    }

    fn update(&self, id: &str, apply: impl FnOnce(&mut MediaJob)) {
        if let Ok(mut jobs) = self.jobs.lock() {
            if let Some(job) = jobs.get_mut(id) { apply(job); }
        }
        self.dirty.store(true, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------
// Helper discovery and installation.

/// Folder that holds the unpacked yt-dlp build. The single-file build unpacks
/// itself on every run (about 6 seconds on macOS); this one starts at once.
const BUNDLE_DIR: &str = "yt-dlp-bundle";

fn bundled_yt_dlp(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir.join(BUNDLE_DIR)).ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .find(|path| path.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("yt-dlp") && (cfg!(not(windows)) || name.ends_with(".exe"))))
}

/// The single-file build an older Namao installed, if it is still the only one.
fn legacy_yt_dlp(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(util::executable_name("yt-dlp"));
    (path.is_file() && bundled_yt_dlp(dir).is_none()).then_some(path)
}

fn yt_dlp_path() -> Option<PathBuf> {
    if let Some(dir) = util::tool_dir() {
        if let Some(path) = bundled_yt_dlp(dir) { return Some(path); }
        let managed = dir.join(util::executable_name("yt-dlp"));
        if managed.is_file() { return Some(managed); }
    }
    util::find_executable("yt-dlp")
}

fn yt_dlp() -> Result<std::process::Command, String> {
    yt_dlp_path().map(hidden_command).ok_or_else(|| "yt-dlp is not installed yet. Open Video downloader and click \"Install yt-dlp\".".into())
}

fn first_line(mut command: std::process::Command) -> Option<String> {
    let output = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).output().ok()?;
    if !output.status.success() { return None; }
    String::from_utf8_lossy(&output.stdout).lines().next().map(|line| clean_text(line, 120))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaTools {
    pub yt_dlp: Option<String>,
    pub ffmpeg: Option<String>,
    pub managed: bool,
    pub ffmpeg_hint: String,
}

fn ffmpeg_hint() -> String {
    if cfg!(target_os = "macos") { "Install FFmpeg with Homebrew: brew install ffmpeg".into() }
    else if cfg!(windows) { "Install FFmpeg with: winget install Gyan.FFmpeg".into() }
    else { "Install FFmpeg with your package manager, for example: sudo apt install ffmpeg".into() }
}

#[tauri::command]
pub async fn media_tools_status() -> Result<MediaTools, String> {
    tokio::task::spawn_blocking(|| {
        let path = yt_dlp_path();
        let managed = path.as_ref().zip(util::tool_dir()).is_some_and(|(path, dir)| path.starts_with(dir));
        MediaTools {
            yt_dlp: path.and_then(|_| yt_dlp_version()),
            ffmpeg: util::find_executable("ffmpeg").and_then(|path| { let mut command = hidden_command(path); command.arg("-version"); first_line(command) }),
            managed,
            ffmpeg_hint: ffmpeg_hint(),
        }
    }).await.map_err(|error| error.to_string())
}

fn release_asset() -> Result<&'static str, String> {
    if cfg!(target_os = "macos") { return Ok("yt-dlp_macos.zip"); }
    if cfg!(all(windows, target_arch = "aarch64")) { return Ok("yt-dlp_win_arm64.zip"); }
    if cfg!(windows) { return Ok("yt-dlp_win.zip"); }
    if cfg!(all(target_os = "linux", target_arch = "aarch64")) { return Ok("yt-dlp_linux_aarch64.zip"); }
    if cfg!(target_os = "linux") { return Ok("yt-dlp_linux.zip"); }
    Err("Automatic yt-dlp installation is not available on this system".into())
}

/// Unpack a zip into `target`, refusing entries that would land outside it.
fn extract_zip(bytes: &[u8], target: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|error| format!("The yt-dlp archive is damaged: {error}"))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(relative) = entry.enclosed_name() else { continue };
        let path = target.join(relative);
        if entry.is_dir() { std::fs::create_dir_all(&path).map_err(|e| e.to_string())?; continue; }
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
        if let Some(mode) = entry.unix_mode() { util::restrict_permissions(&path, mode & 0o755); }
    }
    Ok(())
}

/// Replace the single-file yt-dlp an older Namao installed with the fast
/// folder build. Runs once, quietly, in the background.
pub async fn upgrade_legacy_yt_dlp(state: &AppState) {
    let Some(dir) = util::tool_dir() else { return };
    if legacy_yt_dlp(dir).is_none() { return; }
    if let Err(error) = install_yt_dlp(state).await { eprintln!("yt-dlp upgrade skipped: {error}"); }
}

/// Download the official standalone yt-dlp build into Namao's tool folder,
/// verifying it against the release's published SHA-256 list.
#[tauri::command]
pub async fn install_media_tools(state: State<'_, AppState>) -> Result<String, String> {
    install_yt_dlp(&state).await
}

async fn install_yt_dlp(state: &AppState) -> Result<String, String> {
    use sha2::Digest;
    let asset = release_asset()?;
    let dir = util::tool_dir().cloned().ok_or("Tool folder is not available")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let settings = state.settings_snapshot()?;
    let client = crate::downloads::http_client(&settings, Duration::from_secs(300))?;
    let base = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";
    let sums = client.get(format!("{base}/SHA2-256SUMS")).send().await
        .and_then(|response| response.error_for_status()).map_err(|error| format!("Could not reach GitHub: {error}"))?
        .text().await.map_err(|error| error.to_string())?;
    let expected = sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == asset).then(|| hash.trim().to_ascii_lowercase())
    }).ok_or("The yt-dlp release does not list a checksum for this system")?;
    let mut response = client.get(format!("{base}/{asset}")).send().await
        .and_then(|response| response.error_for_status()).map_err(|error| format!("Download failed: {error}"))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if bytes.len() + chunk.len() > 400 * 1024 * 1024 { return Err("Unexpectedly large yt-dlp download".into()); }
        bytes.extend_from_slice(&chunk);
    }
    let actual: String = sha2::Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if actual != expected { return Err("The downloaded yt-dlp failed checksum verification and was discarded".into()); }
    let version = tokio::task::spawn_blocking(move || -> Result<Option<String>, String> {
        let staging = dir.join(format!("{BUNDLE_DIR}.new"));
        let _ = std::fs::remove_dir_all(&staging);
        extract_zip(&bytes, &staging)?;
        let final_dir = dir.join(BUNDLE_DIR);
        let _ = std::fs::remove_dir_all(&final_dir);
        std::fs::rename(&staging, &final_dir).map_err(|e| e.to_string())?;
        // The old single-file build is no longer needed.
        let _ = std::fs::remove_file(dir.join(util::executable_name("yt-dlp")));
        forget_yt_dlp_version();
        Ok(yt_dlp_version())
    }).await.map_err(|e| e.to_string())??.unwrap_or_else(|| "unknown".into());
    Ok(format!("yt-dlp {version} is installed and ready."))
}

// ---------------------------------------------------------------------------
// Inspection.

pub fn media_http_url(source: &str) -> Result<(), String> {
    if source.len() > 4096 || source.chars().any(|ch| ch.is_control()) { return Err("Invalid media link".into()); }
    let parsed = url::Url::parse(source).map_err(|_| "Enter a valid video page link")?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() { return Err("Only HTTP and HTTPS video links are supported".into()); }
    if !parsed.username().is_empty() || parsed.password().is_some() { return Err("Links with embedded passwords are not accepted".into()); }
    Ok(())
}

fn js_runtime_args(version: Option<&str>) -> Vec<String> {
    // --js-runtimes exists since yt-dlp 2025.11; older builds reject it.
    if !version.is_some_and(|v| v >= "2025.11") { return Vec::new(); }
    for runtime in ["deno", "node", "bun"] {
        if let Some(path) = util::find_executable(runtime) {
            return vec!["--js-runtimes".into(), format!("{runtime}:{}", path.display())];
        }
    }
    Vec::new()
}

/// yt-dlp's version, asked once per installed file rather than on every download.
type VersionCache = Option<(PathBuf, Option<std::time::SystemTime>, Option<String>)>;
static YT_DLP_VERSION: std::sync::Mutex<VersionCache> = std::sync::Mutex::new(None);

fn yt_dlp_version() -> Option<String> {
    let path = yt_dlp_path()?;
    let modified = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok();
    if let Ok(cache) = YT_DLP_VERSION.lock() {
        if let Some((cached_path, cached_time, version)) = cache.as_ref() {
            if *cached_path == path && *cached_time == modified { return version.clone(); }
        }
    }
    let mut command = hidden_command(&path);
    command.arg("--version");
    let version = first_line(command);
    if let Ok(mut cache) = YT_DLP_VERSION.lock() { *cache = Some((path, modified, version.clone())); }
    version
}

fn forget_yt_dlp_version() {
    if let Ok(mut cache) = YT_DLP_VERSION.lock() { *cache = None; }
}

fn base_args(settings: &crate::settings::Settings) -> Vec<String> {
    let mut args: Vec<String> = vec!["--ignore-config".into(), "--no-warnings".into()];
    args.extend(js_runtime_args(yt_dlp_version().as_deref()));
    if settings.proxy.mode == "manual" && !settings.proxy.url.trim().is_empty() {
        let mut proxy = settings.proxy.url.trim().to_string();
        if !settings.proxy.username.is_empty() {
            if let Ok(mut parsed) = url::Url::parse(&proxy) {
                let _ = parsed.set_username(&settings.proxy.username);
                let _ = parsed.set_password(Some(&settings.proxy.password));
                proxy = parsed.to_string();
            }
        }
        args.extend(["--proxy".into(), proxy]);
    }
    // yt-dlp picks the right identity for each site; overriding it breaks YouTube.
    if !settings.user_agent.trim().is_empty() { args.extend(["--user-agent".into(), settings.user_agent.trim().to_string()]); }
    args
}

fn inspect_error(stderr: &[u8], source: &str, fallback: &str) -> String {
    let tail = if stderr.len() > 12_000 { &stderr[stderr.len() - 12_000..] } else { stderr };
    let lines: Vec<String> = String::from_utf8_lossy(tail).lines().rev().take(12).map(|line| clean_text(line, 350)).collect();
    let summary = error_summary(&lines.into_iter().rev().collect::<Vec<_>>(), source);
    if summary.is_empty() { fallback.to_string() } else { format!("{fallback}: {summary}") }
}

/// Keep a few diagnostic lines and redact the source URL (it may carry tokens).
pub fn error_summary(lines: &[String], source: &str) -> String {
    let mut picked: Vec<String> = lines.iter().filter(|line| line.contains("ERROR:")).cloned().collect();
    if picked.is_empty() { picked = lines.iter().rev().take(2).rev().cloned().collect(); }
    let picked: Vec<String> = picked.into_iter().rev().take(3).rev().collect();
    let mut summary: String = clean_text(&picked.join(" | ").replace(source, "[link]"), 900);
    let lower = summary.to_ascii_lowercase();
    if lower.contains("http error 403") || lower.contains("sign in to confirm") || lower.contains("not a bot") {
        summary.push_str(" | Tip: update yt-dlp (Video downloader → Update), or choose \"Use browser cookies\" and try again.");
    }
    summary
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaFormat { pub id: String, pub extension: String, pub resolution: String, pub note: String, pub filesize: Option<u64>, pub vcodec: String, pub acodec: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaPreview { pub title: String, pub duration_seconds: Option<f64>, pub uploader: String, pub thumbnail: String, pub webpage_url: String, pub formats: Vec<MediaFormat>, pub is_playlist: bool }

pub fn media_formats(info: &Value) -> Vec<MediaFormat> {
    let Some(formats) = info.get("formats").and_then(Value::as_array) else { return vec![] };
    let mut list: Vec<MediaFormat> = formats.iter().filter_map(|entry| {
        let id = entry.get("format_id")?.as_str()?;
        if !safe_format_id(id) { return None; }
        let text = |field: &str| clean_text(entry.get(field).and_then(Value::as_str).unwrap_or(""), 70);
        let resolution = text("resolution");
        let resolution = if resolution.is_empty() { entry.get("height").and_then(Value::as_u64).map(|h| format!("{h}p")).unwrap_or_else(|| "audio".into()) } else { resolution };
        Some(MediaFormat {
            id: id.to_string(), extension: text("ext"), resolution, note: text("format_note"),
            filesize: entry.get("filesize").or_else(|| entry.get("filesize_approx")).and_then(Value::as_u64),
            vcodec: text("vcodec"), acodec: text("acodec"),
        })
    }).collect();
    list.reverse(); // yt-dlp lists worst → best.
    list.truncate(80);
    list
}

fn safe_format_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[tauri::command]
pub async fn preview_media(state: State<'_, AppState>, source: String) -> Result<MediaPreview, String> {
    media_http_url(&source)?;
    let settings = state.settings_snapshot()?;
    tokio::task::spawn_blocking(move || {
        let output = yt_dlp()?.args(base_args(&settings))
            .args(["--no-playlist", "--skip-download", "--dump-single-json"])
            .arg("--").arg(&source).stdin(Stdio::null()).output()
            .map_err(|error| format!("Could not run yt-dlp: {error}"))?;
        if !output.status.success() { return Err(inspect_error(&output.stderr, &source, "Could not read this video")); }
        if output.stdout.len() > 8_000_000 { return Err("Video information is too large".into()); }
        let info: Value = serde_json::from_slice(&output.stdout).map_err(|_| "yt-dlp returned unreadable data")?;
        Ok(MediaPreview {
            title: clean_text(info.get("title").and_then(Value::as_str).unwrap_or("Untitled"), 250),
            duration_seconds: info.get("duration").and_then(Value::as_f64),
            uploader: clean_text(info.get("uploader").and_then(Value::as_str).unwrap_or(""), 200),
            thumbnail: info.get("thumbnail").and_then(Value::as_str).filter(|url| url.starts_with("https://")).map(|url| clean_text(url, 2048)).unwrap_or_default(),
            webpage_url: clean_text(info.get("webpage_url").and_then(Value::as_str).unwrap_or(""), 4096),
            formats: media_formats(&info),
            is_playlist: info.get("_type").and_then(Value::as_str) == Some("playlist"),
        })
    }).await.map_err(|error| error.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry { pub index: u32, pub title: String, pub duration_seconds: Option<f64> }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistPreview { pub title: String, pub entries: Vec<PlaylistEntry> }

pub const PLAYLIST_LIMIT: u32 = 200;

pub fn playlist_entries(info: &Value) -> Vec<PlaylistEntry> {
    info.get("entries").and_then(Value::as_array).into_iter().flatten().take(PLAYLIST_LIMIT as usize).enumerate()
        .filter(|(_, entry)| !entry.is_null())
        .map(|(offset, entry)| PlaylistEntry {
            index: offset as u32 + 1,
            title: clean_text(entry.get("title").and_then(Value::as_str).unwrap_or("Untitled video"), 180),
            duration_seconds: entry.get("duration").and_then(Value::as_f64),
        }).collect()
}

#[tauri::command]
pub async fn inspect_playlist(state: State<'_, AppState>, source: String) -> Result<PlaylistPreview, String> {
    media_http_url(&source)?;
    let settings = state.settings_snapshot()?;
    tokio::task::spawn_blocking(move || {
        let output = yt_dlp()?.args(base_args(&settings))
            .args(["--flat-playlist", "--playlist-end", &PLAYLIST_LIMIT.to_string(), "--dump-single-json"])
            .arg("--").arg(&source).stdin(Stdio::null()).output()
            .map_err(|error| format!("Could not run yt-dlp: {error}"))?;
        if !output.status.success() { return Err(inspect_error(&output.stderr, &source, "Could not read this playlist")); }
        let info: Value = serde_json::from_slice(&output.stdout).map_err(|_| "yt-dlp returned unreadable playlist data")?;
        Ok(PlaylistPreview { title: clean_text(info.get("title").and_then(Value::as_str).unwrap_or("Playlist"), 180), entries: playlist_entries(&info) })
    }).await.map_err(|error| error.to_string())?
}

// ---------------------------------------------------------------------------
// Downloading.

/// Format choices. With FFmpeg, prefer H.264 video and AAC audio so the merged
/// file is an .mp4 that every player opens (QuickTime cannot open .mkv), then
/// fall back to the best available at the chosen resolution.
pub fn format_args(format: &str, ffmpeg: bool) -> Result<Vec<String>, String> {
    let owned = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
    let merged = |selector: String, limit: Option<u32>| -> Vec<String> {
        let sort = match limit {
            Some(h) => format!("res:{h},vcodec:h264,acodec:aac,ext:mp4:m4a"),
            None => "res,vcodec:h264,acodec:aac,ext:mp4:m4a".into(),
        };
        vec!["-f".into(), selector, "-S".into(), sort, "--merge-output-format".into(), "mp4".into()]
    };
    let height = |h: u32| -> Vec<String> {
        if ffmpeg { merged(format!("bv*[height<={h}]+ba/b[height<={h}]/b"), Some(h)) }
        else { vec!["-f".into(), format!("b[height<={h}][ext=mp4]/b[height<={h}]/b")] }
    };
    Ok(match format {
        "best" => if ffmpeg { merged("bv*+ba/b".into(), None) } else { owned(&["-f", "b[ext=mp4]/b"]) },
        "mp4" => if ffmpeg { merged("bv*+ba/b".into(), Some(1080)) } else { owned(&["-f", "b[ext=mp4]/b"]) },
        "2160p" => height(2160), "1440p" => height(1440), "1080p" => height(1080), "720p" => height(720), "480p" => height(480), "360p" => height(360),
        "mp3" | "audio" => if ffmpeg { owned(&["-f", "ba/b", "-x", "--audio-format", "mp3", "--audio-quality", "0"]) } else { owned(&["-f", "ba[ext=m4a]/ba/b"]) },
        "m4a" => if ffmpeg { owned(&["-f", "ba[ext=m4a]/ba/b", "-x", "--audio-format", "m4a"]) } else { owned(&["-f", "ba[ext=m4a]/ba/b"]) },
        other => match (other.strip_prefix("id:"), other.strip_prefix("idv:")) {
            (Some(id), _) if safe_format_id(id) => vec!["-f".into(), id.to_string()],
            // A video-only format: add the best audio so the file has sound.
            (_, Some(id)) if safe_format_id(id) => {
                if ffmpeg { vec!["-f".into(), format!("{id}+ba[ext=m4a]/{id}+ba/{id}"), "--merge-output-format".into(), "mp4".into()] }
                else { vec!["-f".into(), id.to_string()] }
            }
            _ => return Err("Choose a quality preset or an inspected format".into()),
        },
    })
}

pub fn validate_playlist_items(items: &[u32], playlist: bool) -> Result<(), String> {
    if !playlist && !items.is_empty() { return Err("Playlist items need playlist mode".into()); }
    if items.len() > PLAYLIST_LIMIT as usize || items.iter().any(|index| !(1..=PLAYLIST_LIMIT).contains(index)) {
        return Err(format!("Playlist item numbers must be 1–{PLAYLIST_LIMIT}"));
    }
    let unique: std::collections::BTreeSet<u32> = items.iter().copied().collect();
    if unique.len() != items.len() { return Err("Duplicate playlist items".into()); }
    Ok(())
}

const BROWSERS: [&str; 8] = ["", "chrome", "firefox", "edge", "safari", "brave", "chromium", "opera"];

pub fn playlist_overall_progress(selected: &[u32], index: Option<u32>, percent: f32) -> Option<f32> {
    let index = index?;
    if selected.is_empty() || !percent.is_finite() || !(0.0..=100.0).contains(&percent) { return None; }
    let position = selected.iter().position(|item| *item == index)?;
    Some(((position as f32 + percent / 100.0) / selected.len() as f32 * 100.0).min(100.0))
}

pub struct Progress { pub percent: f32, pub speed: String, pub eta: String, pub item: String, pub index: Option<u32>, pub downloaded: u64, pub total: u64, pub stream: String }

/// Adds up the parts yt-dlp downloads one after another (video, then audio)
/// so the size and percentage describe the whole file, not the current part.
#[derive(Default)]
pub struct StreamTotals { item: String, stream: String, done_before: u64, stream_total: u64, expected: BTreeMap<String, u64> }

impl StreamTotals {
    pub fn expect(&mut self, item: &str, size: u64) { if size > 0 { self.expected.insert(item.to_string(), size); } }

    /// Returns (downloaded, total, percent) for the whole item.
    pub fn add(&mut self, progress: &Progress) -> (u64, u64, f32) {
        if progress.item != self.item { *self = Self { item: progress.item.clone(), expected: std::mem::take(&mut self.expected), ..Default::default() }; }
        if !self.stream.is_empty() && progress.stream != self.stream { self.done_before += self.stream_total; }
        self.stream = progress.stream.clone();
        self.stream_total = progress.total.max(progress.downloaded);
        let downloaded = self.done_before + progress.downloaded;
        let expected = self.expected.get(&self.item).copied().unwrap_or(0);
        let total = expected.max(self.done_before + self.stream_total);
        let percent = if total > 0 { (downloaded as f64 / total as f64 * 100.0).min(100.0) as f32 } else { progress.percent };
        (downloaded, total, percent)
    }
}

pub fn parse_progress(line: &str) -> Option<Progress> {
    let raw = line.trim().strip_prefix("DH_PROGRESS:")?;
    let mut parts = raw.split('|');
    let percent = parts.next()?.trim().trim_end_matches('%').trim().parse::<f32>().ok()?;
    if !percent.is_finite() || !(0.0..=100.0).contains(&percent) { return None; }
    let speed = clean_text(parts.next()?.trim(), 40);
    let eta = clean_text(parts.next()?.trim(), 40);
    let item = parts.next().unwrap_or("").trim();
    let item = if item.len() <= 80 && item.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')) { item.to_string() } else { String::new() };
    let index = parts.next().and_then(|value| value.trim().parse::<u32>().ok()).filter(|index| (1..=PLAYLIST_LIMIT).contains(index));
    let downloaded = parts.next().and_then(|value| value.trim().parse::<f64>().ok()).unwrap_or(0.0) as u64;
    let total = parts.next().and_then(|value| value.trim().parse::<f64>().ok()).unwrap_or(0.0) as u64;
    let stream = parts.next().unwrap_or("").trim();
    let stream = if stream.len() <= 40 && stream.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')) { stream.to_string() } else { String::new() };
    let clean = |value: String| if value == "NA" || value == "Unknown" { String::new() } else { value };
    Some(Progress { percent, speed: clean(speed), eta: clean(eta), item, index, downloaded, total, stream })
}

fn media_output_dir(settings: &crate::settings::Settings, format: &str, override_dir: Option<String>) -> PathBuf {
    if let Some(dir) = override_dir.filter(|dir| !dir.trim().is_empty()) { return PathBuf::from(dir.trim()); }
    let category = if matches!(format, "mp3" | "m4a" | "audio") { "Music" } else { "Videos" };
    settings.category_dir(Some(category))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaRequest {
    pub source: String,
    pub title: String,
    pub format: String,
    pub playlist: bool,
    pub playlist_items: Vec<u32>,
    pub download_dir: Option<String>,
    pub subtitles: bool,
    pub cookies_browser: String,
}

#[tauri::command]
pub async fn start_media_download(state: State<'_, AppState>, request: MediaRequest) -> Result<MediaJob, String> {
    media_http_url(&request.source)?;
    validate_playlist_items(&request.playlist_items, request.playlist)?;
    if request.playlist && request.format.starts_with("id:") { return Err("Exact formats apply to a single video. Choose a quality preset for playlists.".into()); }
    if !BROWSERS.contains(&request.cookies_browser.as_str()) { return Err("Unsupported browser for cookies".into()); }
    format_args(&request.format, true)?;
    let settings = state.settings_snapshot()?;
    let output_dir = media_output_dir(&settings, &request.format, request.download_dir);
    let job = MediaJob {
        id: uuid::Uuid::new_v4().to_string(),
        title: if request.title.trim().is_empty() { request.source.clone() } else { clean_text(request.title.trim(), 250) },
        source: request.source, status: "downloading".into(), format: request.format,
        playlist: request.playlist, playlist_items: request.playlist_items,
        output_dir: output_dir.to_string_lossy().into_owned(), subtitles: request.subtitles,
        cookies_browser: request.cookies_browser, added_at: unix_now(), ..Default::default()
    };
    state.media.jobs.lock().map_err(|e| e.to_string())?.insert(job.id.clone(), job.clone());
    state.media.save();
    spawn_worker(&state, job.clone())?;
    Ok(job)
}

fn spawn_worker(state: &AppState, job: MediaJob) -> Result<(), String> {
    let settings = state.settings_snapshot()?;
    let output_dir = PathBuf::from(&job.output_dir);
    std::fs::create_dir_all(&output_dir).map_err(|error| format!("Could not create {}: {error}", output_dir.display()))?;
    let ffmpeg = util::find_executable("ffmpeg");
    let mut command = yt_dlp()?;
    platform::isolate_process_group(&mut command);
    command.args(base_args(&settings));
    command.args(["--newline", "--no-color", "--no-simulate", "--progress", "--continue", "--no-overwrites", "--windows-filenames", "--trim-filenames", "200", "-N", "8"]);
    if let Some(path) = &ffmpeg { command.arg("--ffmpeg-location").arg(path); }
    if settings.effective_speed_limit_kib() > 0 { command.arg("-r").arg(format!("{}K", settings.effective_speed_limit_kib())); }
    if !job.cookies_browser.is_empty() { command.args(["--cookies-from-browser", &job.cookies_browser]); }
    if job.subtitles {
        command.args(["--write-subs", "--sub-langs", "en.*,bn.*,-live_chat"]);
        if ffmpeg.is_some() { command.arg("--embed-subs"); }
    }
    if job.playlist {
        command.args(["--yes-playlist", "--playlist-end", &PLAYLIST_LIMIT.to_string(), "-o", "%(playlist_title).80B/%(playlist_index)03d - %(title).150B.%(ext)s"]);
        if !job.playlist_items.is_empty() {
            command.arg("--playlist-items").arg(job.playlist_items.iter().map(u32::to_string).collect::<Vec<_>>().join(","));
        }
    } else {
        command.args(["--no-playlist", "-o", "%(title).180B [%(id)s].%(ext)s"]);
    }
    command.args(["--progress-template", "download:DH_PROGRESS:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(info.id)s|%(info.playlist_index)s|%(progress.downloaded_bytes)s|%(progress.total_bytes,progress.total_bytes_estimate)s|%(info.format_id)s"]);
    command.args(["--print", "before_dl:DH_TITLE:%(title)s", "--print", "before_dl:DH_SIZE:%(id)s|%(filesize,filesize_approx)s", "--print", "after_move:DH_FILE:%(filepath)s"]);
    command.args(format_args(&job.format, ffmpeg.is_some())?);
    command.arg("-P").arg(&output_dir);
    command.arg("--").arg(&job.source);
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|error| format!("yt-dlp could not start: {error}"))?;

    let control = Arc::new(AtomicU8::new(RUN));
    state.media.controls.lock().map_err(|e| e.to_string())?.insert(job.id.clone(), Arc::clone(&control));
    state.media.update(&job.id, |entry| { entry.status = "downloading".into(); entry.error = None; });
    let media: Arc<MediaState> = Arc::clone(&state.media);
    let id = job.id.clone();
    let stderr = child.stderr.take().map(|output| std::thread::spawn(move || {
        let mut recent: VecDeque<String> = VecDeque::new();
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let line = clean_text(line.trim(), 350);
            if line.is_empty() { continue; }
            if recent.len() >= 12 { recent.pop_front(); }
            recent.push_back(line);
        }
        recent.into_iter().collect::<Vec<_>>()
    }));
    let reader_media = Arc::clone(&media);
    let reader_id = id.clone();
    let selected = job.playlist_items.clone();
    let allowed = output_dir.clone();
    let stdout = child.stdout.take().map(|output| std::thread::spawn(move || {
        let mut totals = StreamTotals::default();
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(size) = line.trim().strip_prefix("DH_SIZE:") {
                if let Some((item, bytes)) = size.split_once('|') {
                    totals.expect(item.trim(), bytes.trim().parse::<f64>().unwrap_or(0.0) as u64);
                }
            } else if let Some(path) = line.trim().strip_prefix("DH_FILE:") {
                let path = PathBuf::from(path.trim());
                if path.is_absolute() && path.starts_with(&allowed) {
                    reader_media.update(&reader_id, |entry| {
                        let value = path.to_string_lossy().into_owned();
                        if !entry.files.contains(&value) { entry.files.push(value); }
                    });
                }
            } else if let Some(title) = line.trim().strip_prefix("DH_TITLE:") {
                let title = clean_text(title.trim(), 250);
                reader_media.update(&reader_id, |entry| {
                    if entry.playlist { entry.current_item = title; } else if !title.is_empty() && title != "NA" { entry.title = title; }
                });
            } else if let Some(progress) = parse_progress(&line) {
                let (downloaded, total, percent) = totals.add(&progress);
                reader_media.update(&reader_id, |entry| {
                    if entry.status != "downloading" { return; }
                    entry.progress = Some(percent);
                    entry.speed = progress.speed;
                    entry.eta = progress.eta;
                    entry.playlist_index = progress.index;
                    if total > 0 { entry.total_bytes = total; entry.downloaded_bytes = downloaded; }
                    if !progress.item.is_empty() && !entry.playlist { entry.current_item = progress.item; }
                    entry.overall_progress = playlist_overall_progress(&selected, progress.index, percent);
                });
            }
        }
    }));
    std::thread::spawn(move || {
        let (result, stop) = loop {
            let wanted = control.load(Ordering::Acquire);
            if wanted != RUN {
                platform::kill_tree(&mut child);
                break (child.wait(), wanted);
            }
            match child.try_wait() {
                Ok(Some(status)) => break (Ok(status), RUN),
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(error) => break (Err(error), RUN),
            }
        };
        if let Some(reader) = stdout { let _ = reader.join(); }
        let diagnostics = stderr.and_then(|reader| reader.join().ok()).unwrap_or_default();
        let mut finished = None;
        media.update(&id, |entry| {
            entry.speed.clear();
            entry.eta.clear();
            match (stop, result) {
                (CANCEL, _) => { entry.status = "cancelled".into(); }
                (PAUSE, _) => { entry.status = "paused".into(); }
                (_, Ok(status)) if status.success() => {
                    entry.status = "complete".into();
                    entry.progress = Some(100.0);
                    entry.overall_progress = entry.playlist.then_some(100.0);
                    entry.completed_at = unix_now();
                    entry.error = None;
                    finished = Some(entry.clone());
                }
                (_, Ok(status)) => {
                    entry.status = "error".into();
                    let detail = error_summary(&diagnostics, &entry.source);
                    entry.error = Some(if detail.is_empty() { format!("yt-dlp stopped ({status})") } else { detail });
                }
                (_, Err(error)) => { entry.status = "error".into(); entry.error = Some(format!("Lost track of yt-dlp: {error}")); }
            }
        });
        if let Some(job) = finished { if let Ok(mut list) = media.finished.lock() { list.push(job); } }
        media.save();
        if let Ok(mut controls) = media.controls.lock() { controls.remove(&id); }
        media.dirty.store(true, Ordering::Release);
    });
    Ok(())
}

#[tauri::command]
pub async fn control_media(state: State<'_, AppState>, id: String, action: String) -> Result<(), String> {
    let job = state.media.jobs.lock().map_err(|e| e.to_string())?.get(&id).cloned().ok_or("Unknown video download")?;
    match action.as_str() {
        "pause" | "cancel" => {
            let controls = state.media.controls.lock().map_err(|e| e.to_string())?;
            if let Some(control) = controls.get(&id) {
                control.store(if action == "pause" { PAUSE } else { CANCEL }, Ordering::Release);
            } else if action == "cancel" && job.status == "paused" {
                drop(controls);
                state.media.update(&id, |entry| entry.status = "cancelled".into());
                state.media.save();
            } else {
                return Err("This video download is not running".into());
            }
            Ok(())
        }
        "resume" | "retry" => {
            if !matches!(job.status.as_str(), "paused" | "error" | "cancelled" | "interrupted" | "complete") {
                return Err("This video download is already running".into());
            }
            if state.media.controls.lock().map_err(|e| e.to_string())?.contains_key(&id) {
                return Err("This video download is still stopping; try again in a moment".into());
            }
            spawn_worker(&state, job)
        }
        _ => Err("Unsupported action".into()),
    }
}

fn remove_job_files(job: &MediaJob) -> Result<(), String> {
    let root = Path::new(&job.output_dir);
    if !root.is_absolute() { return Ok(()); }
    for raw in &job.files {
        let path = Path::new(raw);
        if path.is_absolute() && path.starts_with(root) && path.is_file() {
            std::fs::remove_file(path).map_err(|error| format!("Could not delete {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn remove_media_jobs(state: State<'_, AppState>, ids: Vec<String>, delete_files: bool) -> Result<usize, String> {
    // Running jobs are stopped first.
    {
        let controls = state.media.controls.lock().map_err(|e| e.to_string())?;
        for id in &ids { if let Some(control) = controls.get(id) { control.store(CANCEL, Ordering::Release); } }
    }
    for _ in 0..30 {
        let running = state.media.controls.lock().map(|controls| ids.iter().any(|id| controls.contains_key(id))).unwrap_or(false);
        if !running { break; }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut jobs = state.media.jobs.lock().map_err(|e| e.to_string())?;
    let mut removed = 0;
    for id in &ids {
        if let Some(job) = jobs.get(id) {
            if delete_files { remove_job_files(job)?; }
            jobs.remove(id);
            removed += 1;
        }
    }
    drop(jobs);
    state.media.save();
    state.media.dirty.store(true, Ordering::Release);
    Ok(removed)
}

#[tauri::command]
pub async fn clear_finished_media(state: State<'_, AppState>, delete_files: bool) -> Result<usize, String> {
    let ids: Vec<String> = state.media.jobs.lock().map_err(|e| e.to_string())?
        .values().filter(|job| job.status == "complete").map(|job| job.id.clone()).collect();
    remove_media_jobs(state, ids, delete_files).await
}

#[tauri::command]
pub fn list_media_jobs(state: State<'_, AppState>) -> Result<Vec<MediaJob>, String> {
    Ok(state.media.jobs.lock().map_err(|e| e.to_string())?.values().cloned().collect())
}

#[tauri::command]
pub async fn open_media(state: State<'_, AppState>, id: String, folder: bool) -> Result<(), String> {
    let job = state.media.jobs.lock().map_err(|e| e.to_string())?.get(&id).cloned().ok_or("Unknown video download")?;
    let file = job.files.last().map(PathBuf::from).filter(|path| path.exists());
    match (folder, file) {
        (false, Some(path)) => platform::open_path(&path),
        (true, Some(path)) => platform::reveal_path(&path),
        _ => platform::open_path(Path::new(&job.output_dir)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_are_parsed_strictly() {
        let progress = parse_progress("DH_PROGRESS: 42.5%|2.3MiB/s|00:12|video123|7|1000|2000").unwrap();
        assert_eq!(progress.percent, 42.5);
        assert_eq!(progress.speed, "2.3MiB/s");
        assert_eq!(progress.index, Some(7));
        assert_eq!(progress.total, 2000);
        assert!(parse_progress("DH_PROGRESS:120%|x|y").is_none());
        assert!(parse_progress("DH_PROGRESS:NaN%|x|y").is_none());
        assert!(parse_progress("[download] 40%").is_none());
        assert_eq!(parse_progress("DH_PROGRESS:5%|NA|Unknown|id|NA|NA|NA").unwrap().speed, "");
    }

    #[test]
    fn video_and_audio_parts_add_up() {
        let mut totals = StreamTotals::default();
        totals.expect("abc", 520);
        let part = |stream: &str, downloaded: u64, total: u64| Progress {
            percent: 0.0, speed: String::new(), eta: String::new(), item: "abc".into(), index: None, downloaded, total, stream: stream.into(),
        };
        let (done, total, _) = totals.add(&part("137", 250, 500));
        assert_eq!((done, total), (250, 520));
        assert_eq!(totals.add(&part("137", 500, 500)).0, 500);
        let (done, total, percent) = totals.add(&part("140", 20, 20));
        assert_eq!((done, total), (520, 520));
        assert!((percent - 100.0).abs() < 0.01);
    }

    #[test]
    fn formats_adapt_to_ffmpeg_and_reject_injection() {
        assert!(format_args("best", true).unwrap().contains(&"bv*+ba/b".to_string()));
        assert_eq!(format_args("best", false).unwrap(), vec!["-f", "b[ext=mp4]/b"]);
        let best = format_args("best", true).unwrap();
        assert!(best.windows(2).any(|pair| pair == ["--merge-output-format", "mp4"]));
        assert!(best.iter().any(|arg| arg.contains("vcodec:h264")));
        assert_eq!(format_args("idv:137", true).unwrap()[1], "137+ba[ext=m4a]/137+ba/137");
        assert!(format_args("idv:1;rm", true).is_err());
        assert!(format_args("mp3", true).unwrap().contains(&"-x".to_string()));
        assert!(!format_args("mp3", false).unwrap().contains(&"-x".to_string()));
        assert!(format_args("1080p", false).unwrap()[1].contains("1080"));
        assert_eq!(format_args("id:137", true).unwrap(), vec!["-f", "137"]);
        assert!(format_args("id:--exec", true).is_err());
        assert!(format_args("id:best+bad", true).is_err());
        assert!(format_args("--exec", true).is_err());
    }

    #[test]
    fn media_urls_are_restricted() {
        assert!(media_http_url("https://example.org/watch?v=1").is_ok());
        assert!(media_http_url("file:///etc/passwd").is_err());
        assert!(media_http_url("https://user:pass@example.org/").is_err());
        assert!(media_http_url("--exec=bad").is_err());
    }

    #[test]
    fn errors_are_summarized_and_redacted() {
        let source = "https://example.com/watch?private=token";
        let lines = vec!["WARNING: note".into(), format!("ERROR: HTTP Error 403: Forbidden {source}")];
        let summary = error_summary(&lines, source);
        assert!(summary.contains("403"));
        assert!(summary.contains("[link]"));
        assert!(!summary.contains("private=token"));
        assert!(summary.contains("browser cookies"));
    }

    #[test]
    fn playlist_selection_and_progress() {
        assert!(validate_playlist_items(&[1, 3, 200], true).is_ok());
        assert!(validate_playlist_items(&[0], true).is_err());
        assert!(validate_playlist_items(&[1, 1], true).is_err());
        assert!(validate_playlist_items(&[2], false).is_err());
        assert_eq!(playlist_overall_progress(&[1, 3, 8], Some(3), 50.0), Some(50.0));
        assert_eq!(playlist_overall_progress(&[1, 3], Some(2), 10.0), None);
        let entries = playlist_entries(&serde_json::json!({"entries": [{"title": "A"}, null, {"title": "C"}]}));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].index, 3);
    }

    #[test]
    fn legacy_media_history_migrates_source_and_interrupts_running_jobs() {
        let folder = std::env::temp_dir().join(format!("namao-media-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(MEDIA_FILE), r#"{"a":{"id":"a","title":"https://example.org/v","status":"downloading","format":"mp4"}}"#).unwrap();
        let state = MediaState::load(&folder).unwrap();
        let jobs = state.jobs.lock().unwrap();
        assert_eq!(jobs["a"].source, "https://example.org/v");
        assert_eq!(jobs["a"].status, "interrupted");
        drop(jobs);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
