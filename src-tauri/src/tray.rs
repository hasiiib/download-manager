//! System tray / menu-bar icon with quick controls.

use crate::{connection, settings::Settings, state::{show_main_window, AppState}};
use std::{
    sync::{atomic::{AtomicBool, Ordering}, Mutex, OnceLock},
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
    let builder = builder.icon(tint(&icon, GREY));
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
type Colour = (u8, u8, u8);
const WHITE: Colour = (0xFF, 0xFF, 0xFF);
const GREEN: Colour = (0x17, 0xB9, 0x78);
const YELLOW: Colour = (0xFF, 0xB8, 0x00);
const RED: Colour = (0xE5, 0x48, 0x4D);
/// Shown until the first look at the connection. Readable on light and dark bars.
#[cfg(not(target_os = "macos"))]
const GREY: Colour = (0x8E, 0x8E, 0x93);

static RUNNING: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
static PAINTER: OnceLock<std::thread::Thread> = OnceLock::new();
static TOOLTIP: Mutex<String> = Mutex::new(String::new());

pub fn set_tooltip(app: &AppHandle, text: &str) {
    if let Ok(mut current) = TOOLTIP.lock() { *current = text.to_string(); }
    show_tooltip(app);
}

fn show_tooltip(app: &AppHandle) {
    let Some(tray) = app.tray_by_id("main") else { return };
    let base = TOOLTIP.lock().map(|text| text.clone()).unwrap_or_default();
    let base = if base.is_empty() { "Namao".to_string() } else { base };
    let text = if connection::is_online() == Some(false) { format!("{base} · no internet") } else { base };
    let _ = tray.set_tooltip(Some(text));
}

pub fn connection_changed(app: &AppHandle) {
    repaint();
    show_tooltip(app);
}

/// `pending`: something is paused or waiting its turn.
pub fn set_activity(running: bool, pending: bool) {
    let changed = RUNNING.swap(running, Ordering::AcqRel) != running;
    if PENDING.swap(pending, Ordering::AcqRel) != pending || changed { repaint(); }
}

fn repaint() {
    if let Some(painter) = PAINTER.get() { painter.unpark(); }
}

/// What the tray icon shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// The arrow falls into the tray, turning from white to green.
    Downloading,
    /// Something is paused or waiting: still, with a yellow glow.
    Pending,
    /// Nothing to do: still and green.
    Idle,
    /// No internet: still, with a red glow.
    Offline,
}

impl Look {
    fn now() -> Option<Self> {
        Some(Self::of(connection::is_online()?, RUNNING.load(Ordering::Acquire), PENDING.load(Ordering::Acquire)))
    }

    fn of(online: bool, running: bool, pending: bool) -> Self {
        match (online, running, pending) {
            (false, ..) => Self::Offline,
            (_, true, _) => Self::Downloading,
            (_, _, true) => Self::Pending,
            _ => Self::Idle,
        }
    }

    /// One round of the animation and how long each picture stays. On Linux
    /// every picture makes the desktop redraw its bar, so there are fewer.
    fn frames(self) -> tauri::Result<(Vec<Image<'static>>, Duration)> {
        let glyph = Image::from_bytes(GLYPH)?;
        let linux = cfg!(target_os = "linux");
        let glow = |colour| {
            let steps = if linux { 6 } else { 24 };
            let frames = (0..steps).map(|step| {
                let turn = step as f32 / steps as f32 * std::f32::consts::TAU;
                glowing(&glyph, colour, (1.0 - turn.cos()) / 2.0)
            }).collect();
            (frames, Duration::from_millis(if linux { 500 } else { 100 }))
        };
        Ok(match self {
            Self::Downloading => {
                let frames = (0..PERIOD).step_by(if linux { 4 } else { 2 }).map(|shift| falling(&glyph, shift)).collect();
                (frames, Duration::from_millis(if linux { 200 } else { 80 }))
            }
            Self::Pending => glow(YELLOW),
            Self::Idle => (vec![tint(&glyph, GREEN)], Duration::MAX),
            Self::Offline => glow(RED),
        })
    }
}

/// Paints the tray icon from now on. Sleeps while the picture stands still.
pub fn animate(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let _ = PAINTER.set(std::thread::current());
        loop {
            let Some(look) = Look::now() else { std::thread::park(); continue };
            let Ok((frames, pace)) = look.frames() else { return };
            let moves = frames.len() > 1;
            let shown = moves && has_tray_host();
            for frame in frames.into_iter().cycle() {
                if Look::now() != Some(look) { break; }
                let Some(tray) = app.tray_by_id("main") else { return };
                // Drawn as is, not as a menu-bar template, so the colour shows.
                let _ = tray.set_icon(Some(frame));
                if shown { std::thread::park_timeout(pace); continue; }
                // Nobody to animate for yet; look again later.
                if moves { std::thread::park_timeout(Duration::from_secs(30)); break; }
                while Look::now() == Some(look) { std::thread::park(); }
            }
        }
    });
}

/// Without the desktop's tray service (GNOME without its extension) the icon
/// is hidden or an old-style one, and every new picture fills the log with
/// warnings. It stands still there.
#[cfg(target_os = "linux")]
fn has_tray_host() -> bool {
    use gtk::{gio, glib::prelude::ToVariant};
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .and_then(|bus| bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner",
            Some(&("org.kde.StatusNotifierWatcher",).to_variant()), None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE))
        .ok().and_then(|answer| answer.get::<(bool,)>()).is_some_and(|(owned,)| owned)
}

