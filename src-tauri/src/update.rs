//! Update checks against the project's GitHub releases.

use crate::state::AppState;
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;
use tauri::State;

/// Where releases are published.
pub const REPOSITORY: &str = "hasiiib/download-manager";

#[derive(Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub current: String,
    pub version: String,
    pub notes: String,
    pub page_url: String,
    pub asset_url: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub published_at: String,
    /// The installer can replace this copy and reopen Namao without questions.
    pub installs_itself: bool,
    /// SHA-256 of the installer as GitHub reports it, for checking the download.
    pub sha256: String,
}

/// `1.2.10` → [1, 2, 10]. Pre-release suffixes (`-beta.1`) are ignored.
pub fn parse_version(value: &str) -> Option<[u64; 3]> {
    let core = value.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    let version = [parts.next()??, parts.next().unwrap_or(Some(0))?, parts.next().unwrap_or(Some(0))?];
    Some(version)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((parse_version(candidate), parse_version(current)), (Some(a), Some(b)) if a > b)
}

/// Pick the installer for this system from the release's file names.
pub fn pick_asset<'a>(names: &[&'a str], os: &str, arch: &str, has_dpkg: bool) -> Option<&'a str> {
    let lower = |name: &&str| name.to_ascii_lowercase();
    let arch_words: &[&str] = match arch { "aarch64" => &["aarch64", "arm64"], _ => &["x64", "x86_64", "amd64"] };
    let matches_arch = |name: &str| arch_words.iter().any(|word| name.contains(word));
    let find = |suffixes: &[&str], prefer: &dyn Fn(&str) -> bool| -> Option<&'a str> {
        let candidates: Vec<&'a str> = names.iter().copied().filter(|name| suffixes.iter().any(|suffix| lower(name).ends_with(suffix))).collect();
        candidates.iter().copied().find(|name| prefer(&lower(name))).or_else(|| candidates.first().copied())
    };
    match os {
        "macos" => find(&[".dmg"], &|name| name.contains("universal") || matches_arch(name)),
        "windows" => find(&["-setup.exe"], &matches_arch).or_else(|| find(&[".msi"], &matches_arch)),
        "linux" if has_dpkg => find(&[".deb"], &matches_arch),
        "linux" => find(&[".rpm"], &matches_arch),
        _ => None,
    }
}

#[tauri::command]
pub async fn check_for_update(state: State<'_, AppState>) -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let settings = state.settings_snapshot()?;
    let client = crate::downloads::http_client(&settings, Duration::from_secs(20))?;
    let response = client.get(format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("Namao/{current}"))
        .send().await.map_err(|error| format!("Could not reach GitHub: {error}"))?;
    if response.status().as_u16() == 404 { return Ok(UpdateInfo { current, ..Default::default() }); }
    if !response.status().is_success() { return Err(format!("GitHub answered {}", response.status())); }
    let release: Value = response.json().await.map_err(|error| format!("Unexpected answer from GitHub: {error}"))?;
    let tag = release.get("tag_name").and_then(Value::as_str).unwrap_or_default();
    let assets: Vec<&Value> = release.get("assets").and_then(Value::as_array).into_iter().flatten().collect();
    let names: Vec<&str> = assets.iter().filter_map(|asset| asset.get("name").and_then(Value::as_str)).collect();
    let has_dpkg = crate::util::find_executable("dpkg").is_some();
    let asset_name = pick_asset(&names, std::env::consts::OS, std::env::consts::ARCH, has_dpkg).unwrap_or_default().to_string();
    let asset = assets.iter().find(|asset| asset.get("name").and_then(Value::as_str) == Some(asset_name.as_str()));
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(UpdateInfo {
        available: is_newer(tag, &current),
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        current,
        notes: crate::util::clean_text(&text(release.get("body")), 4000),
        page_url: text(release.get("html_url")),
        asset_url: text(asset.and_then(|asset| asset.get("browser_download_url"))),
        asset_size: asset.and_then(|asset| asset.get("size")).and_then(Value::as_u64).unwrap_or(0),
        asset_name,
        published_at: text(release.get("published_at")),
        installs_itself: cfg!(any(target_os = "macos", target_os = "windows")),
        sha256: asset.and_then(|asset| asset.get("digest")).and_then(Value::as_str)
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|hex| hex.len() == 64 && hex.chars().all(|ch| ch.is_ascii_hexdigit()))
            .unwrap_or_default().to_ascii_lowercase(),
    })
}

