//! Setting up the bundled browser extension: a copy in the home folder that
//! browsers can load, and knowing whether it has connected.

use crate::{state::AppState, util::{self, find_executable, hidden_command, unix_now}};
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, process::Stdio};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

pub const CONTACT_FILE: &str = "extension.json";

/// The last time the extension talked to Namao.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Contact { pub version: String, pub browser: String, pub last_seen: u64 }

/// The header looks like `extension/1.1.0 firefox`; older ones only say `extension`.
fn parse_client(header: &str) -> (String, String) {
    let (client, browser) = header.split_once(' ').unwrap_or((header, ""));
    let version = client.split_once('/').map(|(_, version)| version).unwrap_or_default();
    (util::clean_text(version, 20), util::clean_text(browser, 20))
}

/// Called for every request from the extension.
pub fn seen(state: &AppState, header: &str) {
    let (version, browser) = parse_client(header);
    let Ok(mut contact) = state.extension.lock() else { return };
    let changed = contact.last_seen == 0 || contact.version != version || contact.browser != browser;
    *contact = Contact { version, browser, last_seen: unix_now() };
    if changed { let _ = util::save_json(&state.data_dir.join(CONTACT_FILE), &*contact); }
    let _ = state.app.emit("extension-seen", &*contact);
}

#[tauri::command]
pub fn extension_status(state: State<'_, AppState>) -> Result<Contact, String> {
    state.extension.lock().map(|contact| contact.clone()).map_err(|e| e.to_string())
}

/// `chromium` or `firefox`, and the name of its folder. Browsers installed as
/// snaps can't read hidden folders, so the copy lives in plain sight.
fn folder_for(kind: &str) -> Result<PathBuf, String> {
    let name = match kind { "chromium" => "Chrome", "firefox" => "Firefox", _ => return Err("Choose a browser".into()) };
    Ok(util::home().join("Namao Extension").join(name))
}

fn install_copy(app: &AppHandle, kind: &str) -> Result<PathBuf, String> {
    let target = folder_for(kind)?;
    let source = app.path().resolve(format!("browser-extension/{kind}"), tauri::path::BaseDirectory::Resource).map_err(|e| e.to_string())?;
    if !source.is_dir() { return Err("The browser extension is not included in this build".into()); }
    copy_dir(&source, &target).map_err(|error| format!("Could not save the extension: {error}"))?;
    Ok(target)
}

/// Save the extension where the browser can load it and return the folder.
#[tauri::command]
pub async fn prepare_extension(app: AppHandle, kind: String) -> Result<String, String> {
    install_copy(&app, &kind).map(|path| path.to_string_lossy().into_owned())
}

/// The add-on signed by Mozilla, which Firefox installs for good. Builds made
/// without a signing key don't have it.
const ADDON_RESOURCE: &str = "browser-extension/firefox/namao-firefox.xpi";

fn save_addon(app: &AppHandle) -> Result<Option<PathBuf>, String> {
    let source = app.path().resolve(ADDON_RESOURCE, tauri::path::BaseDirectory::Resource).map_err(|e| e.to_string())?;
    if !source.is_file() { return Ok(None); }
    let target = util::home().join("Namao Extension").join("Namao for Firefox.xpi");
    std::fs::create_dir_all(util::home().join("Namao Extension")).and_then(|()| std::fs::copy(&source, &target))
        .map_err(|error| format!("Could not save the extension: {error}"))?;
    Ok(Some(target))
}

/// Save the signed Firefox add-on where the browser can read it and return its path, if this build has one.
#[tauri::command]
pub async fn prepare_firefox_addon(app: AppHandle) -> Result<Option<String>, String> {
    Ok(save_addon(&app)?.map(|path| path.to_string_lossy().into_owned()))
}

/// Open the signed add-on in Firefox, which then asks to install it.
#[tauri::command]
pub async fn open_firefox_addon(app: AppHandle) -> Result<(), String> {
    let addon = save_addon(&app)?.ok_or("This build has no signed Firefox add-on")?;
    open_in_browser("firefox", addon.as_os_str())
}

