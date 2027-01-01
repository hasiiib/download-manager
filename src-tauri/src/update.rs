//! Update checks against the project's GitHub releases.

use crate::state::AppState;
use serde::Serialize;
use serde_json::Value;
use std::{path::{Path, PathBuf}, time::Duration};
use tauri::{Emitter, State};

/// Where releases are published.
pub const REPOSITORY: &str = "hasiiib/namao";
/// The repository's name up to version 1.1.4. GitHub forwards it to the new one.
const FORMER_REPOSITORY: &str = "hasiiib/download-manager";

/// `v1.2.3/file` from the address of one of Namao's own release files.
fn release_file(url: &str) -> Option<&str> {
    [REPOSITORY, FORMER_REPOSITORY].iter()
        .find_map(|name| url.strip_prefix(&format!("https://github.com/{name}/releases/download/")))
}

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
    /// The update can install when Namao quits, without asking for permission.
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

/// The newest release, or None when there is none yet.
///
/// Each release carries `latest.json`, which is read like any other download.
/// GitHub's API allows only 60 questions an hour from one address, and people
/// behind the same provider share that, so it is only asked when the file is missing.
async fn latest_release(client: &reqwest::Client, file: &str, api: &str) -> Result<Option<Value>, String> {
    let get = |url: &str| client.get(url).header("User-Agent", concat!("Namao/", env!("CARGO_PKG_VERSION"))).send();
    if let Ok(response) = get(file).await.and_then(reqwest::Response::error_for_status) {
        if let Ok(release) = response.json::<Value>().await {
            if release.get("tag_name").and_then(Value::as_str).and_then(parse_version).is_some() { return Ok(Some(release)); }
        }
    }
    let response = get(api).await.map_err(|error| format!("Could not reach GitHub: {error}"))?;
    match response.status().as_u16() {
        404 => Ok(None),
        403 | 429 => Err("GitHub is limiting requests from your network right now. Try again in an hour.".into()),
        _ if !response.status().is_success() => Err(format!("GitHub answered {}", response.status())),
        _ => response.json().await.map(Some).map_err(|error| format!("Unexpected answer from GitHub: {error}")),
    }
}

/// What a release means for this copy of Namao.
fn update_info(release: &Value, current: &str, os: &str, arch: &str, has_dpkg: bool) -> UpdateInfo {
    let tag = release.get("tag_name").and_then(Value::as_str).unwrap_or_default();
    let assets: Vec<&Value> = release.get("assets").and_then(Value::as_array).into_iter().flatten().collect();
    let names: Vec<&str> = assets.iter().filter_map(|asset| asset.get("name").and_then(Value::as_str)).collect();
    let asset_name = pick_asset(&names, os, arch, has_dpkg).unwrap_or_default().to_string();
    let asset = assets.iter().find(|asset| asset.get("name").and_then(Value::as_str) == Some(asset_name.as_str()));
    let text = |value: Option<&Value>| value.and_then(Value::as_str).unwrap_or_default().to_string();
    UpdateInfo {
        available: is_newer(tag, current),
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        current: current.to_string(),
        notes: crate::util::clean_text(&text(release.get("body")), 4000),
        page_url: text(release.get("html_url")),
        asset_url: text(asset.and_then(|asset| asset.get("browser_download_url"))),
        asset_size: asset.and_then(|asset| asset.get("size")).and_then(Value::as_u64).unwrap_or(0),
        asset_name,
        published_at: text(release.get("published_at")),
        installs_itself: cfg!(target_os = "macos"),
        sha256: asset.and_then(|asset| asset.get("digest")).and_then(Value::as_str)
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|hex| hex.len() == 64 && hex.chars().all(|ch| ch.is_ascii_hexdigit()))
            .unwrap_or_default().to_ascii_lowercase(),
    }
}

