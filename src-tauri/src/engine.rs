//! Private aria2 process: discovery, launch, JSON-RPC and graceful shutdown.

use crate::{settings::Settings, util};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::Mutex,
    time::Duration,
};

/// Well-known open trackers, added to every torrent to find more peers.
const PUBLIC_TRACKERS: [&str; 8] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://explodie.org:6969/announce",
    "https://tracker.tamersunion.org:443/announce",
];

pub struct Engine {
    client: reqwest::Client,
    data_dir: PathBuf,
    process: Mutex<Process>,
}

/// One run of aria2; replaced when the engine is restarted.
struct Process { port: u16, token: String, child: Child }

/// Bundled sidecar first (placed next to the app executable by the
/// installer), then any system installation.
pub fn find_aria2() -> Option<PathBuf> {
    let name = util::executable_name("aria2c");
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bundled = dir.join(&name);
            if bundled.is_file() { return Some(bundled); }
        }
    }
    util::find_executable("aria2c")
}

fn missing_engine_message() -> String {
    if cfg!(target_os = "linux") {
        "The aria2 download engine was not found. Install it with your package manager (for example: sudo apt install aria2) and restart Namao.".into()
    } else if cfg!(target_os = "macos") {
        "The bundled aria2 engine is missing. Reinstall Namao, or install aria2 with Homebrew (brew install aria2).".into()
    } else {
        "The bundled aria2 engine (aria2c.exe) is missing. Reinstall Namao.".into()
    }
}

impl Engine {
    pub fn spawn(data_dir: &Path, settings: &Settings) -> Result<Self, String> {
        let client = reqwest::Client::builder().no_proxy().build().map_err(|e| e.to_string())?;
        let process = Self::launch(data_dir, settings)?;
        Ok(Self { client, data_dir: data_dir.to_path_buf(), process: Mutex::new(process) })
    }

    /// Start aria2 again after it stopped by itself. It reloads its session,
    /// so unfinished downloads carry on.
    pub fn restart(&self, settings: &Settings) -> Result<(), String> {
        let mut process = self.process.lock().map_err(|e| e.to_string())?;
        if matches!(process.child.try_wait(), Ok(None)) { return Ok(()); }
        *process = Self::launch(&self.data_dir, settings)?;
        Ok(())
    }

