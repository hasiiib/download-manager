//! Namao — a fast, cross-platform download manager.

mod connection;
mod downloads;
mod desktop;
mod engine;
mod extension;
mod feeds;
mod grabber;
mod integration;
mod media;
mod metered;
mod platform;
mod queues;
mod settings;
mod staging;
mod state;
mod tray;
mod update;
mod util;

use state::{AppState, SETTINGS_FILE};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_notification::NotificationExt;

/// Earlier builds kept data in ~/.local/share/download-manager; carry it over once.
fn migrate_legacy_data(data_dir: &Path) {
    if data_dir.join(SETTINGS_FILE).exists() { return; }
    let legacy = util::home().join(".local").join("share").join("download-manager");
    if !legacy.is_dir() || legacy == data_dir { return; }
    for name in ["settings.json", "downloads.json", "media_jobs.json", "feeds.json", "schedule.json", "aria2.session"] {
        let from = legacy.join(name);
        if from.is_file() { let _ = std::fs::copy(&from, data_dir.join(name)); }
    }
}

fn build_state(app: &tauri::AppHandle) -> Result<AppState, String> {
    let data_dir = app.path().app_data_dir().map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&data_dir).map_err(|error| format!("Cannot create {}: {error}", data_dir.display()))?;
    util::restrict_permissions(&data_dir, 0o700);
    migrate_legacy_data(&data_dir);
    util::set_tool_dir(data_dir.join("bin"));
    let download_dir: PathBuf = app.path().download_dir().unwrap_or_else(|_| util::home().join("Downloads"));
    let settings = settings::load_settings_or_default(&data_dir.join(SETTINGS_FILE), &download_dir);
    std::fs::create_dir_all(&settings.download_dir).map_err(|error| format!("Cannot create download folder: {error}"))?;
    let queues = queues::load(&data_dir, util::unix_now())?;
    let feeds: BTreeMap<String, feeds::FeedSubscription> = util::load_json(&data_dir.join(feeds::FEEDS_FILE))?.unwrap_or_default();
    let mut history: BTreeMap<String, downloads::Download> = util::load_json(&data_dir.join(state::HISTORY_FILE))?.unwrap_or_default();
    for item in history.values_mut() {
        item.download_speed = 0;
        item.upload_speed = 0;
        item.connections = 0;
        // aria2 restores these from its session; verify before offering Retry.
        if matches!(item.status.as_str(), "active" | "waiting" | "paused") { item.status = "recovering".into(); }
    }
    let media = Arc::new(media::MediaState::load(&data_dir)?);
    let extension: extension::Contact = util::load_json(&data_dir.join(extension::CONTACT_FILE)).ok().flatten().unwrap_or_default();
    let engine = engine::Engine::spawn(&data_dir, &settings)?;
    Ok(AppState {
        app: app.clone(), engine, data_dir,
        settings: Mutex::new(settings), downloads: Mutex::new(history), moving: Mutex::default(), moved: Mutex::default(), queues: Mutex::new(queues), held: Mutex::default(), failing: Mutex::default(),
        media, feeds: Mutex::new(feeds),
        last_history_save: Mutex::new(Instant::now() - Duration::from_secs(10)),
        pending_external: Mutex::new(Vec::new()),
        pending_prompts: Mutex::new(Vec::new()),
        staged_update: Mutex::new(None),
        extension: Mutex::new(extension),
    })
}

fn format_speed(bytes: u64) -> String {
    let value = bytes as f64;
    if value >= 1_048_576.0 { format!("{:.1} MB/s", value / 1_048_576.0) } else { format!("{:.0} KB/s", value / 1024.0) }
}

/// Combined progress of running downloads, for the taskbar / Dock icon.
fn overall_progress(state: &AppState) -> Option<u64> {
    let mut parts: Vec<(u64, u64)> = state.downloads.lock().ok()?.values().filter(|item| item.status == "active" && item.total_length > 0)
        .map(|item| (item.completed_length, item.total_length)).collect();
    parts.extend(state.media.jobs.lock().ok()?.values().filter(|job| job.status == "downloading" && job.total_bytes > 0)
        .map(|job| (job.downloaded_bytes, job.total_bytes)));
    let (done, total) = parts.into_iter().fold((0u64, 0u64), |(done, total), part| (done + part.0, total + part.1));
    (total > 0).then(|| (done.saturating_mul(100) / total).min(100))
}

fn show_progress(app: &tauri::AppHandle, progress: Option<u64>) {
    use tauri::window::{ProgressBarState, ProgressBarStatus};
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_progress_bar(ProgressBarState {
            status: Some(if progress.is_some() { ProgressBarStatus::Normal } else { ProgressBarStatus::None }),
            progress,
        });
    }
}