#[tauri::command]
pub async fn check_for_update(state: State<'_, AppState>) -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = crate::downloads::http_client(&state.settings_snapshot()?, Duration::from_secs(20))?;
    let release = latest_release(&client,
        &format!("https://github.com/{REPOSITORY}/releases/latest/download/latest.json"),
        &format!("https://api.github.com/repos/{REPOSITORY}/releases/latest")).await?;
    let Some(release) = release else { return Ok(UpdateInfo { current: current.into(), ..Default::default() }) };
    let has_dpkg = crate::util::find_executable("dpkg").is_some();
    Ok(update_info(&release, current, std::env::consts::OS, std::env::consts::ARCH, has_dpkg))
}

/// Where an update waits until it is installed. It never shows up as a download.
fn update_dir(data_dir: &Path) -> PathBuf { data_dir.join("updates") }

/// Fetch the new version, check it, and get it ready so only a restart is left.
#[tauri::command]
pub async fn download_update(app: tauri::AppHandle, state: State<'_, AppState>, url: String, name: String, version: String, sha256: String) -> Result<(), String> {
    if release_file(&url).is_none() { return Err("The update has an unexpected address".into()); }
    if parse_version(&version).is_none() { return Err("The update has an unexpected version".into()); }
    if state.staged_update.lock().map_err(|e| e.to_string())?.as_ref().is_some_and(|(ready, path)| *ready == version && path.exists()) { return Ok(()); }
    let dir = update_dir(&state.data_dir);
    let file = dir.join(crate::util::sanitize_file_name(&format!("{version}-{name}")));
    if !already_downloaded(&file, &sha256).await {
        // Whatever is left from an earlier try is of no use any more.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|error| format!("Could not save the update: {error}"))?;
        let client = crate::downloads::http_client(&state.settings_snapshot()?, Duration::from_secs(3 * 3600))?;
        fetch(&client, &url, &file, &sha256, |percent| { let _ = app.emit("update-progress", percent); }).await?;
    }
    #[cfg(target_os = "macos")]
    let file = if file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dmg")) {
        let staged = tauri::async_runtime::spawn_blocking(move || stage_from_disk_image(&file)).await.map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&dir);
        staged?
    } else { file };
    *state.staged_update.lock().map_err(|e| e.to_string())? = Some((version, file));
    Ok(())
}

/// The same installer from an earlier run, still whole.
async fn already_downloaded(file: &Path, sha256: &str) -> bool {
    if sha256.is_empty() || !file.is_file() { return false; }
    let file = file.to_path_buf();
    let hash = tauri::async_runtime::spawn_blocking(move || crate::downloads::hash_file(&file, "sha256")).await;
    matches!(hash, Ok(Ok(hash)) if hash.eq_ignore_ascii_case(sha256))
}

/// Download `url` to `file`. The file only gets its name once it is complete
/// and matches the checksum.
async fn fetch(client: &reqwest::Client, url: &str, file: &Path, sha256: &str, progress: impl Fn(u64)) -> Result<(), String> {
    use {sha2::Digest, tokio::io::AsyncWriteExt};
    let failed = |error: reqwest::Error| format!("The download stopped: {error}");
    let mut response = client.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(failed)?;
    let total = response.content_length().unwrap_or(0);
    let part = file.with_extension("part");
    let save = |error: std::io::Error| format!("Could not save the update: {error}");
    let mut output = tokio::fs::File::create(&part).await.map_err(save)?;
    let (mut hasher, mut done, mut shown) = (sha2::Sha256::new(), 0u64, 0u64);
    loop {
        let chunk = tokio::time::timeout(Duration::from_secs(60), response.chunk()).await
            .map_err(|_| "The download stopped: no data for a minute".to_string())?.map_err(failed)?;
        let Some(chunk) = chunk else { break };
        hasher.update(&chunk);
        output.write_all(&chunk).await.map_err(save)?;
        done += chunk.len() as u64;
        let percent = (done * 100).checked_div(total).unwrap_or(0).min(100);
        if percent != shown { shown = percent; progress(percent); }
    }
    output.flush().await.map_err(save)?;
    drop(output);
    let hash: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if done == 0 || (!sha256.is_empty() && !hash.eq_ignore_ascii_case(sha256)) {
        let _ = std::fs::remove_file(&part);
        return Err("The downloaded update is damaged. Try again.".into());
    }
    std::fs::rename(&part, file).map_err(save)
}