/// Get the downloaded update ready to install: check it opens, and on macOS
/// copy the new app out of the disk image. Installing then only needs a restart.
#[tauri::command]
pub async fn prepare_update(state: State<'_, AppState>, gid: String) -> Result<(), String> {
    let path = state.downloads.lock().map_err(|e| e.to_string())?.get(&gid)
        .and_then(crate::downloads::primary_path).ok_or("The update has not finished downloading")?;
    if !path.is_file() { return Err("The downloaded update is missing. Download it again.".into()); }
    #[cfg(target_os = "macos")]
    let path = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dmg")) {
        tauri::async_runtime::spawn_blocking(move || stage_from_disk_image(&path)).await.map_err(|e| e.to_string())??
    } else { path };
    *state.staged_update.lock().map_err(|e| e.to_string())? = Some(path);
    Ok(())
}

/// Restart into the prepared update.
#[tauri::command]
pub async fn apply_update(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let staged = state.staged_update.lock().map_err(|e| e.to_string())?.take().ok_or("No update is ready to install")?;
    if let Err(error) = launch_install(&state.data_dir, &staged, true) {
        // Keep it, so it can be tried again or installed when Namao quits.
        *state.staged_update.lock().map_err(|e| e.to_string())? = Some(staged);
        return Err(error);
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(if cfg!(target_os = "macos") { 300 } else { 1500 })).await;
        app.exit(0);
    });
    Ok(())
}

/// A prepared update that was not applied installs when Namao quits.
pub fn install_on_exit(state: &AppState) {
    let staged = state.staged_update.lock().ok().and_then(|mut staged| staged.take());
    // Linux packages need the software installer and a password, which would be odd at quit.
    if let Some(staged) = staged.filter(|_| cfg!(any(target_os = "macos", target_os = "windows"))) {
        if let Err(error) = launch_install(&state.data_dir, &staged, false) { eprintln!("Update not installed: {error}"); }
    }
}

/// Delete the installers of versions that are already running. Only the ones
/// Namao fetched for an update, which are always checked against a checksum.
pub fn remove_old_installers(state: &AppState) {
    let gids: Vec<String> = state.downloads.lock().map(|entries| entries.values()
        .filter(|item| item.status == "complete" && !item.options.checksum.is_empty() && is_old_installer(&item.source, env!("CARGO_PKG_VERSION")))
        .map(|item| item.gid.clone()).collect()).unwrap_or_default();
    if gids.is_empty() { return; }
    if let Ok(mut entries) = state.downloads.lock() {
        if let Err(error) = crate::downloads::forget_entries(&mut entries, &gids, &state.history_path(), true) { eprintln!("Old installer not deleted: {error}"); }
    }
    state.notify_downloads_changed();
}

fn is_old_installer(source: &str, current: &str) -> bool {
    source.strip_prefix(&format!("https://github.com/{REPOSITORY}/releases/download/"))
        .and_then(|rest| rest.split('/').next()).and_then(parse_version)
        .is_some_and(|version| parse_version(current).is_some_and(|current| version <= current))
}

/// Start replacing this copy of Namao with `staged`. It runs once Namao has
/// quit, and with `relaunch` opens the new version afterwards.
fn launch_install(data_dir: &std::path::Path, staged: &std::path::Path, relaunch: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if staged.extension().is_some_and(|ext| ext == "app") {
        let script = swap_script(std::process::id(), &current_bundle()?, staged, &data_dir.join("update.log"), relaunch);
        std::process::Command::new("/bin/sh").args(["-c", &script]).spawn().map_err(|e| format!("Could not start the update: {e}"))?;
        return Ok(());
    }
    let _ = data_dir;
    #[cfg(target_os = "windows")]
    {
        // Passive mode shows only a progress bar; /R reopens Namao afterwards.
        let is = |ext: &str| staged.extension().is_some_and(|value| value.eq_ignore_ascii_case(ext));
        let mut command = if is("msi") {
            let mut command = std::process::Command::new("msiexec");
            command.arg("/i").arg(staged).arg("/passive");
            command
        } else {
            let mut command = std::process::Command::new(staged);
            command.arg("/P");
            if relaunch { command.arg("/R"); }
            command
        };
        command.spawn().map_err(|error| format!("Could not start the installer: {error}"))?;
        return Ok(());
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = relaunch;
        crate::platform::open_path(staged)
    }
}

