//! Desktop integration: the floating drop box and, on macOS, moving the app
//! into the Applications folder.

use crate::{integration::{ExternalLink, ExternalRequest}, state::AppState};
use tauri::{AppHandle, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder};

pub const DROP_LABEL: &str = "drop";
/// The small "new download" window for downloads caught from the browser.
pub const PROMPT_LABEL: &str = "catch";

/// Give a window the keyboard. GNOME ignores requests that don't say when they
/// were made, and only marks the window as "ready" behind the others, so this
/// asks with the X server's own time.
#[cfg(target_os = "linux")]
pub fn bring_forward(window: &tauri::WebviewWindow) -> bool {
    use gtk::prelude::*;
    let target = window.clone();
    window.run_on_main_thread(move || {
        let Ok(window) = target.gtk_window() else { return };
        window.deiconify();
        window.show_all();
        let time = window.window().and_then(|surface| surface.downcast::<gdkx11::X11Window>().ok())
            .map(|surface| gdkx11::x11_get_server_time(&surface));
        window.present_with_time(time.unwrap_or(0));
    }).is_ok()
}

/// Show the "new download" window in front of whatever app is in front,
/// without bringing up the main window.
pub fn show_prompt_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(PROMPT_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        // Off and on again puts it above other floating windows too.
        let _ = window.set_always_on_top(false);
        let _ = window.set_always_on_top(true);
        let _ = window.set_focus();
        #[cfg(target_os = "linux")]
        bring_forward(&window);
        return;
    }
    let built = WebviewWindowBuilder::new(app, PROMPT_LABEL, WebviewUrl::App("index.html".into()))
        .title("New download")
        .inner_size(440.0, 150.0)
        // GTK ignores later size changes, like opening More options, when this is off.
        .resizable(cfg!(target_os = "linux"))
        .minimizable(false)
        .maximizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .center()
        .focused(true)
        .build();
    match built {
        #[cfg(target_os = "linux")]
        Ok(window) => { bring_forward(&window); }
        #[cfg(not(target_os = "linux"))]
        Ok(_) => {}
        Err(error) => eprintln!("New download window unavailable: {error}"),
    }
}

/// The small window that floats over the browser while the extension is added.
pub const SETUP_LABEL: &str = "setup";

/// Show the extension helper in the bottom right corner, above the browser.
pub fn show_setup_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(SETUP_LABEL) { let _ = window.close(); }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // The browser comes to the front first, and an earlier helper has closed.
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        let built = WebviewWindowBuilder::new(&app, SETUP_LABEL, WebviewUrl::App("index.html".into()))
            .title("Add Namao to your browser")
            .inner_size(380.0, 390.0)
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .focused(false)
            .disable_drag_drop_handler()
            .build();
        match built {
            Ok(window) => place_bottom_right(&window),
            Err(error) => eprintln!("Extension helper unavailable: {error}"),
        }
    });
}

fn place_bottom_right(window: &tauri::WebviewWindow) {
    if let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) {
        let area = monitor.size();
        let origin = monitor.position();
        let margin = (24.0 * monitor.scale_factor()) as i32;
        let _ = window.set_position(PhysicalPosition::new(
            origin.x + area.width as i32 - size.width as i32 - margin,
            origin.y + area.height as i32 - size.height as i32 - margin * 4,
        ));
    }
}