/// Install the prepared update and reopen Namao.
#[tauri::command]
pub async fn apply_update(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (version, staged) = state.staged_update.lock().map_err(|e| e.to_string())?.take().ok_or("No update is ready to install")?;
    let result = install_now(&state.data_dir, &staged).await;
    if let Err(error) = result {
        // Keep it, so it can be tried again or installed when Namao quits.
        *state.staged_update.lock().map_err(|e| e.to_string())? = Some((version, staged));
        return Err(error);
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        app.exit(0);
    });
    Ok(())
}

#[cfg(target_os = "macos")]
async fn install_now(data_dir: &Path, staged: &Path) -> Result<(), String> { launch_install(data_dir, staged, true) }

/// Returns once the question for permission is answered, so refusing it leaves Namao open.
#[cfg(target_os = "windows")]
async fn install_now(data_dir: &Path, staged: &Path) -> Result<(), String> {
    let (data_dir, staged) = (data_dir.to_path_buf(), staged.to_path_buf());
    tauri::async_runtime::spawn_blocking(move || launch_install(&data_dir, &staged, true)).await.map_err(|e| e.to_string())?
}

/// Linux packages install while Namao is still open. The system asks for the
/// password; then the new version takes over.
#[cfg(target_os = "linux")]
async fn install_now(data_dir: &Path, staged: &Path) -> Result<(), String> {
    let has = |name: &str| crate::util::find_executable(name).is_some();
    // Without a way to ask for the password, the system's software app does it.
    let Some(arguments) = package_command(staged, &has) else { return launch_install(data_dir, staged, true) };
    // The path of a replaced program can't be read any more, so get it first.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let output = tauri::async_runtime::spawn_blocking(move || {
        std::process::Command::new("pkexec").args(arguments).stdin(std::process::Stdio::null()).output()
    }).await.map_err(|e| e.to_string())?.map_err(|error| format!("Could not start the update: {error}"))?;
    if !output.status.success() {
        if matches!(output.status.code(), Some(126 | 127)) { return Err("Namao needs your password to install the update.".into()); }
        let log = String::from_utf8_lossy(&output.stderr);
        let reason = log.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("the installer stopped");
        return Err(format!("The update could not be installed: {}", crate::util::clean_text(reason, 300)));
    }
    let _ = std::fs::remove_dir_all(update_dir(data_dir));
    let installed = Path::new("/usr/bin/namao");
    let program = if installed.is_file() { installed } else { &exe };
    std::process::Command::new("/bin/sh")
        .args(["-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"", "sh", &std::process::id().to_string()]).arg(program)
        .spawn().map_err(|error| format!("The update is installed. Open Namao again to use it. ({error})"))?;
    Ok(())
}

/// What `pkexec` runs to install a package file, or None when it can't.
#[cfg(target_os = "linux")]
fn package_command(package: &Path, has: &dyn Fn(&str) -> bool) -> Option<Vec<std::ffi::OsString>> {
    if !has("pkexec") { return None; }
    let command: &[&str] = match package.extension()?.to_str()? {
        "deb" if has("apt-get") => &["apt-get", "install", "-y", "-o", "DPkg::Lock::Timeout=60"],
        "deb" if has("dpkg") => &["dpkg", "-i"],
        "rpm" if has("dnf") => &["dnf", "install", "-y"],
        "rpm" if has("rpm") => &["rpm", "-U"],
        _ => return None,
    };
    Some(command.iter().map(Into::into).chain([package.into()]).collect())
}

/// A prepared update that was not applied installs when Namao quits.
pub fn install_on_exit(state: &AppState) {
    let staged = state.staged_update.lock().ok().and_then(|mut staged| staged.take());
    // Windows and Linux ask for permission first, which would be odd at quit.
    if let Some((_, staged)) = staged.filter(|_| cfg!(target_os = "macos")) {
        if let Err(error) = launch_install(&state.data_dir, &staged, false) { eprintln!("Update not installed: {error}"); }
    }
}

/// Delete the installers of versions that are already running. Versions up to
/// 1.1.4 kept them in the download list, where only the ones Namao fetched for
/// an update have both this address and a checksum.
pub fn remove_old_installers(state: &AppState) {
    remove_installed(&update_dir(&state.data_dir), env!("CARGO_PKG_VERSION"));
    let gids: Vec<String> = state.downloads.lock().map(|entries| entries.values()
        .filter(|item| item.status == "complete" && !item.options.checksum.is_empty() && is_old_installer(&item.source, env!("CARGO_PKG_VERSION")))
        .map(|item| item.gid.clone()).collect()).unwrap_or_default();
    if gids.is_empty() { return; }
    if let Ok(mut entries) = state.downloads.lock() {
        if let Err(error) = crate::downloads::forget_entries(&mut entries, &gids, &state.history_path(), true) { eprintln!("Old installer not deleted: {error}"); }
    }
    state.notify_downloads_changed();
}

/// Empty the update folder, except for a version that is still to be installed.
fn remove_installed(dir: &Path, current: &str) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let waiting = entry.file_name().to_string_lossy().split('-').next().is_some_and(|version| is_newer(version, current));
        if !waiting { let _ = std::fs::remove_file(entry.path()); }
    }
    let _ = std::fs::remove_dir(dir); // Only works when it is empty.
}