/// The app bundle to replace (usually /Applications/Namao.app).
#[cfg(target_os = "macos")]
fn current_bundle() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let current = exe.ancestors().find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(std::path::Path::to_path_buf).ok_or("Namao is not running from an app bundle")?;
    Ok(if current.to_string_lossy().contains("/AppTranslocation/") || current.starts_with("/Volumes") {
        std::path::PathBuf::from("/Applications/Namao.app")
    } else { current })
}

/// Copy the new app out of the disk image into a private folder and check it.
#[cfg(target_os = "macos")]
fn stage_from_disk_image(dmg: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::process::Command;
    let output = Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen"]).arg(dmg)
        .output().map_err(|e| format!("Could not open the update: {e}"))?;
    if !output.status.success() { return Err("The downloaded update is damaged. Download it again.".into()); }
    let mount = String::from_utf8_lossy(&output.stdout).lines()
        .filter_map(|line| line.split('\t').next_back()).map(str::trim)
        .find(|field| field.starts_with("/Volumes/")).map(std::path::PathBuf::from)
        .ok_or("Could not find the opened update")?;
    let staging = std::env::temp_dir().join("namao-update");
    let _ = std::fs::remove_dir_all(&staging);
    let staged = staging.join("Namao.app");
    let copied = std::fs::read_dir(&mount).ok().into_iter().flatten().filter_map(Result::ok).map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| "The update does not contain Namao.app".to_string())
        .and_then(|app| {
            std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
            let status = Command::new("/usr/bin/ditto").arg(&app).arg(&staged).status().map_err(|e| e.to_string())?;
            if status.success() { Ok(()) } else { Err("Could not copy the update".to_string()) }
        });
    let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(&mount).status();
    copied?;
    let executable = staged.join("Contents/MacOS/namao");
    if !executable.is_file() || !staged.join("Contents/Info.plist").is_file() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("The update is incomplete. Download it again.".into());
    }
    Ok(staged)
}

