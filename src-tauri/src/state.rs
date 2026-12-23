//! Shared application state and preference commands.

use crate::{
    downloads::Download,
    engine::Engine,
    feeds::FeedSubscription,
    integration::ExternalRequest,
    media::MediaState,
    queues::Queue,
    settings::{self, Settings},
    util,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use tauri::{AppHandle, Emitter, Manager, State};

pub const HISTORY_FILE: &str = "downloads.json";
pub const SETTINGS_FILE: &str = "settings.json";

pub struct AppState {
    pub app: AppHandle,
    pub engine: Engine,
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub downloads: Mutex<BTreeMap<String, Download>>,
    pub queues: Mutex<Vec<Queue>>,
    pub media: Arc<MediaState>,
    pub feeds: Mutex<BTreeMap<String, FeedSubscription>>,
    pub last_history_save: Mutex<Instant>,
    pub pending_external: Mutex<Vec<ExternalRequest>>,
}

impl AppState {
    pub fn settings_snapshot(&self) -> Result<Settings, String> {
        self.settings.lock().map(|settings| settings.clone()).map_err(|e| e.to_string())
    }

    pub fn history_path(&self) -> PathBuf { self.data_dir.join(HISTORY_FILE) }

    pub fn notify_downloads_changed(&self) {
        if let Ok(entries) = self.downloads.lock() {
            let list: Vec<&Download> = entries.values().collect();
            let _ = self.app.emit("downloads-changed", &list);
        }
    }

    pub fn request_exit(&self) { self.app.exit(0); }

    pub fn show_window(&self) { show_main_window(&self.app); }

    /// Queue a hand-off from the browser extension or the OS and tell the UI.
    pub fn push_external(&self, request: ExternalRequest) {
        if let Ok(mut pending) = self.pending_external.lock() {
            if pending.len() < 200 { pending.push(request); }
        }
        self.show_window();
        let _ = self.app.emit("external-request", ());
    }

    pub fn shutdown(&self) {
        self.media.stop_all();
        if let Ok(entries) = self.downloads.lock() {
            let _ = util::save_json(&self.history_path(), &*entries);
        }
        self.engine.shutdown();
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[tauri::command]
pub fn take_external_requests(state: State<'_, AppState>) -> Result<Vec<ExternalRequest>, String> {
    Ok(std::mem::take(&mut *state.pending_external.lock().map_err(|e| e.to_string())?))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> { state.settings_snapshot() }

pub async fn apply_settings(state: &AppState, settings: Settings) -> Result<(), String> {
    settings.validate()?;
    std::fs::create_dir_all(&settings.download_dir).map_err(|error| format!("Cannot use download folder: {error}"))?;
    let options: serde_json::Map<String, serde_json::Value> = settings.aria2_global_options().into_iter()
        .map(|(key, value)| (key.to_string(), json!(value))).collect();
    state.engine.rpc("changeGlobalOption", vec![serde_json::Value::Object(options)]).await?;
    util::save_json_checked(&state.data_dir.join(SETTINGS_FILE), &settings, settings::settings_backup_worthy)?;
    *state.settings.lock().map_err(|e| e.to_string())? = settings.clone();
    let _ = state.app.emit("settings-changed", &settings);
    crate::tray::refresh(&state.app, &settings);
    crate::desktop::set_drop_target(&state.app, settings.drop_target);
    Ok(())
}

#[tauri::command]
pub async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    apply_settings(&state, settings.normalize()).await
}

/// Quick on/off switch for the global speed limiter (toolbar and tray).
#[tauri::command]
pub async fn set_speed_limiter(state: State<'_, AppState>, enabled: bool, kib: Option<u64>) -> Result<Settings, String> {
    let mut settings = state.settings_snapshot()?;
    settings.speed_limiter_enabled = Some(enabled);
    if let Some(kib) = kib.filter(|value| *value > 0) { settings.speed_limit_kib = kib; }
    apply_settings(&state, settings.clone()).await?;
    Ok(settings)
}

#[tauri::command]
pub async fn check_engine(state: State<'_, AppState>) -> Result<String, String> {
    if state.engine.exited() { return Err("The download engine stopped. Restart Namao.".into()); }
    let version = state.engine.rpc("getVersion", vec![]).await?;
    version.get("version").and_then(|value| value.as_str()).map(|value| format!("aria2 {value}")).ok_or_else(|| "No engine version".into())
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> serde_json::Value {
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "dataDir": state.data_dir,
        "integrationPort": crate::integration::PORT,
    })
}

/// Copy the bundled browser extension to a folder the user can load from.
#[tauri::command]
pub async fn export_browser_extension(app: AppHandle, browser: String, target: String) -> Result<String, String> {
    let folder = match browser.as_str() { "chromium" => "chromium", "firefox" => "firefox", _ => return Err("Choose Chrome/Edge or Firefox".into()) };
    let source = app.path().resolve(format!("browser-extension/{folder}"), tauri::path::BaseDirectory::Resource)
        .map_err(|error| error.to_string())?;
    if !source.is_dir() { return Err("The browser extension is not included in this build".into()); }
    let destination = PathBuf::from(target).join(if folder == "chromium" { "Namao extension (Chrome, Edge, Brave)" } else { "Namao extension (Firefox)" });
    copy_dir(&source, &destination).map_err(|error| format!("Could not copy the extension: {error}"))?;
    let _ = crate::platform::open_path(&destination);
    Ok(destination.to_string_lossy().into_owned())
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() { copy_dir(&entry.path(), &target)?; } else { std::fs::copy(entry.path(), target)?; }
    }
    Ok(())
}