fn is_old_installer(source: &str, current: &str) -> bool {
    release_file(source)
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
        if staged.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("msi")) {
            return crate::platform::run_as_administrator(Path::new("msiexec.exe"), &format!("/i \"{}\" /passive", staged.display()));
        }
        crate::platform::run_as_administrator(staged, if relaunch { "/P /R" } else { "/P" })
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

    /// Serve `body` once per request on a free port.
    fn serve(body: &'static [u8], requests: usize) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let address = format!("http://{}/Namao.deb", server.server_addr());
        std::thread::spawn(move || for request in server.incoming_requests().take(requests) { let _ = request.respond(tiny_http::Response::from_data(body)); });
        address
    }

    /// A server that gives every request the same answer.
    fn answer(status: u16, body: &str) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let (address, body) = (format!("http://{}/", server.server_addr()), body.to_string());
        std::thread::spawn(move || for request in server.incoming_requests() {
            let _ = request.respond(tiny_http::Response::from_string(body.clone()).with_status_code(status));
        });
        address
    }

    #[test]
    fn the_update_check_works_when_the_api_limit_is_used_up() {
        let (file, api) = (r#"{"tag_name":"v2.0.0"}"#, r#"{"tag_name":"v1.9.0"}"#);
        let client = reqwest::Client::new();
        let check = |file: String, api: String| {
            let found = tauri::async_runtime::block_on(latest_release(&client, &file, &api));
            found.map(|release| release.map(|release| release["tag_name"].as_str().unwrap().to_string()))
        };
        let version = |tag: &str| Ok(Some(tag.to_string()));
        assert_eq!(check(answer(200, file), answer(403, "{}")), version("v2.0.0"), "the API isn't needed");
        assert_eq!(check(answer(404, ""), answer(200, api)), version("v1.9.0"), "older releases have no file");
        assert_eq!(check(answer(200, "<html>"), answer(200, api)), version("v1.9.0"), "a login page of a network");
        assert_eq!(check(answer(404, ""), answer(404, "{}")), Ok(None));
        assert!(check(answer(404, ""), answer(403, "{}")).unwrap_err().contains("Try again in an hour"));
    }

    #[test]
    fn a_release_offers_the_installer_for_this_system() {
        let release: Value = serde_json::from_str(include_str!("../tests/latest.json")).unwrap();
        for (os, name) in [("linux", "Namao-Linux.deb"), ("windows", "Namao-Windows-setup.exe"), ("macos", "Namao-macOS.dmg")] {
            let info = update_info(&release, "1.1.7", os, "x86_64", true);
            assert!(info.available && !info.notes.is_empty() && info.asset_size > 0 && info.page_url.ends_with("/tag/v9.9.9"));
            assert_eq!((info.version.as_str(), info.asset_name.as_str(), info.sha256.len()), ("9.9.9", name, 64));
            assert_eq!(release_file(&info.asset_url), Some(format!("v9.9.9/{name}").as_str()));
        }
        assert!(!update_info(&release, "9.9.9", "linux", "x86_64", true).available);
    }

    #[test]
    fn an_update_is_only_kept_when_it_matches_its_checksum() {
        let dir = std::env::temp_dir().join(format!("namao-update-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("1.2.0-Namao.deb");
        let url = serve(b"abc", 2);
        let right = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::new();
            assert!(fetch(&client, &url, &file, &"0".repeat(64), |_| {}).await.is_err());
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "a damaged update leaves nothing behind");
            let last = std::cell::Cell::new(0);
            fetch(&client, &url, &file, right, |percent| last.set(percent)).await.unwrap();
            assert_eq!((std::fs::read(&file).unwrap().as_slice(), last.get()), (&b"abc"[..], 100));
            assert!(already_downloaded(&file, right).await);
            assert!(!already_downloaded(&file, &"0".repeat(64)).await && !already_downloaded(&file, "").await);
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn installed_updates_are_deleted() {
        let dir = std::env::temp_dir().join(format!("namao-update-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["1.1.4-Namao.deb", "1.1.5-Namao.deb", "1.1.6-Namao.deb"] { std::fs::write(dir.join(name), "x").unwrap(); }
        remove_installed(&dir, "1.1.5");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["1.1.6-Namao.deb"]);
        remove_installed(&dir, "1.1.6");
        assert!(!dir.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn packages_install_with_the_system_tools() {
        let run = |file: &str, tools: &[&str]| package_command(Path::new(file), &|name| tools.contains(&name))
            .map(|words| words.iter().map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "));
        assert_eq!(run("/d/a b.deb", &["pkexec", "apt-get", "dpkg"]).as_deref(), Some("apt-get install -y -o DPkg::Lock::Timeout=60 /d/a b.deb"));
        assert_eq!(run("/d/a.deb", &["pkexec", "dpkg"]).as_deref(), Some("dpkg -i /d/a.deb"));
        assert_eq!(run("/d/a.rpm", &["pkexec", "dnf", "rpm"]).as_deref(), Some("dnf install -y /d/a.rpm"));
        assert_eq!(run("/d/a.deb", &["apt-get"]), None);
        assert_eq!(run("/d/a.exe", &["pkexec", "apt-get"]), None);
    }

    #[test]
    fn only_installed_versions_are_cleaned_up() {
        let link = |version: &str| format!("https://github.com/{REPOSITORY}/releases/download/{version}/Namao-Linux.deb");
        assert!(is_old_installer(&link("v1.1.3"), "1.1.4") && is_old_installer(&link("v1.1.4"), "1.1.4"));
        assert!(!is_old_installer(&link("v1.1.5"), "1.1.4"));
        assert!(!is_old_installer("https://example.org/v1.0.0/Namao-Linux.deb", "1.1.4"));
        assert!(is_old_installer("https://github.com/hasiiib/download-manager/releases/download/v1.1.4/Namao-Linux.deb", "1.1.5"));
        assert_eq!(release_file("https://github.com/someone/namao/releases/download/v9.0.0/Namao-Linux.deb"), None);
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
