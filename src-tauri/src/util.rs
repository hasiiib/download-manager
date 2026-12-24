//! Shared helpers: atomic JSON storage, child-process spawning and text hygiene.

use serde::{de::DeserializeOwned, Serialize};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Strip control characters and bound the length of untrusted text.
pub fn clean_text(value: &str, max: usize) -> String {
    value.chars().filter(|ch| !ch.is_control()).take(max).collect()
}

/// Directories that desktop launchers frequently leave out of PATH (for
/// example Finder-launched apps on macOS never see Homebrew).
fn extra_search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![home().join(".local").join("bin")];
    #[cfg(target_os = "macos")]
    dirs.extend([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]);
    #[cfg(target_os = "linux")]
    dirs.extend([PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin"), PathBuf::from("/snap/bin")]);
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft").join("WinGet").join("Links"));
    }
    dirs
}

/// Folder inside the tools folder for an FFmpeg that Namao installed.
pub const FFMPEG_DIR: &str = "ffmpeg";

static TOOL_DIR: OnceLock<PathBuf> = OnceLock::new();
static SEARCH_PATH: OnceLock<std::ffi::OsString> = OnceLock::new();

/// Register the app-managed tools folder (yt-dlp etc.). Call once at startup.
pub fn set_tool_dir(dir: PathBuf) {
    let _ = TOOL_DIR.set(dir);
}

pub fn tool_dir() -> Option<&'static PathBuf> {
    TOOL_DIR.get()
}

/// PATH used for every helper process: the app tool folder, then the
/// inherited PATH, then well-known install locations.
pub fn search_path() -> &'static std::ffi::OsString {
    SEARCH_PATH.get_or_init(|| {
        let mut entries: Vec<PathBuf> = Vec::new();
        if let Some(dir) = tool_dir() { entries.extend([dir.clone(), dir.join(FFMPEG_DIR)]); }
        if let Some(path) = std::env::var_os("PATH") {
            entries.extend(std::env::split_paths(&path));
        }
        for dir in extra_search_dirs() {
            if !entries.contains(&dir) { entries.push(dir); }
        }
        std::env::join_paths(entries).unwrap_or_default()
    })
}

pub fn executable_name(name: &str) -> String {
    if cfg!(windows) && !name.ends_with(".exe") { format!("{name}.exe") } else { name.to_string() }
}

/// Locate an executable on the augmented search path.
pub fn find_executable(name: &str) -> Option<PathBuf> {
    let file = executable_name(name);
    std::env::split_paths(search_path())
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// A command that never opens a console window on Windows and inherits the
/// augmented PATH so helpers (ffmpeg, node) are found from desktop launchers.
pub fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", search_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn restrict_permissions(path: &Path, mode: u32) {
    #[cfg(unix)]
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Read JSON, recovering from `<name>.bak` when the primary is missing or
/// corrupt. Missing data with no backup means first launch.
pub fn load_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let backup = path.with_extension("bak");
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let bytes = match fs::read(&backup) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(format!("Cannot read backup {}: {error}", backup.display())),
            };
            let recovered = serde_json::from_slice(&bytes).map_err(|error| {
                format!("Primary {} is missing and backup {} is invalid: {error}", path.display(), backup.display())
            })?;
            return Ok(Some(recovered));
        }
        Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
    };
    match serde_json::from_slice(&raw) {
        Ok(data) => Ok(Some(data)),
        Err(primary_error) => {
            let bytes = fs::read(&backup).map_err(|backup_error| {
                format!("Invalid JSON in {}: {primary_error}; backup {} unavailable: {backup_error}", path.display(), backup.display())
            })?;
            serde_json::from_slice(&bytes).map(Some).map_err(|backup_error| {
                format!("Invalid JSON in {}: {primary_error}; backup {} is also invalid: {backup_error}", path.display(), backup.display())
            })
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new().create(true).write(true).truncate(true)
        .open(path).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    restrict_permissions(path, 0o600);
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())
}

/// Atomically replace a JSON document, keeping the previous valid version as
/// `<name>.bak`. `is_valid` decides whether the old primary deserves to
/// become the backup (so a corrupt file never overwrites a good backup).
pub fn save_json_checked<T: Serialize>(path: &Path, value: &T, is_valid: impl Fn(&[u8]) -> bool) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_private(&tmp, &bytes)?;
    match fs::read(path) {
        Ok(current) if is_valid(&current) => {
            let backup_tmp = path.with_extension("bak.tmp");
            write_private(&backup_tmp, &current)?;
            fs::rename(&backup_tmp, path.with_extension("bak")).map_err(|e| e.to_string())?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Cannot back up {}: {error}", path.display())),
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        fs::File::open(parent).and_then(|dir| dir.sync_all()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn save_json<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> Result<(), String> {
    save_json_checked(path, value, |bytes| serde_json::from_slice::<T>(bytes).is_ok())
}

/// Best-effort file name from a URL or path, percent-decoded and sanitized.
pub fn file_name_from_source(source: &str) -> String {
    let raw = url::Url::parse(source).ok()
        .and_then(|parsed| parsed.path_segments().and_then(|mut parts| parts.next_back()).map(str::to_string))
        .or_else(|| Path::new(source).file_name().and_then(|name| name.to_str()).map(str::to_string))
        .unwrap_or_default();
    let decoded = percent_encoding::percent_decode_str(&raw).decode_utf8_lossy().into_owned();
    sanitize_file_name(&decoded)
}

/// Remove path separators and characters that are invalid on Windows.
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name.chars()
        .filter(|ch| !ch.is_control())
        .map(|ch| if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { ch })
        .take(200)
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    trimmed.to_string()
}

pub fn extension_of(name: &str) -> Option<String> {
    Path::new(name).extension().and_then(|ext| ext.to_str()).map(|ext| ext.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_save_keeps_last_good_backup() {
        let folder = std::env::temp_dir().join(format!("namao-util-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("history.json");
        let first = std::collections::BTreeMap::from([("old".to_string(), 1_u32)]);
        let second = std::collections::BTreeMap::from([("new".to_string(), 2_u32)]);
        save_json(&path, &first).unwrap();
        save_json(&path, &second).unwrap();
        assert_eq!(load_json::<std::collections::BTreeMap<String, u32>>(&path).unwrap().unwrap(), second);
        assert_eq!(load_json::<std::collections::BTreeMap<String, u32>>(&path.with_extension("bak")).unwrap().unwrap(), first);
        assert!(!path.with_extension("tmp").exists());
        // A corrupt primary recovers from the backup and never replaces it.
        fs::write(&path, b"{broken").unwrap();
        assert_eq!(load_json::<std::collections::BTreeMap<String, u32>>(&path).unwrap().unwrap(), first);
        save_json(&path, &second).unwrap();
        assert_eq!(load_json::<std::collections::BTreeMap<String, u32>>(&path.with_extension("bak")).unwrap().unwrap(), first);
        // First launch: no data at all.
        assert!(load_json::<std::collections::BTreeMap<String, u32>>(&folder.join("missing.json")).unwrap().is_none());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn file_names_are_decoded_and_safe() {
        assert_eq!(file_name_from_source("https://example.org/a%20b.zip?x=1"), "a b.zip");
        assert_eq!(file_name_from_source("https://example.org/"), "");
        assert_eq!(sanitize_file_name("..\\evil:name?.exe"), "_evil_name_.exe");
        assert_eq!(extension_of("Movie.MKV").as_deref(), Some("mkv"));
    }
}