fn notify(app: &tauri::AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Keep the UI, tray and notifications in sync with the engine.
async fn monitor(app: tauri::AppHandle) {
    let mut last_stats = String::new();
    let mut engine_ok = true;
    let mut queues_ready = false;
    let mut last_progress: Option<u64> = None;
    let mut next_restart = Instant::now();
    let mut keeper = connection::Keeper::default();
    while let Some(state) = app.try_state::<AppState>() {
        let settings = state.settings_snapshot().unwrap_or_else(|_| settings::Settings::defaults(Path::new(".")));
        let (mut download_speed, mut upload_speed, mut active) = (0, 0, 0);
        match downloads::sync(&state).await {
            Ok(outcome) => {
                (download_speed, upload_speed, active) = (outcome.download_speed, outcome.upload_speed, outcome.active);
                if !engine_ok { engine_ok = true; let _ = app.emit("engine-status", serde_json::json!({"ok": true})); }
                if outcome.changed { state.notify_downloads_changed(); }
                if !queues_ready {
                    // The restored session may resume downloads that belong to a queue that isn't running.
                    queues::tick(&state, true).await;
                    queues_ready = true;
                }
                for item in &outcome.finished {
                    let _ = app.emit("download-finished", item);
                    if settings.notifications { notify(&app, "Download complete", &item.name); }
                    if !settings.scan_program.trim().is_empty() {
                        if let Some(path) = downloads::primary_path(item) {
                            if let Err(error) = platform::run_scanner(&settings.scan_program, &settings.scan_args, &path) { eprintln!("{error}"); }
                        }
                    }
                }
                for item in &outcome.failed {
                    let kept = downloads::pause_failed(&state, item).await
                        || downloads::retry_with_fewer_connections(&state, item, settings.connections).await;
                    if let Ok(mut failing) = state.failing.lock() { failing.remove(&item.gid); }
                    if kept { state.notify_downloads_changed(); continue; }
                    let _ = app.emit("download-failed", item);
                    if settings.notifications { notify(&app, "Download failed", &format!("{} — {}", item.name, item.error.clone().unwrap_or_default())); }
                }
            }
            Err(error) => {
                if engine_ok {
                    engine_ok = false;
                    let _ = app.emit("engine-status", serde_json::json!({"ok": false, "message": error}));
                }
                if state.engine.exited() && Instant::now() >= next_restart {
                    next_restart = Instant::now() + Duration::from_secs(10);
                    if let Err(error) = state.engine.restart(&settings) { eprintln!("{error}"); }
                }
            }
        }
        if let Some((count, reason)) = keeper.tick(&state).await {
            let what = if count == 1 { "1 download is paused and continues".to_string() } else { format!("{count} downloads are paused and continue") };
            let (title, text) = match reason {
                connection::Reason::NoInternet => ("No internet", format!("{what} when the connection is back.")),
                connection::Reason::MobileData => ("Using mobile data", format!("{what} on Wi-Fi. Resume by hand to use mobile data.")),
            };
            if settings.notifications { notify(&app, title, &text); }
        }
        // Videos come through yt-dlp, not aria2, so their speed is added here.
        let (videos, video_speed) = state.media.activity();
        active += videos;
        download_speed += video_speed;
        let (running, waiting) = downloads::activity(&state);
        tray::set_activity(running || videos > 0, waiting || state.media.any_paused());
        let progress = overall_progress(&state);
        if progress != last_progress {
            show_progress(&app, progress);
            last_progress = progress;
        }
        let stats = serde_json::json!({"downloadSpeed": download_speed, "uploadSpeed": upload_speed, "active": active});
        let stats_text = stats.to_string();
        if active > 0 || stats_text != last_stats { let _ = app.emit("stats", &stats); }
        if stats_text != last_stats {
            let tooltip = if active > 0 {
                format!("Namao — {active} active · ↓ {}", format_speed(download_speed))
            } else { "Namao — idle".to_string() };
            tray::set_tooltip(&app, &tooltip);
            last_stats = stats_text;
        }
        if state.media.dirty.swap(false, Ordering::AcqRel) {
            if let Ok(jobs) = state.media.jobs.lock() {
                let list: Vec<&media::MediaJob> = jobs.values().collect();
                let _ = app.emit("media-changed", &list);
            }
        }
        let finished: Vec<media::MediaJob> = state.media.finished.lock().map(|mut list| std::mem::take(&mut *list)).unwrap_or_default();
        for job in finished {
            let _ = app.emit("download-finished", serde_json::json!({"name": job.title, "mediaId": job.id, "outputDir": job.output_dir, "totalLength": job.total_bytes.max(job.downloaded_bytes), "category": if job.format.contains("mp3") || job.format.contains("m4a") || job.format == "audio" { "Music" } else { "Videos" }}));
            if settings.notifications { notify(&app, "Video download complete", &job.title); }
        }
        tokio::time::sleep(Duration::from_millis(if active > 0 { 1000 } else { 2000 })).await;
    }
}

fn spawn_background_tasks(app: &tauri::AppHandle) {
    tauri::async_runtime::spawn(monitor(app.clone()));
    let queue_app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let Some(state) = queue_app.try_state::<AppState>() else { break };
            queues::tick(&state, false).await;
        }
    });
    let tool_app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        if let Some(state) = tool_app.try_state::<AppState>() { update::remove_old_installers(&state); }
        if let Some(state) = tool_app.try_state::<AppState>() { media::upgrade_legacy_yt_dlp(&state).await; }
    });
    let feed_app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let Some(state) = feed_app.try_state::<AppState>() else { break };
            feeds::poll(&state).await;
        }
    });
}