/// Show or close the small always-on-top box that accepts dropped links.
pub fn set_drop_target(app: &AppHandle, visible: bool) {
    if let Some(window) = app.get_webview_window(DROP_LABEL) {
        if !visible { let _ = window.close(); }
        return;
    }
    if !visible { return; }
    let built = WebviewWindowBuilder::new(app, DROP_LABEL, WebviewUrl::App("index.html".into()))
        .title("Namao drop box")
        .inner_size(184.0, 58.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .disable_drag_drop_handler()
        .build();
    match built {
        Ok(window) => place_bottom_right(&window),
        Err(error) => eprintln!("Drop box unavailable: {error}"),
    }
}

/// Links dropped on the drop box go through the same path as the browser extension.
#[tauri::command]
pub fn submit_links(state: State<'_, AppState>, links: Vec<String>) -> Result<usize, String> {
    let links: Vec<String> = links.into_iter().map(|link| link.trim().to_string()).filter(|link| !link.is_empty()).take(1000).collect();
    let mut request = match links.as_slice() {
        [] => return Err("No link found".into()),
        [single] => ExternalRequest { kind: "download".into(), url: single.clone(), ..Default::default() },
        many => ExternalRequest {
            kind: "links".into(), url: many[0].clone(), page_title: "Dropped links".into(),
            links: many.iter().map(|url| ExternalLink { url: url.clone(), text: String::new() }).collect(),
            ..Default::default()
        },
    };
    request.validate()?;
    state.push_external(request);
    Ok(links.len())
}

#[tauri::command]
pub fn show_main(app: AppHandle) { crate::state::show_main_window(&app); }

#[tauri::command]
pub async fn set_drop_box(state: State<'_, AppState>, visible: bool) -> Result<(), String> {
    let mut settings = state.settings_snapshot()?;
    settings.drop_target = visible;
    crate::state::apply_settings(&state, settings).await
}

/// Offer to move the app into /Applications when it runs from somewhere else
/// (Downloads, the Desktop or the disk image), so it isn't deleted by mistake.
#[cfg(target_os = "macos")]
pub fn offer_move_to_applications(app: &AppHandle, data_dir: &std::path::Path) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    if cfg!(debug_assertions) { return; }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(bundle) = exe.ancestors().find(|path| path.extension().is_some_and(|ext| ext == "app")).map(|path| path.to_path_buf()) else { return };
    let home_apps = crate::util::home().join("Applications");
    if bundle.starts_with("/Applications") || bundle.starts_with(&home_apps) { return; }
    let declined = data_dir.join("move-declined");
    if declined.exists() { return; }
    let app = app.clone();
    app.dialog()
        .message("Namao works best from the Applications folder. There it can't be deleted by accident, and updates install correctly.")
        .title("Move Namao to Applications?")
        .buttons(MessageDialogButtons::OkCancelCustom("Move to Applications".into(), "Not now".into()))
        .show(move |accepted| {
            if !accepted { let _ = std::fs::write(&declined, b""); return; }
            match move_bundle(&bundle) {
                Ok(()) => app.exit(0),
                Err(error) => {
                    app.dialog().message(format!("Namao couldn't be moved: {error}\n\nDrag it to the Applications folder in Finder instead."))
                        .title("Move to Applications").show(|_| {});
                }
            }
        });
}

#[cfg(target_os = "macos")]
fn move_bundle(bundle: &std::path::Path) -> Result<(), String> {
    use std::process::Command;
    let target = std::path::Path::new("/Applications/Namao.app");
    let quote = |path: &std::path::Path| format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"));
    let copy = format!("rm -rf {target} && /usr/bin/ditto {source} {target} && /usr/bin/xattr -dr com.apple.quarantine {target}",
        target = quote(target), source = quote(bundle));
    let direct = Command::new("/bin/sh").args(["-c", &copy]).status().map_err(|error| error.to_string())?;
    if !direct.success() {
        // /Applications needs an administrator on this Mac.
        let script = format!("do shell script \"{}\" with administrator privileges", copy.replace('\\', "\\\\").replace('"', "\\\""));
        let elevated = Command::new("/usr/bin/osascript").args(["-e", &script]).status().map_err(|error| error.to_string())?;
        if !elevated.success() { return Err("permission was not granted".into()); }
    }
    // Put the old copy in the Trash unless it lives on the read-only disk image.
    let path = bundle.to_string_lossy();
    if !path.starts_with("/Volumes/") && !path.contains("/AppTranslocation/") {
        let trash = format!("tell application \"Finder\" to delete POSIX file \"{}\"", path.replace('"', "\\\""));
        let _ = Command::new("/usr/bin/osascript").args(["-e", &trash]).status();
    }
    // Relaunch once this copy has fully quit (single-instance would refuse otherwise).
    let relaunch = format!("while kill -0 {} 2>/dev/null; do sleep 0.2; done; open {}", std::process::id(), quote(target));
    Command::new("/bin/sh").args(["-c", &relaunch]).spawn().map_err(|error| error.to_string())?;
    Ok(())
}
