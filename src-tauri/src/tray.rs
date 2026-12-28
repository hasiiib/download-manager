//! System tray / menu-bar icon with quick controls.

use crate::{settings::Settings, state::{show_main_window, AppState}};
use std::{
    net::{SocketAddr, TcpStream},
    sync::{atomic::{AtomicU8, Ordering}, Mutex},
    time::Duration,
};
use tauri::{
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, Wry,
};

struct TrayHandles {
    limiter: CheckMenuItem<Wry>,
    drop_box: CheckMenuItem<Wry>,
    /// Every entry with its label, to announce the labels again on Linux.
    #[cfg(target_os = "linux")]
    labels: Vec<(tauri::menu::MenuItemKind<Wry>, String)>,
}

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
    let icon = Image::from_bytes(GLYPH)?;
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
                                    switch(&state, settings).await;
                                }
                            }
                            _ => {
                                if let Ok(mut settings) = state.settings_snapshot() {
                                    settings.speed_limiter_enabled = Some(!settings.limiter_on());
                                    switch(&state, settings).await;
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
    #[cfg(target_os = "linux")]
    let labels = {
        let mut labels = Vec::new();
        for item in menu.items()? {
            let text = match &item {
                tauri::menu::MenuItemKind::MenuItem(entry) => entry.text()?,
                tauri::menu::MenuItemKind::Check(entry) => entry.text()?,
                _ => continue,
            };
            labels.push((item, text));
        }
        labels
    };
    app.manage(TrayHandles {
        limiter,
        drop_box,
        #[cfg(target_os = "linux")]
        labels,
    });
    #[cfg(target_os = "linux")]
    keep_labels_fresh(app);
    Ok(())
}

/// The GNOME tray extension asks for the menu labels only once. When that
/// answer gets lost the menu stays blank, though its entries still work. Any
/// change to a label makes it read them all again the next time the menu
/// opens, so an invisible character is added and removed now and then.
#[cfg(target_os = "linux")]
fn keep_labels_fresh(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut marked = false;
        std::thread::sleep(Duration::from_secs(5));
        while let Some(handles) = app.try_state::<TrayHandles>() {
            marked = !marked;
            for (item, text) in &handles.labels {
                let text = label_text(text, marked);
                let _ = match item {
                    tauri::menu::MenuItemKind::MenuItem(entry) => entry.set_text(text),
                    tauri::menu::MenuItemKind::Check(entry) => entry.set_text(text),
                    _ => Ok(()),
                };
            }
            std::thread::sleep(Duration::from_secs(20));
        }
    });
}

/// The label, with a zero-width space at its end when `marked`.
#[cfg(target_os = "linux")]
fn label_text(text: &str, marked: bool) -> String {
    if marked { format!("{text}\u{200B}") } else { text.to_string() }
}

/// Apply a switch from the menu. The menu ticks itself when clicked, so the
/// tick goes back when the change could not be made.
async fn switch(state: &AppState, settings: Settings) {
    if let Err(error) = crate::state::apply_settings(state, settings).await {
        eprintln!("Tray switch failed: {error}");
        if let Ok(current) = state.settings_snapshot() { refresh(&state.app, &current); }
    }
}

pub fn refresh(app: &AppHandle, settings: &Settings) {
    if let Some(handles) = app.try_state::<TrayHandles>() {
        let _ = handles.limiter.set_checked(settings.limiter_on());
        let _ = handles.drop_box.set_checked(settings.drop_target);
    }
}

const GLYPH: &[u8] = include_bytes!("../icons/tray.png");
const UNKNOWN: u8 = 0;
const ONLINE: u8 = 1;
const OFFLINE: u8 = 2;
static CONNECTION: AtomicU8 = AtomicU8::new(UNKNOWN);
static TOOLTIP: Mutex<String> = Mutex::new(String::new());

pub fn set_tooltip(app: &AppHandle, text: &str) {
    if let Ok(mut current) = TOOLTIP.lock() { *current = text.to_string(); }
    show_tooltip(app);
}

fn show_tooltip(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else { return };
    let base = TOOLTIP.lock().map(|text| text.clone()).unwrap_or_default();
    let base = if base.is_empty() { "Namao".to_string() } else { base };
    let text = if CONNECTION.load(Ordering::Relaxed) == OFFLINE { format!("{base} · no internet") } else { base };
    let _ = tray.set_tooltip(Some(text));
}

/// Watches the internet connection and paints the tray icon green while it
/// works and red while it is down.
pub fn watch_connection(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        let state = if online() { ONLINE } else { OFFLINE };
        if CONNECTION.swap(state, Ordering::Relaxed) != state {
            if let (Some(tray), Ok(icon)) = (app.tray_by_id("main"), status_icon(state == ONLINE)) {
                // Drawn as is, not as a menu-bar template, so the colour shows.
                let _ = tray.set_icon(Some(icon));
            }
            show_tooltip(&app);
            let _ = tauri::Emitter::emit(&app, "connection", state == ONLINE);
        }
        // Look again sooner while offline, so green comes back quickly.
        std::thread::sleep(Duration::from_secs(if state == ONLINE { 10 } else { 4 }));
    });
}