/// Take links and torrent files from the command line. False when there were none.
fn handle_args(app: &tauri::AppHandle, args: Vec<String>) -> bool {
    let requests = integration::requests_from_args(args);
    let any = !requests.is_empty();
    if let Some(state) = app.try_state::<AppState>() {
        for request in requests { state.push_external(request); }
    }
    any
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Wayland has no "always on top" and doesn't let an app place its windows,
    // so the small windows would open behind the browser. Through XWayland they
    // stay in front. Only this app is affected, not the programs it opens.
    #[cfg(target_os = "linux")]
    if std::env::var_os("GDK_BACKEND").is_none() && std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        gtk::gdk::set_allowed_backends("x11,*");
    }
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // A link opens its own small window, or just starts; the main window stays where it is.
            if !handle_args(app, argv.into_iter().skip(1).collect()) { state::show_main_window(app); }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_drag::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])));

    builder
        .setup(|app| {
            let handle = app.handle().clone();
            match build_state(&handle) {
                Ok(state) => {
                    let settings = state.settings_snapshot()?;
                    app.manage(state);
                    match tray::create(&handle, &settings) {
                        Ok(()) => tray::animate(&handle),
                        Err(error) => eprintln!("Tray icon unavailable: {error}"),
                    }
                    connection::watch(&handle);
                    extension::refresh_installed(&handle);
                    integration::start(handle.clone());
                    spawn_background_tasks(&handle);
                    let args: Vec<String> = std::env::args().skip(1).collect();
                    if !args.iter().any(|arg| arg == "--minimized") { state::show_main_window(&handle); }
                    if settings.drop_target { desktop::set_drop_target(&handle, true); }
                    #[cfg(target_os = "macos")]
                    if let Some(state) = handle.try_state::<AppState>() { desktop::offer_move_to_applications(&handle, &state.data_dir); }
                    handle_args(&handle, args);
                }
                Err(error) => {
                    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                    state::show_main_window(&handle);
                    let exit_handle = handle.clone();
                    handle.dialog().message(error).title("Namao could not start").kind(MessageDialogKind::Error)
                        .show(move |_| exit_handle.exit(1));
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Once the window has been clicked it no longer needs to float.
            if let WindowEvent::Focused(true) = event {
                if window.label() == "main" && !cfg!(target_os = "linux") { let _ = window.set_always_on_top(false); }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Closing the "new download" window cancels that download; the window is kept for the next one.
                if window.label() == desktop::PROMPT_LABEL {
                    api.prevent_close();
                    let _ = window.hide();
                    let _ = window.app_handle().emit_to(desktop::PROMPT_LABEL, "prompt-dismiss", ());
                    return;
                }
                if window.label() != "main" { return; }
                let keep_running = window.app_handle().try_state::<AppState>()
                    .and_then(|state| state.settings_snapshot().ok()).is_some_and(|settings| settings.close_to_tray);
                if keep_running {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            downloads::add_download, downloads::add_metadata_bytes, downloads::add_batch, downloads::probe_url,
            downloads::list_downloads, downloads::control_downloads, downloads::control_all_downloads,
            downloads::retry_download, downloads::move_queued_download, downloads::set_download_speed_limit,
            downloads::change_download_url, downloads::get_download_details, downloads::get_torrent_files,
            downloads::select_torrent_files, downloads::open_download, downloads::open_download_folder,
            downloads::open_path_in_folder, downloads::remove_downloads, downloads::clear_finished_downloads,
            downloads::compute_file_hash, downloads::export_links, downloads::read_link_file,
            media::media_tools_status, media::install_media_tools, media::preview_media, media::inspect_playlist,
            media::start_media_download, media::control_media, media::remove_media_jobs, media::clear_finished_media,
            media::list_media_jobs, media::open_media,
            feeds::inspect_feed, feeds::list_feed_subscriptions, feeds::subscribe_feed,
            feeds::set_feed_auto_download, feeds::remove_feed_subscription,
            queues::list_queues, queues::create_queue, queues::update_queue, queues::delete_queue, queues::add_to_queue,
            queues::remove_from_queue, queues::move_in_queue, queues::start_queue, queues::stop_queue,
            grabber::grab_links,
            state::get_settings, state::save_settings, state::set_speed_limiter, state::check_engine,
            state::app_info, state::take_external_requests, state::take_prompt_requests,
            extension::extension_status, extension::prepare_extension, extension::installed_browsers, extension::prepare_firefox_addon, extension::open_firefox_addon, extension::open_extensions_page, extension::start_extension_setup,
            update::check_for_update, update::download_update, update::apply_update,
            desktop::submit_links, desktop::show_main, desktop::set_drop_box,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Namao")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => state::show_main_window(app),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            RunEvent::Opened { urls } => {
                handle_args(app, urls.into_iter().map(|url| url.to_string()).collect());
            }
            RunEvent::Exit => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.shutdown();
                    // An update that is ready but wasn't applied installs now.
                    update::install_on_exit(&state);
                }
            }
            _ => {}
        });
}