/// Shell script that waits for `pid` to quit, then puts `staged` in place of
/// `target`. The new copy is placed next to the old one first and then
/// swapped in by renaming, so a failure never leaves a half-copied app; if
/// that isn't allowed it asks for an administrator. Everything is logged.
#[cfg(target_os = "macos")]
fn swap_script(pid: u32, target: &std::path::Path, staged: &std::path::Path, log: &std::path::Path, relaunch: bool) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let path = |path: &std::path::Path| quote(&path.to_string_lossy());
    let parent = target.parent().unwrap_or(std::path::Path::new("/Applications"));
    let fresh = parent.join(format!(".Namao-update-{pid}.app"));
    let old = parent.join(format!(".Namao-old-{pid}.app"));
    let elevated_swap = format!("rm -rf {t} && /usr/bin/ditto {s} {t}", t = path(target), s = path(staged));
    let elevated = format!("do shell script \"{}\" with administrator privileges", elevated_swap.replace('\\', "\\\\").replace('"', "\\\""));
    let staging = staged.parent().unwrap_or(staged);
    format!(
        "exec >>{log} 2>&1\n\
         echo \"== $(date '+%Y-%m-%d %H:%M:%S') updating {t_display}\"\n\
         while kill -0 {pid} 2>/dev/null; do sleep 0.2; done\n\
         rm -rf {fresh} {old}\n\
         if /usr/bin/ditto {staged} {fresh} && mv {target} {old} && mv {fresh} {target}; then\n\
         \x20 echo installed; rm -rf {old}\n\
         else\n\
         \x20 echo 'could not replace it directly, asking for permission'\n\
         \x20 [ -e {target} ] || mv {old} {target}\n\
         \x20 rm -rf {fresh}\n\
         \x20 /usr/bin/osascript -e {elevated} && echo 'installed with permission' || echo 'update failed'\n\
         fi\n\
         /usr/bin/xattr -dr com.apple.quarantine {target} 2>/dev/null\n\
         rm -rf {staging}\n\
         {open}\n",
        log = path(log), t_display = target.to_string_lossy().replace(['"', '$', '`', '\\'], "_"),
        fresh = path(&fresh), old = path(&old), staged = path(staged), target = path(target),
        elevated = quote(&elevated), staging = path(staging),
        open = if relaunch { format!("open {}", path(target)) } else { String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn update_swap_replaces_the_app_after_it_quits() {
        let root = std::env::temp_dir().join(format!("namao swap test {}", uuid::Uuid::new_v4()));
        let target = root.join("Bob's Apps/Namao.app");
        let staged = root.join("staging dir/Namao.app");
        let log = root.join("update.log");
        std::fs::create_dir_all(target.join("Contents")).unwrap();
        std::fs::write(target.join("Contents/version"), "old").unwrap();
        std::fs::create_dir_all(staged.join("Contents")).unwrap();
        std::fs::write(staged.join("Contents/version"), "new").unwrap();
        let mut waiting = std::process::Command::new("sleep").arg("1").spawn().unwrap();
        let pid = waiting.id();
        // Collect the finished process as the system does when Namao quits.
        let reaper = std::thread::spawn(move || { let _ = waiting.wait(); });
        let script = swap_script(pid, &target, &staged, &log, false);
        assert!(!script.contains("open '"));
        let status = std::process::Command::new("/bin/sh").args(["-c", &script]).status().unwrap();
        let _ = reaper.join();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(target.join("Contents/version")).unwrap(), "new");
        assert!(!staged.parent().unwrap().exists(), "the staging folder is removed");
        let leftovers: Vec<_> = std::fs::read_dir(target.parent().unwrap()).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(leftovers.len(), 1, "only the app is left: {leftovers:?}");
        assert!(std::fs::read_to_string(&log).unwrap().contains("installed"));
        assert!(swap_script(1, &target, &staged, &log, true).contains("open '"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_installed_versions_are_cleaned_up() {
        let link = |version: &str| format!("https://github.com/{REPOSITORY}/releases/download/{version}/Namao-Linux.deb");
        assert!(is_old_installer(&link("v1.1.3"), "1.1.4") && is_old_installer(&link("v1.1.4"), "1.1.4"));
        assert!(!is_old_installer(&link("v1.1.5"), "1.1.4"));
        assert!(!is_old_installer("https://example.org/v1.0.0/Namao-Linux.deb", "1.1.4"));
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v1.0.10", "1.0.9"));
        assert!(is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("1.0.0-beta.1", "1.0.0"));
        assert!(!is_newer("nightly", "1.0.0"));
        assert_eq!(parse_version("v1.2"), Some([1, 2, 0]));
    }

    #[test]
    fn the_right_installer_is_picked() {
        let names = ["Namao_1.1.0_universal.dmg", "Namao_1.1.0_x64-setup.exe", "Namao_1.1.0_x64_en-US.msi",
            "Namao_1.1.0_amd64.deb", "Namao-1.1.0-1.x86_64.rpm", "namao-extension-chromium.zip"];
        assert_eq!(pick_asset(&names, "macos", "aarch64", false), Some("Namao_1.1.0_universal.dmg"));
        assert_eq!(pick_asset(&names, "windows", "x86_64", false), Some("Namao_1.1.0_x64-setup.exe"));
        // The release workflow publishes installers under fixed names.
        let fixed = ["Namao-macOS.dmg", "Namao-Windows-setup.exe", "Namao-Linux.deb"];
        assert_eq!(pick_asset(&fixed, "macos", "aarch64", false), Some("Namao-macOS.dmg"));
        assert_eq!(pick_asset(&fixed, "macos", "x86_64", false), Some("Namao-macOS.dmg"));
        assert_eq!(pick_asset(&fixed, "windows", "x86_64", false), Some("Namao-Windows-setup.exe"));
        assert_eq!(pick_asset(&fixed, "linux", "x86_64", true), Some("Namao-Linux.deb"));
        assert_eq!(pick_asset(&fixed, "linux", "x86_64", false), None);
        assert_eq!(pick_asset(&names, "linux", "x86_64", true), Some("Namao_1.1.0_amd64.deb"));
        assert_eq!(pick_asset(&names, "linux", "x86_64", false), Some("Namao-1.1.0-1.x86_64.rpm"));
        let names = ["Namao-macOS.dmg", "Namao-Windows-setup.exe", "Namao-Linux.deb"];
        assert_eq!(pick_asset(&names, "macos", "aarch64", false), Some("Namao-macOS.dmg"));
        assert_eq!(pick_asset(&names, "windows", "x86_64", false), Some("Namao-Windows-setup.exe"));
        assert_eq!(pick_asset(&names, "linux", "x86_64", true), Some("Namao-Linux.deb"));
        assert_eq!(pick_asset(&names, "linux", "x86_64", false), None);
        assert_eq!(pick_asset(&["notes.txt"], "windows", "x86_64", false), None);
    }
}
