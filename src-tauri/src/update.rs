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

/// Open the downloaded installer and quit, so it can replace this copy.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, state: State<'_, AppState>, gid: String) -> Result<(), String> {
    let path = state.downloads.lock().map_err(|e| e.to_string())?.get(&gid)
        .and_then(crate::downloads::primary_path).ok_or("The update has not finished downloading")?;
    #[cfg(target_os = "macos")]
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dmg")) {
        // Replace this copy of Namao in place, then reopen it.
        let dmg = path.clone();
        tauri::async_runtime::spawn_blocking(move || replace_from_disk_image(&dmg)).await.map_err(|e| e.to_string())??;
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            app.exit(0);
        });
        return Ok(());
    }
    // Windows and Linux installers upgrade the existing installation in place.
    #[cfg(target_os = "windows")]
    {
        // Passive mode shows only a progress bar, and /R reopens Namao afterwards.
        let is = |ext: &str| path.extension().is_some_and(|value| value.eq_ignore_ascii_case(ext));
        let mut command = if is("msi") {
            let mut command = std::process::Command::new("msiexec");
            command.arg("/i").arg(&path).arg("/passive");
            command
        } else {
            let mut command = std::process::Command::new(&path);
            command.args(["/P", "/R"]);
            command
        };
        command.spawn().map_err(|error| format!("Could not start the installer: {error}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    crate::platform::open_path(&path)?;
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        app.exit(0);
    });
    Ok(())
}

/// Copy the new app out of the disk image, then, once Namao has quit, swap it
/// into the current app's place (usually /Applications/Namao.app) and reopen.
#[cfg(target_os = "macos")]
fn replace_from_disk_image(dmg: &std::path::Path) -> Result<(), String> {
    use std::process::Command;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let current = exe.ancestors().find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(std::path::Path::to_path_buf).ok_or("Namao is not running from an app bundle")?;
    let target = if current.to_string_lossy().contains("/AppTranslocation/") || current.starts_with("/Volumes") {
        std::path::PathBuf::from("/Applications/Namao.app")
    } else { current };

    let output = Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen"]).arg(dmg)
        .output().map_err(|e| format!("Could not open the update: {e}"))?;
    if !output.status.success() { return Err("Could not open the downloaded update. It may be damaged; download it again.".into()); }
    let mount = String::from_utf8_lossy(&output.stdout).lines()
        .filter_map(|line| line.split('\t').next_back()).map(str::trim)
        .find(|field| field.starts_with("/Volumes/")).map(std::path::PathBuf::from)
        .ok_or("Could not find the mounted update")?;
    let staging = std::env::temp_dir().join("namao-update");
    let _ = std::fs::remove_dir_all(&staging);
    let copied = std::fs::read_dir(&mount).ok().into_iter().flatten().filter_map(Result::ok).map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or_else(|| "The update does not contain Namao.app".to_string())
        .and_then(|app| {
            std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
            let status = Command::new("/usr/bin/ditto").arg(&app).arg(staging.join("Namao.app")).status().map_err(|e| e.to_string())?;
            if status.success() { Ok(()) } else { Err("Could not copy the update".to_string()) }
        });
    let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(&mount).status();
    copied?;

    let script = swap_script(std::process::id(), &target, &staging);
    Command::new("/bin/sh").args(["-c", &script]).spawn().map_err(|e| format!("Could not start the update: {e}"))?;
    Ok(())
}

/// Shell script that waits for `pid` to quit, replaces `target` with
/// `staging/Namao.app` (asking for an administrator if needed) and reopens it.
#[cfg(target_os = "macos")]
fn swap_script(pid: u32, target: &std::path::Path, staging: &std::path::Path) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let path = |path: &std::path::Path| quote(&path.to_string_lossy());
    let swap = format!("rm -rf {target} && /usr/bin/ditto {source} {target}", target = path(target), source = path(&staging.join("Namao.app")));
    let elevated = format!("do shell script \"{}\" with administrator privileges", swap.replace('\\', "\\\\").replace('"', "\\\""));
    format!(
        "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done\n\
         if ! ( {swap} ) 2>/dev/null; then /usr/bin/osascript -e {elevated}; fi\n\
         /usr/bin/xattr -dr com.apple.quarantine {target} 2>/dev/null\n\
         rm -rf {staging}\n\
         open {target}\n",
        elevated = quote(&elevated), target = path(target), staging = path(staging))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn update_swap_replaces_the_app_after_it_quits() {
        let root = std::env::temp_dir().join(format!("namao swap test {}", uuid::Uuid::new_v4()));
        let target = root.join("Bob's Apps/Namao.app");
        let staging = root.join("staging dir");
        std::fs::create_dir_all(target.join("Contents")).unwrap();
        std::fs::write(target.join("Contents/version"), "old").unwrap();
        std::fs::create_dir_all(staging.join("Namao.app/Contents")).unwrap();
        std::fs::write(staging.join("Namao.app/Contents/version"), "new").unwrap();
        let mut waiting = std::process::Command::new("sleep").arg("1").spawn().unwrap();
        let pid = waiting.id();
        // Collect the finished process as the system does when Namao quits.
        let reaper = std::thread::spawn(move || { let _ = waiting.wait(); });
        // Run everything except reopening the app.
        let script: String = swap_script(pid, &target, &staging).lines().filter(|line| !line.trim_start().starts_with("open ")).collect::<Vec<_>>().join("\n");
        let status = std::process::Command::new("/bin/sh").args(["-c", &script]).status().unwrap();
        let _ = reaper.join();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(target.join("Contents/version")).unwrap(), "new");
        assert!(!staging.exists());
        std::fs::remove_dir_all(&root).unwrap();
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
