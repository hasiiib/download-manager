//! User preferences, category routing and aria2 global option mapping.

use crate::util::{extension_of, load_json};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxySettings {
    /// "none" or "manual".
    pub mode: String,
    /// e.g. http://127.0.0.1:8080 or socks5://host:1080
    pub url: String,
    pub username: String,
    pub password: String,
    /// Comma separated hosts/domains that bypass the proxy.
    pub bypass: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SiteLogin {
    pub host: String,
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub connections: u8,
    #[serde(default = "d_min_split")]
    pub min_split_size_mib: u8,
    pub concurrent: u8,
    pub speed_limit_kib: u64,
    /// `None` only in files written by older versions.
    #[serde(default)]
    pub speed_limiter_enabled: Option<bool>,
    #[serde(default)]
    pub seed_minutes: u16,
    #[serde(default)]
    pub seed_ratio: f32,
    pub download_dir: String,
    /// Where unfinished downloads are kept. Empty = next to the finished file.
    #[serde(default)]
    pub temp_dir: String,
    #[serde(default = "default_category_extensions")]
    pub category_extensions: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub category_directories: BTreeMap<String, String>,
    #[serde(default = "d_true")]
    pub organize_by_category: bool,
    #[serde(default = "d_tries")]
    pub max_tries: u8,
    #[serde(default = "d_retry_wait")]
    pub retry_wait_secs: u16,
    #[serde(default = "d_timeout")]
    pub timeout_secs: u16,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub proxy: ProxySettings,
    #[serde(default)]
    pub site_logins: Vec<SiteLogin>,
    #[serde(default = "d_true")]
    pub clipboard_monitor: bool,
    #[serde(default = "d_true")]
    pub browser_integration: bool,
    #[serde(default)]
    pub capture_exclude_hosts: Vec<String>,
    #[serde(default = "d_true")]
    pub confirm_browser_downloads: bool,
    #[serde(default = "d_true")]
    pub notifications: bool,
    #[serde(default = "d_true")]
    pub completion_sound: bool,
    #[serde(default = "d_true")]
    pub close_to_tray: bool,
    /// "rename" (keep both) or "overwrite".
    #[serde(default = "d_duplicate")]
    pub duplicate_action: String,
    /// Optional virus scanner run on each finished file.
    #[serde(default)]
    pub scan_program: String,
    #[serde(default = "d_scan_args")]
    pub scan_args: String,
    /// Look for a new release on GitHub when Namao starts.
    #[serde(default = "d_true")]
    pub check_updates: bool,
    /// Download new versions in the background and install them when idle.
    #[serde(default = "d_true")]
    pub auto_update: bool,
    /// Show the "Download complete" window with Open / Show in folder.
    #[serde(default = "d_true")]
    pub show_complete_window: bool,
    /// File types taken over from the browser. Empty = every category except Images.
    #[serde(default)]
    pub capture_types: Vec<String>,
    /// Take over every browser download, not only the file types listed.
    #[serde(default = "d_true")]
    pub capture_all: bool,
    /// Small always-on-top box to drop links on, with the current speed.
    #[serde(default)]
    pub drop_target: bool,
}

fn d_min_split() -> u8 { 1 }
fn d_true() -> bool { true }
fn d_tries() -> u8 { 5 }
fn d_retry_wait() -> u16 { 3 }
fn d_timeout() -> u16 { 30 }
fn d_duplicate() -> String { "rename".into() }
fn d_scan_args() -> String { "[FILE]".into() }

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

pub fn aria2_server_connections(requested: u8) -> u8 { requested.clamp(1, 16) }

pub fn default_category_extensions() -> BTreeMap<String, Vec<String>> {
    let list = |items: &[&str]| items.iter().map(|item| item.to_string()).collect::<Vec<_>>();
    BTreeMap::from([
        ("Compressed".into(), list(&["zip","7z","rar","tar","gz","bz2","xz","zst","tgz","iso","cab","lz","lzma","z","lz4","br","arj","ace","lzh","lha","pak","squashfs","img"])),
        ("Videos".into(), list(&["mp4","mkv","avi","mov","wmv","flv","webm","m4v","mpeg","mpg","3gp","ts","m2ts","ogv","m2v","vob","mts","mxf","f4v","asf","divx","rm","rmvb","3g2"])),
        ("Music".into(), list(&["mp3","m4a","aac","flac","wav","ogg","opus","wma","aiff","amr","ape","mid","midi","mka","au","ra","tta","wv","ac3","dts","caf"])),
        ("Images".into(), list(&["jpg","jpeg","png","gif","webp","bmp","svg","tif","tiff","heic","avif","raw","cr2","nef","arw","ico","jxl","jfif","psd","eps"])),
        ("Documents".into(), list(&["pdf","doc","docx","xls","xlsx","ppt","pptx","odt","ods","odp","txt","rtf","epub","mobi","csv","md","tex","djvu","ps","pages","numbers","key"])),
        ("Programs".into(), list(&["deb","rpm","appimage","exe","msi","dmg","pkg","apk","jar","sh","bin","run","flatpak","snap","xapk","msix","appx","bat","cmd","ps1"])),
    ])
}

impl Settings {
    pub fn defaults(download_dir: &Path) -> Self {
        Self {
            connections: 8,
            min_split_size_mib: d_min_split(),
            concurrent: 4,
            speed_limit_kib: 1024,
            speed_limiter_enabled: Some(false),
            seed_minutes: 0,
            seed_ratio: 0.0,
            download_dir: download_dir.to_string_lossy().into_owned(),
            temp_dir: String::new(),
            category_extensions: default_category_extensions(),
            category_directories: BTreeMap::new(),
            organize_by_category: true,
            max_tries: d_tries(),
            retry_wait_secs: d_retry_wait(),
            timeout_secs: d_timeout(),
            user_agent: String::new(),
            proxy: ProxySettings { mode: "none".into(), ..Default::default() },
            site_logins: Vec::new(),
            clipboard_monitor: true,
            browser_integration: true,
            capture_exclude_hosts: Vec::new(),
            confirm_browser_downloads: true,
            notifications: true,
            completion_sound: true,
            close_to_tray: true,
            duplicate_action: d_duplicate(),
            scan_program: String::new(),
            scan_args: d_scan_args(),
            check_updates: true,
            auto_update: true,
            show_complete_window: true,
            capture_types: Vec::new(),
            capture_all: true,
            drop_target: false,
        }
    }

    /// Older settings files predate the limiter switch: a non-zero limit meant "on".
    pub fn normalize(mut self) -> Self {
        if self.speed_limiter_enabled.is_none() {
            self.speed_limiter_enabled = Some(self.speed_limit_kib > 0);
            if self.speed_limit_kib == 0 { self.speed_limit_kib = 1024; }
        }
        self.temp_dir = self.temp_dir.trim().to_string();
        if self.proxy.mode.is_empty() { self.proxy.mode = "none".into(); }
        // Older versions called this category "Audio".
        if let Some(audio) = self.category_extensions.remove("Audio") {
            self.category_extensions.entry("Music".into()).or_insert(audio);
            if let Some(dir) = self.category_directories.remove("Audio") {
                self.category_directories.entry("Music".into()).or_insert(dir);
            }
        }
        self
    }

    pub fn limiter_on(&self) -> bool { self.speed_limiter_enabled.unwrap_or(false) }

    pub fn effective_speed_limit_kib(&self) -> u64 {
        if self.limiter_on() { self.speed_limit_kib } else { 0 }
    }

    pub fn effective_user_agent(&self) -> &str {
        if self.user_agent.trim().is_empty() { DEFAULT_USER_AGENT } else { self.user_agent.trim() }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1..=32).contains(&self.connections) { return Err("Connections must be 1–32".into()); }
        if !(1..=64).contains(&self.min_split_size_mib) { return Err("Minimum segment size must be 1–64 MiB".into()); }
        if !(1..=20).contains(&self.concurrent) { return Err("Simultaneous downloads must be 1–20".into()); }
        if self.speed_limit_kib > 10_485_760 { return Err("Speed limit must be no more than 10 GiB/s".into()); }
        if !(0.0..=100.0).contains(&self.seed_ratio) || !self.seed_ratio.is_finite() { return Err("Seed ratio must be 0–100".into()); }
        if self.download_dir.trim().is_empty() { return Err("Download folder cannot be empty".into()); }
        if !self.temp_dir.is_empty() && (self.temp_dir.len() > 4096 || !Path::new(&self.temp_dir).is_absolute()) {
            return Err("The temporary folder must be a full path, like D:\\Temp".into());
        }
        if self.category_extensions.len() > 30 || self.category_directories.len() > 30 { return Err("Too many download categories".into()); }
        for (category, extensions) in &self.category_extensions {
            if !valid_category_name(category) { return Err(format!("Invalid category name: {category}")); }
            if extensions.len() > 300 || extensions.iter().any(|ext| ext.is_empty() || ext.len() > 16 || !ext.chars().all(|c| c.is_ascii_alphanumeric())) {
                return Err(format!("Invalid file extension in {category}"));
            }
        }
        if self.category_directories.values().any(|dir| dir.len() > 4096) { return Err("Category folder path is too long".into()); }
        if self.max_tries > 100 { return Err("Retries must be 0–100".into()); }
        if self.retry_wait_secs > 600 { return Err("Retry wait must be 0–600 seconds".into()); }
        if !(5..=600).contains(&self.timeout_secs) { return Err("Timeout must be 5–600 seconds".into()); }
        if self.user_agent.len() > 512 || self.user_agent.contains(['\r', '\n']) { return Err("Invalid user agent".into()); }
        if !matches!(self.proxy.mode.as_str(), "none" | "manual") { return Err("Invalid proxy mode".into()); }
        if self.proxy.mode == "manual" {
            let parsed = url::Url::parse(self.proxy.url.trim()).map_err(|_| "Enter a proxy such as http://host:8080")?;
            if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") || parsed.host_str().is_none() {
                return Err("Proxy must be http://, https:// or socks5:// with a host".into());
            }
        }
        let fields = [&self.proxy.url, &self.proxy.username, &self.proxy.password, &self.proxy.bypass];
        if fields.iter().any(|field| field.len() > 2048 || field.contains(['\r', '\n'])) { return Err("Invalid proxy settings".into()); }
        if self.capture_types.len() > 300 || self.capture_types.iter().any(|ext| ext.is_empty() || ext.len() > 16 || !ext.chars().all(|c| c.is_ascii_alphanumeric())) {
            return Err("File types to take over must be letters and digits, like zip or mp4".into());
        }
        if self.site_logins.len() > 200 { return Err("Too many saved site logins".into()); }
        for login in &self.site_logins {
            if login.host.trim().is_empty() || login.host.len() > 253 || login.host.contains(['/', ' ', '\r', '\n']) {
                return Err("Each site login needs a host name such as example.com".into());
            }
            if login.username.len() > 512 || login.password.len() > 512 || login.username.contains(['\r', '\n']) || login.password.contains(['\r', '\n']) {
                return Err("Invalid site login".into());
            }
        }
        if self.capture_exclude_hosts.len() > 500 || self.capture_exclude_hosts.iter().any(|host| host.len() > 253) {
            return Err("Too many excluded sites".into());
        }
        if !matches!(self.duplicate_action.as_str(), "rename" | "overwrite") { return Err("Invalid duplicate file action".into()); }
        if self.scan_program.len() > 4096 || self.scan_args.len() > 1024 || self.scan_args.contains(['\r', '\n']) {
            return Err("Invalid virus scanner settings".into());
        }
        Ok(())
    }

    pub fn category_for(&self, name_or_url: &str) -> Option<String> {
        let name = crate::util::file_name_from_source(name_or_url);
        let extension = extension_of(if name.is_empty() { name_or_url } else { &name })?;
        self.category_extensions.iter()
            .find(|(_, values)| values.iter().any(|value| value.trim_start_matches('.').eq_ignore_ascii_case(&extension)))
            .map(|(category, _)| category.clone())
    }

    /// Folder for a category: explicit folder, then `<base>/<Category>` when
    /// organizing, otherwise the base download folder.
    pub fn category_dir(&self, category: Option<&str>) -> PathBuf {
        let base = PathBuf::from(&self.download_dir);
        let Some(category) = category.filter(|name| !name.is_empty()) else { return base };
        if let Some(directory) = self.category_directories.get(category).filter(|value| !value.trim().is_empty()) {
            return PathBuf::from(directory.trim());
        }
        if self.organize_by_category && self.category_extensions.contains_key(category) {
            return base.join(category);
        }
        base
    }

    /// aria2 global options derived from these settings.
    pub fn aria2_global_options(&self) -> Vec<(&'static str, String)> {
        let mut options = vec![
            ("max-concurrent-downloads", self.concurrent.to_string()),
            ("max-overall-download-limit", format!("{}K", self.effective_speed_limit_kib())),
            ("max-tries", self.max_tries.to_string()),
            ("retry-wait", self.retry_wait_secs.to_string()),
            ("timeout", self.timeout_secs.to_string()),
            ("connect-timeout", self.timeout_secs.min(15).to_string()),
            ("user-agent", self.effective_user_agent().to_string()),
            ("split", self.connections.to_string()),
            ("max-connection-per-server", aria2_server_connections(self.connections).to_string()),
            ("min-split-size", format!("{}M", self.min_split_size_mib)),
            ("dir", self.download_dir.clone()),
        ];
        if self.proxy.mode == "manual" && !self.proxy.url.trim().is_empty() {
            options.push(("all-proxy", self.proxy.url.trim().to_string()));
            options.push(("all-proxy-user", self.proxy.username.clone()));
            options.push(("all-proxy-passwd", self.proxy.password.clone()));
            options.push(("no-proxy", self.proxy.bypass.clone()));
        } else {
            options.push(("all-proxy", String::new()));
        }
        options
    }

    /// Extensions the browser extension should hand over to Namao.
    pub fn browser_capture_types(&self) -> Vec<String> {
        if !self.capture_types.is_empty() { return self.capture_types.clone(); }
        // Images open inline far more often than they are meant to be saved.
        let mut types: Vec<String> = self.category_extensions.iter()
            .filter(|(category, _)| category.as_str() != "Images")
            .flat_map(|(_, list)| list.iter().cloned()).collect();
        types.extend(["torrent", "metalink", "meta4"].map(String::from));
        types.sort();
        types.dedup();
        types
    }

    pub fn login_for(&self, host: &str) -> Option<&SiteLogin> {
        let host = host.to_ascii_lowercase();
        self.site_logins.iter().find(|login| {
            let wanted = login.host.trim().trim_start_matches("*.").to_ascii_lowercase();
            host == wanted || host.ends_with(&format!(".{wanted}"))
        })
    }
}