/// True when one of a few well-known public servers answers. Raw addresses,
/// so a broken DNS server alone does not count as being offline.
fn online() -> bool {
    const HOSTS: [&str; 4] = ["1.1.1.1:443", "8.8.8.8:443", "9.9.9.9:443", "208.67.222.222:443"];
    HOSTS.iter().filter_map(|host| host.parse::<SocketAddr>().ok())
        .any(|address| TcpStream::connect_timeout(&address, Duration::from_millis(2500)).is_ok())
}

/// The tray glyph in the status colour. In the macOS menu bar it is the glyph
/// alone; elsewhere a rounded badge like the app icon, with the glyph in white.
fn status_icon(online: bool) -> tauri::Result<Image<'static>> {
    let (r, g, b) = if online { (0x17, 0xB9, 0x78) } else { (0xE5, 0x48, 0x4D) };
    let glyph = Image::from_bytes(GLYPH)?;
    Ok(if cfg!(target_os = "macos") { tint(&glyph, (r, g, b)) } else { badge(&glyph, (r, g, b), 64) })
}

fn tint(glyph: &Image<'_>, (r, g, b): (u8, u8, u8)) -> Image<'static> {
    let rgba = glyph.rgba().as_chunks::<4>().0.iter().flat_map(|pixel| [r, g, b, pixel[3]]).collect();
    Image::new_owned(rgba, glyph.width(), glyph.height())
}

fn badge(glyph: &Image<'_>, (r, g, b): (u8, u8, u8), size: u32) -> Image<'static> {
    let (gw, gh) = (glyph.width() as f32, glyph.height() as f32);
    let alpha_at = |x: f32, y: f32| -> f32 {
        // Bilinear sample of the glyph's alpha, centred in the badge.
        let (x, y) = (x - (size as f32 - gw) / 2.0 - 0.5, y - (size as f32 - gh) / 2.0 - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let pick = |px: f32, py: f32| -> f32 {
            if px < 0.0 || py < 0.0 || px >= gw || py >= gh { return 0.0; }
            glyph.rgba()[((py as u32 * glyph.width() + px as u32) * 4 + 3) as usize] as f32 / 255.0
        };
        let (fx, fy) = (x - x0, y - y0);
        pick(x0, y0) * (1.0 - fx) * (1.0 - fy) + pick(x0 + 1.0, y0) * fx * (1.0 - fy)
            + pick(x0, y0 + 1.0) * (1.0 - fx) * fy + pick(x0 + 1.0, y0 + 1.0) * fx * fy
    };
    let (inset, radius) = (1.0, size as f32 * 0.22);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Coverage of the rounded square, softened over one pixel at the edge.
            let (lo, hi) = (inset + radius, size as f32 - inset - radius);
            let (dx, dy) = ((lo - px).max(px - hi).max(0.0), (lo - py).max(py - hi).max(0.0));
            let fill = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let white = alpha_at(px, py);
            let mix = |channel: u8| (channel as f32 * (1.0 - white) + 255.0 * white).round() as u8;
            rgba.extend_from_slice(&[mix(r), mix(g), mix(b), (fill * 255.0).round() as u8]);
        }
    }
    Image::new_owned(rgba, size, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_refreshed_label_differs_but_looks_the_same() {
        let marked = label_text("Show Namao", true);
        assert_ne!(marked, "Show Namao");
        assert_eq!(marked.trim_end_matches('\u{200B}'), "Show Namao");
        assert_eq!(label_text("Show Namao", false), "Show Namao");
    }

    #[test]
    fn the_tray_icon_takes_the_connection_colour() {
        let green = status_icon(true).unwrap();
        let red = status_icon(false).unwrap();
        let tinted = |image: &Image<'_>, colour: [u8; 3]| image.rgba().as_chunks::<4>().0.iter()
            .filter(|pixel| pixel[3] > 200).all(|pixel| pixel[..3] == colour || pixel[..3] == [255, 255, 255]
                || cfg!(not(target_os = "macos")));
        assert!(tinted(&green, [0x17, 0xB9, 0x78]));
        assert!(tinted(&red, [0xE5, 0x48, 0x4D]));
        let glyph = Image::from_bytes(GLYPH).unwrap();
        let badge = badge(&glyph, (0xE5, 0x48, 0x4D), 64);
        assert_eq!((badge.width(), badge.height()), (64, 64));
        let at = |x: u32, y: u32| &badge.rgba()[((y * 64 + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0)[3], 0, "the corner is rounded off");
        assert_eq!(at(6, 32), &[0xE5, 0x48, 0x4D, 255], "the edge is the status colour");
        assert!(badge.rgba().as_chunks::<4>().0.contains(&[255, 255, 255, 255]), "the glyph is white");
    }
}
