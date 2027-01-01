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
    collections::{BTreeMap, BTreeSet},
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
    /// Finished downloads being moved out of the temporary folder right now.
    pub moving: Mutex<BTreeSet<String>>,
    /// Moves that ended since the last engine sync.
    pub moved: Mutex<Vec<Download>>,
    pub queues: Mutex<Vec<Queue>>,
    /// Downloads the user paused; queues leave them alone until they are resumed.
    pub held: Mutex<BTreeSet<String>>,
    /// Downloads that just failed and may still be retried or paused.
    pub failing: Mutex<BTreeSet<String>>,
    pub media: Arc<MediaState>,
    pub feeds: Mutex<BTreeMap<String, FeedSubscription>>,
    pub last_history_save: Mutex<Instant>,
    pub pending_external: Mutex<Vec<ExternalRequest>>,
    /// Hand-offs waiting in the small "new download" window.
    pub pending_prompts: Mutex<Vec<ExternalRequest>>,
    /// The prepared update and its version: on macOS the new app, elsewhere the installer.
    pub staged_update: Mutex<Option<(String, PathBuf)>>,
    pub extension: Mutex<crate::extension::Contact>,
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
        // Downloads that start without a question stay in the background.
        let ask = self.settings_snapshot().map(|settings| settings.confirm_browser_downloads).unwrap_or(true);
        if request.kind != "links" && !request.starts_quietly(ask) {
            // Asked in a small window of its own, in front of the browser, not in the main window.
            if let Ok(mut pending) = self.pending_prompts.lock() {
                if pending.len() < 200 { pending.push(request); }
            }
            crate::desktop::show_prompt_window(&self.app);
            let _ = self.app.emit_to(crate::desktop::PROMPT_LABEL, "prompt-request", ());
            return;
        }
        let show = request.kind == "links";
        if let Ok(mut pending) = self.pending_external.lock() {
            if pending.len() < 200 { pending.push(request); }
        }
        if show { self.show_window(); }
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
        // Floating would do harm on Linux: GNOME raises a window once more when
        // it stops floating, long after something else was put in front of it.
        #[cfg(target_os = "linux")]
        if crate::desktop::bring_forward(&window) { return; }
        // Newer macOS and Windows stop an app in the background from coming to
        // the front by itself, so the window would open behind the browser.
        // So it floats above other windows until it is clicked (see the
        // Focused event in lib.rs), or for 15 seconds if it is left alone.
        let _ = window.set_always_on_top(true);
        let _ = window.set_focus();
        if window.is_focused().unwrap_or(false) { let _ = window.set_always_on_top(false); return; }
        let window = window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(15));
            let _ = window.set_always_on_top(false);
        });
    }
}

#[tauri::command]
pub fn take_external_requests(state: State<'_, AppState>) -> Result<Vec<ExternalRequest>, String> {
    Ok(std::mem::take(&mut *state.pending_external.lock().map_err(|e| e.to_string())?))
}

#[tauri::command]
pub fn take_prompt_requests(state: State<'_, AppState>) -> Result<Vec<ExternalRequest>, String> {
    Ok(std::mem::take(&mut *state.pending_prompts.lock().map_err(|e| e.to_string())?))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> { state.settings_snapshot() }

pub async fn apply_settings(state: &AppState, settings: Settings) -> Result<(), String> {
    settings.validate()?;
    std::fs::create_dir_all(&settings.download_dir).map_err(|error| format!("Cannot use download folder: {error}"))?;
    if !settings.temp_dir.is_empty() && settings.temp_dir != state.settings_snapshot()?.temp_dir { crate::staging::check(&settings.temp_dir)?; }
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
    if state.engine.exited() { return Err("The download engine stopped. Namao is starting it again.".into()); }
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