    fn launch(data_dir: &Path, settings: &Settings) -> Result<Process, String> {
        let binary = find_aria2().ok_or_else(missing_engine_message)?;
        let session = data_dir.join("aria2.session");
        if !session.exists() { fs::write(&session, "").map_err(|e| e.to_string())?; }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        drop(listener);
        let token = uuid::Uuid::new_v4().simple().to_string();
        let log_path = data_dir.join("engine.log");
        let log = fs::OpenOptions::new().create(true).write(true).truncate(true)
            .open(&log_path).map_err(|e| e.to_string())?;
        util::restrict_permissions(&log_path, 0o600);

        let mut command = util::hidden_command(&binary);
        command
            .arg("--no-conf=true")
            .arg("--enable-rpc=true")
            .arg("--rpc-listen-all=false")
            .arg(format!("--rpc-listen-port={port}"))
            .arg(format!("--rpc-secret={token}"))
            .arg("--rpc-allow-origin-all=false")
            .arg("--rpc-max-request-size=64M")
            .arg(format!("--stop-with-process={}", std::process::id()))
            .arg("--continue=true")
            .arg("--always-resume=false")
            .arg("--follow-torrent=true")
            .arg("--follow-metalink=true")
            .arg("--save-session-interval=15")
            .arg("--auto-save-interval=2")
            // Pre-allocation blocks the whole engine on FAT32/exFAT drives, so files grow as they download.
            .arg("--file-allocation=none")
            .arg("--uri-selector=adaptive")
            .arg("--content-disposition-default-utf8=true")
            .arg("--disk-cache=64M")
            .arg("--piece-length=1M")
            .arg("--max-resume-failure-tries=5")
            .arg("--max-file-not-found=3")
            .arg("--max-download-result=2000")
            .arg("--http-accept-gzip=false")
            // BitTorrent: find peers quickly even for magnet links.
            .arg("--bt-save-metadata=true")
            .arg("--bt-max-peers=128")
            .arg("--bt-request-peer-speed-limit=20M")
            .arg("--bt-enable-lpd=true")
            .arg("--enable-dht=true")
            .arg("--enable-peer-exchange=true")
            .arg("--dht-entry-point=dht.transmissionbt.com:6881")
            .arg(format!("--bt-tracker={}", PUBLIC_TRACKERS.join(",")))
            .arg("--seed-time=0")
            .arg("--console-log-level=warn")
            .arg(format!("--dht-file-path={}", data_dir.join("dht.dat").display()))
            .arg(format!("--dht-file-path6={}", data_dir.join("dht6.dat").display()))
            .arg(format!("--input-file={}", session.display()))
            .arg(format!("--save-session={}", session.display()));
        for (key, value) in settings.aria2_global_options() {
            if value.is_empty() { continue; }
            command.arg(format!("--{key}={value}"));
        }
        let child = command
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::from(log))
            .spawn()
            .map_err(|error| format!("Could not start the download engine at {} ({error}). {}", binary.display(), missing_engine_message()))?;
        Ok(Process { port, token, child })
    }

    pub async fn rpc(&self, method: &str, args: Vec<Value>) -> Result<Value, String> {
        let (port, token) = self.address().ok_or("Download engine unavailable")?;
        let endpoint = format!("http://127.0.0.1:{port}/jsonrpc");
        let mut params = vec![json!(format!("token:{token}"))];
        params.extend(args);
        let body = json!({"jsonrpc": "2.0", "id": "namao", "method": format!("aria2.{method}"), "params": params});
        // Only connection-refused is retried (the engine may still be
        // starting); a timeout is never retried so that non-idempotent calls
        // such as addUri cannot run twice.
        for attempt in 0..15 {
            let result = self.client.post(&endpoint).json(&body)
                .timeout(Duration::from_secs(8)).send().await;
            match result {
                Ok(response) => {
                    let response: Value = response.json().await.map_err(|e| e.to_string())?;
                    if let Some(error) = response.get("error") {
                        return Err(error.get("message").and_then(Value::as_str).unwrap_or("aria2 RPC error").to_string());
                    }
                    return response.get("result").cloned().ok_or_else(|| "Missing aria2 RPC result".into());
                }
                Err(error) if error.is_connect() && attempt < 14 => {
                    if self.exited() { return Err("The download engine stopped unexpectedly".into()); }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                Err(error) => return Err(format!("Download engine unavailable: {error}")),
            }
        }
        Err("Download engine unavailable".into())
    }

    pub fn exited(&self) -> bool {
        self.process.lock().map(|mut process| matches!(process.child.try_wait(), Ok(Some(_)))).unwrap_or(true)
    }

    fn address(&self) -> Option<(u16, String)> {
        self.process.lock().ok().map(|process| (process.port, process.token.clone()))
    }

    /// Synchronous, minimal JSON-RPC call for shutdown paths where no async
    /// runtime is available.
    fn rpc_blocking(&self, method: &str) -> bool {
        let Some((port, token)) = self.address() else { return false };
        let body = json!({"jsonrpc": "2.0", "id": "namao", "method": format!("aria2.{method}"), "params": [format!("token:{token}")]}).to_string();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(800)) else { return false };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let request = format!(
            "POST /jsonrpc HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            port, body.len(), body
        );
        if stream.write_all(request.as_bytes()).is_err() { return false; }
        let mut response = Vec::new();
        let _ = stream.take(64 * 1024).read_to_end(&mut response);
        String::from_utf8_lossy(&response).contains("\"result\"")
    }

    /// Ask aria2 to save its session and exit; force-kill only as a fallback.
    pub fn shutdown(&self) {
        if self.exited() { return; }
        self.rpc_blocking("saveSession");
        self.rpc_blocking("shutdown");
        let Ok(mut process) = self.process.lock() else { return };
        let child = &mut process.child;
        for _ in 0..30 {
            if let Ok(Some(_)) = child.try_wait() { return; }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Engine {
    fn drop(&mut self) { self.shutdown(); }
}
