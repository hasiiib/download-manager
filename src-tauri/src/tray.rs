//! System tray / menu-bar icon with quick controls.

use crate::{settings::Settings, state::{show_main_window, AppState}};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Wry,
};

struct TrayHandles { limiter: CheckMenuItem<Wry>, drop_box: CheckMenuItem<Wry> }

pub fn create(app: &AppHandle, settings: &Settings) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Namao", true, None::<&str>)?;
    let add = MenuItem::with_id(app, "add", "Add download…", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause_all", "Pause all", true, None::<&str>)?;
    let resume = MenuItem::with_id(app, "resume_all", "Resume all", true, None::<&str>)?;
    let start_queue = MenuItem::with_id(app, "start_queue", "Start main queue", true, None::<&str>)?;
    let stop_queue = MenuItem::with_id(app, "stop_queue", "Stop main queue", true, None::<&str>)?;
    let limiter = CheckMenuItem::with_id(app, "limiter", "Speed limiter", true, settings.limiter_on(), None::<&str>)?;
    let drop_box = CheckMenuItem::with_id(app, "drop_box", "Drop box", true, settings.drop_target, None::<&str>)?;
    let updates = MenuItem::with_id(app, "updates", "Check for updates…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Namao", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[
        &show, &add, &PredefinedMenuItem::separator(app)?, &pause, &resume, &start_queue, &stop_queue,
        &PredefinedMenuItem::separator(app)?, &limiter, &drop_box, &updates,
        &PredefinedMenuItem::separator(app)?, &quit,
    ])?;
    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    let builder = TrayIconBuilder::with_id("main");
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(app.default_window_icon().cloned().unwrap_or(icon));
    builder
        .tooltip("Namao")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let app = app.clone();
            match event.id.as_ref() {
                "show" => show_main_window(&app),
                "add" => { show_main_window(&app); let _ = tauri::Emitter::emit(&app, "open-add-dialog", ()); }
                "quit" => app.exit(0),
                "updates" => { show_main_window(&app); let _ = tauri::Emitter::emit(&app, "check-updates", ()); }
                action @ ("pause_all" | "resume_all" | "limiter" | "drop_box" | "start_queue" | "stop_queue") => {
                    let action = action.to_string();
                    tauri::async_runtime::spawn(async move {
                        let Some(state) = app.try_state::<AppState>() else { return };
                        match action.as_str() {
                            "pause_all" => { let _ = crate::downloads::control_all(&state, "pause").await; }
                            "resume_all" => { let _ = crate::downloads::control_all(&state, "resume").await; }
                            "start_queue" => { let _ = crate::queues::start_queue(state.clone(), crate::queues::MAIN_QUEUE.into()); }
                            "stop_queue" => { let _ = crate::queues::stop_queue(state.clone(), crate::queues::MAIN_QUEUE.into()).await; }
                            "drop_box" => {
                                if let Ok(mut settings) = state.settings_snapshot() {
                                    settings.drop_target = !settings.drop_target;
                                    let _ = crate::state::apply_settings(&state, settings).await;
                                }
                            }
                            _ => {
                                if let Ok(mut settings) = state.settings_snapshot() {
                                    settings.speed_limiter_enabled = Some(!settings.limiter_on());
                                    let _ = crate::state::apply_settings(&state, settings).await;
                                }
                            }
                        }
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(TrayHandles { limiter, drop_box });
    Ok(())
}

pub fn refresh(app: &AppHandle, settings: &Settings) {
    if let Some(handles) = app.try_state::<TrayHandles>() {
        let _ = handles.limiter.set_checked(settings.limiter_on());
        let _ = handles.drop_box.set_checked(settings.drop_target);
    }
}

pub fn set_tooltip(app: &AppHandle, text: &str) {
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(text));
    }
}