pub fn valid_category_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
}

/// Damaged settings must not keep the app from opening: set them aside and
/// start with the defaults.
pub fn load_settings_or_default(path: &Path, download_dir: &Path) -> Settings {
    load_settings(path, download_dir).unwrap_or_else(|error| {
        eprintln!("{error}. Using the default settings.");
        let _ = std::fs::rename(path, path.with_extension("damaged.json"));
        Settings::defaults(download_dir)
    })
}

fn load_settings(path: &Path, download_dir: &Path) -> Result<Settings, String> {
    let primary = load_json::<Settings>(path)?;
    let Some(settings) = primary else { return Ok(Settings::defaults(download_dir)) };
    let settings = settings.normalize();
    match settings.validate() {
        Ok(()) => Ok(settings),
        Err(primary_error) => {
            let backup = path.with_extension("bak");
            let restored = load_json::<Settings>(&backup)?
                .ok_or_else(|| format!("Invalid settings in {}: {primary_error}", path.display()))?
                .normalize();
            restored.validate().map_err(|error| format!("Invalid settings and backup: {primary_error}; {error}"))?;
            Ok(restored)
        }
    }
}

pub fn settings_backup_worthy(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Settings>(bytes).is_ok_and(|settings| settings.normalize().validate().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_settings_fall_back_to_the_defaults() {
        let dir = std::env::temp_dir().join(format!("namao-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, "{\"connections\":").unwrap();
        assert_eq!(load_settings_or_default(&path, &dir), Settings::defaults(&dir));
        assert!(!path.exists() && dir.join("settings.damaged.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn settings(dir: &Path) -> Settings { Settings::defaults(dir) }

    #[test]
    fn defaults_are_valid_and_limits_enforced() {
        let mut value = settings(Path::new("/tmp/dl"));
        assert!(value.validate().is_ok());
        value.connections = 0;
        assert!(value.validate().is_err());
        value.connections = 32;
        assert!(value.validate().is_ok());
        value.connections = 33;
        assert!(value.validate().is_err());
        value.connections = 8;
        value.proxy.mode = "manual".into();
        value.proxy.url = "ftp://bad".into();
        assert!(value.validate().is_err());
        value.proxy.url = "socks5://127.0.0.1:1080".into();
        assert!(value.validate().is_ok());
        value.duplicate_action = "explode".into();
        assert!(value.validate().is_err());
    }

    #[test]
    fn categories_route_into_folders() {
        let base = std::env::temp_dir().join("namao-cat");
        let mut value = settings(&base);
        assert_eq!(value.category_for("https://x.test/a.ZIP?token=1").as_deref(), Some("Compressed"));
        assert_eq!(value.category_for("https://x.test/song.mp3").as_deref(), Some("Music"));
        assert_eq!(value.category_for("https://x.test/unknown.xyz"), None);
        assert_eq!(value.category_dir(Some("Compressed")), base.join("Compressed"));
        assert_eq!(value.category_dir(None), base);
        value.organize_by_category = false;
        assert_eq!(value.category_dir(Some("Compressed")), base);
        let custom = std::env::temp_dir().join("namao-custom");
        value.category_directories.insert("Videos".into(), custom.to_string_lossy().into_owned());
        assert_eq!(value.category_dir(Some("Videos")), custom);
    }

    #[test]
    fn legacy_settings_migrate_limiter_and_audio_category() {
        let raw = r#"{"connections":8,"concurrent":3,"speedLimitKib":0,"downloadDir":"/tmp/x",
            "categoryExtensions":{"Audio":["mp3"]},"categoryDirectories":{"Audio":"/music"},"refreshSeconds":3}"#;
        let value: Settings = serde_json::from_str(raw).unwrap();
        let value = value.normalize();
        assert_eq!(value.speed_limiter_enabled, Some(false));
        assert_eq!(value.effective_speed_limit_kib(), 0);
        assert!(value.category_extensions.contains_key("Music"));
        assert_eq!(value.category_directories.get("Music").map(String::as_str), Some("/music"));
        assert!(value.validate().is_ok());
    }

    #[test]
    fn site_logins_match_subdomains() {
        let mut value = settings(Path::new("/tmp"));
        value.site_logins.push(SiteLogin { host: "example.com".into(), username: "u".into(), password: "p".into() });
        assert!(value.login_for("files.example.com").is_some());
        assert!(value.login_for("example.com").is_some());
        assert!(value.login_for("badexample.com").is_none());
    }

    #[test]
    fn per_server_connections_are_capped_at_sixteen() {
        assert_eq!(aria2_server_connections(32), 16);
        assert_eq!(aria2_server_connections(4), 4);
    }
}