#[cfg(not(target_os = "linux"))]
fn has_tray_host() -> bool { true }

/// The arrow moves inside these rows of the glyph; the tray line is below them.
const ARROW_ROWS: u32 = 34;
/// Rows from one arrow to the next one behind it.
const PERIOD: u32 = 36;

fn blend(from: Colour, to: Colour, part: f32) -> Colour {
    let mix = |from: u8, to: u8| (from as f32 + (to as f32 - from as f32) * part.clamp(0.0, 1.0)).round() as u8;
    (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2))
}

/// The arrow `shift` rows further down, with the next one coming in above it.
fn falling(glyph: &Image<'_>, shift: u32) -> Image<'static> {
    let (width, height) = (glyph.width(), glyph.height());
    let source = glyph.rgba().as_chunks::<4>().0;
    let alpha = |x: u32, y: u32| source[(y * width + x) as usize][3];
    let mut rgba = Vec::with_capacity(source.len() * 4);
    for y in 0..height {
        let (r, g, b) = if y < ARROW_ROWS { blend(WHITE, GREEN, y as f32 / (ARROW_ROWS - 6) as f32) } else { GREEN };
        for x in 0..width {
            let a = if y >= ARROW_ROWS { alpha(x, y) } else {
                let arrow = |row: Option<u32>| row.filter(|row| *row < ARROW_ROWS).map_or(0, |row| alpha(x, row));
                arrow(y.checked_sub(shift)).max(arrow((y + PERIOD).checked_sub(shift)))
            };
            rgba.extend([r, g, b, a]);
        }
    }
    Image::new_owned(rgba, width, height)
}

/// The glyph in `colour` with light around it; `strength` goes from 0 to 1.
fn glowing(glyph: &Image<'_>, colour: Colour, strength: f32) -> Image<'static> {
    const REACH: i32 = 5;
    let (width, height) = (glyph.width() as i32, glyph.height() as i32);
    let source = glyph.rgba().as_chunks::<4>().0;
    let (r, g, b) = blend(colour, WHITE, 0.1 * strength);
    let mut rgba = Vec::with_capacity(source.len() * 4);
    for y in 0..height {
        for x in 0..width {
            let mut halo = 0.0f32;
            for dy in -REACH..=REACH {
                for dx in -REACH..=REACH {
                    let (px, py) = (x + dx, y + dy);
                    if px < 0 || py < 0 || px >= width || py >= height { continue; }
                    let fade = 1.0 - ((dx * dx + dy * dy) as f32).sqrt() / (REACH + 1) as f32;
                    if fade > 0.0 { halo = halo.max(fade * source[(py * width + px) as usize][3] as f32); }
                }
            }
            let own = source[(y * width + x) as usize][3];
            rgba.extend([r, g, b, own.max((halo * 0.6 * strength) as u8)]);
        }
    }
    Image::new_owned(rgba, glyph.width(), glyph.height())
}

fn tint(glyph: &Image<'_>, (r, g, b): Colour) -> Image<'static> {
    let rgba = glyph.rgba().as_chunks::<4>().0.iter().flat_map(|pixel| [r, g, b, pixel[3]]).collect();
    Image::new_owned(rgba, glyph.width(), glyph.height())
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
    fn the_tray_icon_follows_the_downloads() {
        assert_eq!(Look::of(true, true, true), Look::Downloading);
        assert_eq!(Look::of(true, false, true), Look::Pending);
        assert_eq!(Look::of(true, false, false), Look::Idle);
        assert_eq!(Look::of(false, true, true), Look::Offline);
        assert_eq!(Look::Idle.frames().unwrap().0.len(), 1, "nothing moves while idle");
    }

    #[test]
    fn the_arrow_falls_from_white_to_green() {
        let glyph = Image::from_bytes(GLYPH).unwrap();
        let pixels = |image: &Image<'_>| image.rgba().as_chunks::<4>().0.to_vec();
        let width = glyph.width() as usize;
        let still = pixels(&falling(&glyph, 0));
        assert!(still.iter().zip(pixels(&glyph)).all(|(pixel, shape)| pixel[3] == shape[3]), "starts as the plain glyph");
        assert_eq!(still[0][..3], [0xFF; 3]);
        assert_eq!(still[width * 30][..3], [0x17, 0xB9, 0x78]);
        let moved = pixels(&falling(&glyph, 8));
        assert_eq!(moved[width * 12..width * 30].iter().map(|pixel| pixel[3]).collect::<Vec<_>>(),
            still[width * 4..width * 22].iter().map(|pixel| pixel[3]).collect::<Vec<_>>());
        // The tray line stays where it is.
        assert_eq!(moved[width * 34..], still[width * 34..]);
    }

    #[test]
    fn a_glow_adds_light_but_no_background() {
        let glyph = Image::from_bytes(GLYPH).unwrap();
        let alpha = |image: Image<'_>| image.rgba().as_chunks::<4>().0.iter().map(|pixel| pixel[3] as u32).collect::<Vec<_>>();
        let (shape, dark, bright) = (alpha(tint(&glyph, RED)), alpha(glowing(&glyph, RED, 0.0)), alpha(glowing(&glyph, RED, 1.0)));
        assert_eq!(shape, dark);
        assert!(bright.iter().sum::<u32>() > dark.iter().sum::<u32>());
        assert_eq!(bright[0], 0, "the corner is clear");
    }
}