/// After an update, renew the copies people already use. Browsers read the
/// new files the next time they start.
pub fn refresh_installed(app: &AppHandle) {
    for kind in ["chromium", "firefox"] {
        let Ok(folder) = folder_for(kind) else { continue };
        let Ok(manifest) = std::fs::read(folder.join("manifest.json")) else { continue };
        let version = serde_json::from_slice::<serde_json::Value>(&manifest).ok()
            .and_then(|value| value.get("version").and_then(|version| version.as_str()).map(str::to_string));
        if version.as_deref() == Some(env!("CARGO_PKG_VERSION")) { continue; }
        if let Err(error) = install_copy(app, kind) { eprintln!("{error}"); }
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        // The signed add-on is saved on its own.
        if target.extension().is_some_and(|ext| ext == "xpi") { continue; }
        if entry.file_type()?.is_dir() { copy_dir(&entry.path(), &target)?; } else { std::fs::copy(entry.path(), target)?; }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Browser { pub id: &'static str, pub name: &'static str, pub kind: &'static str }

struct Known { browser: Browser, linux: &'static [&'static str], mac: &'static str, windows: &'static str }

const fn known(id: &'static str, name: &'static str, kind: &'static str, linux: &'static [&'static str], mac: &'static str, windows: &'static str) -> Known {
    Known { browser: Browser { id, name, kind }, linux, mac, windows }
}

const KNOWN: [Known; 7] = [
    known("chrome", "Chrome", "chromium", &["google-chrome", "google-chrome-stable"], "Google Chrome", "Google\\Chrome\\Application\\chrome.exe"),
    known("edge", "Edge", "chromium", &["microsoft-edge", "microsoft-edge-stable"], "Microsoft Edge", "Microsoft\\Edge\\Application\\msedge.exe"),
    known("brave", "Brave", "chromium", &["brave-browser", "brave", "brave-browser-stable"], "Brave Browser", "BraveSoftware\\Brave-Browser\\Application\\brave.exe"),
    known("vivaldi", "Vivaldi", "chromium", &["vivaldi", "vivaldi-stable", "vivaldi.vivaldi-stable"], "Vivaldi", "Vivaldi\\Application\\vivaldi.exe"),
    known("opera", "Opera", "chromium", &["opera", "opera-stable"], "Opera", "Programs\\Opera\\opera.exe"),
    known("chromium", "Chromium", "chromium", &["chromium", "chromium-browser"], "Chromium", "Chromium\\Application\\chrome.exe"),
    known("firefox", "Firefox", "firefox", &["firefox"], "Firefox", "Mozilla Firefox\\firefox.exe"),
];

fn locate(entry: &Known) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return [PathBuf::from("/Applications"), util::home().join("Applications")].into_iter()
            .map(|dir| dir.join(format!("{}.app", entry.mac))).find(|path| path.is_dir());
    }
    if cfg!(windows) {
        return ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os)
            .map(|dir| PathBuf::from(dir).join(entry.windows)).find(|path| path.is_file())
            .or_else(|| locate_elsewhere(entry));
    }
    entry.linux.iter().find_map(|name| find_executable(name))
}

/// Browsers in another folder or on another drive register where they are;
/// ones from the Microsoft Store only leave a link to start them.
#[cfg(windows)]
fn locate_elsewhere(entry: &Known) -> Option<PathBuf> {
    // Chromium has the same file name as Chrome and would be mistaken for it.
    if entry.browser.id == "chromium" { return None; }
    let file = Path::new(entry.windows).file_name()?;
    let key = format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{}", file.to_string_lossy());
    [windows_registry::CURRENT_USER, windows_registry::LOCAL_MACHINE].iter()
        .filter_map(|root| root.open(&key).and_then(|key| key.get_string("")).ok())
        .map(|path| PathBuf::from(path.trim_matches('"'))).find(|path| path.is_file())
        .or_else(|| {
            let link = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Microsoft\\WindowsApps").join(file);
            // The link has no content, so only its presence can be checked.
            link.symlink_metadata().is_ok().then_some(link)
        })
}

#[cfg(not(windows))]
fn locate_elsewhere(_: &Known) -> Option<PathBuf> { None }

#[tauri::command]
pub fn installed_browsers() -> Vec<Browser> {
    KNOWN.iter().filter(|entry| locate(entry).is_some()).map(|entry| entry.browser.clone()).collect()
}

/// Open the browser on its extensions page. Some browsers refuse that address
/// from outside and show a new tab instead, so the window also offers it to copy.
#[tauri::command]
pub fn open_extensions_page(id: String) -> Result<(), String> {
    open_in_browser(&id, if id == "firefox" { "about:debugging#/runtime/this-firefox" } else { "chrome://extensions" }.as_ref())
}

/// Open the browser's extensions page together with the small helper window,
/// from which the extension is dragged onto that page. Chrome opens a new tab
/// instead of the page, so the address is ready to paste there.
#[tauri::command]
pub async fn start_extension_setup(app: AppHandle, id: String) -> Result<(), String> {
    install_copy(&app, "chromium")?;
    if let Err(error) = app.clipboard().write_text("chrome://extensions") { eprintln!("Clipboard unavailable: {error}"); }
    open_extensions_page(id)?;
    crate::desktop::show_setup_window(&app);
    Ok(())
}

fn open_in_browser(id: &str, page: &std::ffi::OsStr) -> Result<(), String> {
    let entry = KNOWN.iter().find(|entry| entry.browser.id == id).ok_or("Choose a browser")?;
    let path = locate(entry).ok_or_else(|| format!("{} was not found", entry.browser.name))?;
    let mut command = if cfg!(target_os = "macos") {
        let mut command = hidden_command("/usr/bin/open");
        command.arg("-a").arg(&path).arg(page);
        command
    } else {
        let mut command = hidden_command(&path);
        command.arg(page);
        command
    };
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|error| format!("Could not open {}: {error}", entry.browser.name))?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_header_names_version_and_browser() {
        assert_eq!(parse_client("extension/1.1.0 firefox"), ("1.1.0".into(), "firefox".into()));
        assert_eq!(parse_client("extension"), (String::new(), String::new()));
    }

    #[test]
    fn extension_folders_are_visible_and_fixed() {
        assert!(folder_for("chromium").unwrap().ends_with("Namao Extension/Chrome"));
        assert!(folder_for("../etc").is_err());
    }
}
