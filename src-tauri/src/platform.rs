//! Operating-system integration: opening files, power actions and process trees.

use crate::util::hidden_command;
use std::{path::Path, process::{Child, Stdio}};

pub fn open_path(path: &Path) -> Result<(), String> {
    tauri_plugin_opener::open_path(path, None::<&str>).map_err(|error| format!("Could not open {}: {error}", path.display()))
}

/// Show a file selected in Finder / Explorer / the desktop file manager.
pub fn reveal_path(path: &Path) -> Result<(), String> {
    if path.is_file() {
        tauri_plugin_opener::reveal_item_in_dir(path).map_err(|error| format!("Could not show {}: {error}", path.display()))
    } else if path.is_dir() {
        open_path(path)
    } else {
        Err(format!("{} no longer exists", path.display()))
    }
}

/// Start a program that needs an administrator. Windows asks for permission
/// first, and this returns once that is answered. Starting such a program the
/// usual way fails without asking.
#[cfg(windows)]
pub fn run_as_administrator(program: &Path, arguments: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{System::Com, UI::{Shell, WindowsAndMessaging::SW_SHOWNORMAL}};
    const ERROR_CANCELLED: i32 = 1223;
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, parameters) = (wide("runas".as_ref()), wide(program.as_os_str()), wide(arguments.as_ref()));
    // SAFETY: the strings outlive the call, and COM is only released when it was set up here.
    unsafe {
        let com = Com::CoInitializeEx(std::ptr::null(), (Com::COINIT_APARTMENTTHREADED | Com::COINIT_DISABLE_OLE1DDE) as u32);
        let mut info: Shell::SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<Shell::SHELLEXECUTEINFOW>() as u32;
        info.fMask = Shell::SEE_MASK_NOASYNC | Shell::SEE_MASK_FLAG_NO_UI; // Namao shows the error itself.
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = parameters.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        let started = Shell::ShellExecuteExW(&mut info) != 0;
        let error = std::io::Error::last_os_error();
        if com >= 0 { Com::CoUninitialize(); }
        match started {
            true => Ok(()),
            false if error.raw_os_error() == Some(ERROR_CANCELLED) => Err("Namao needs your permission to install the update.".into()),
            false => Err(format!("Could not start the installer: {error}")),
        }
    }
}

pub const POWER_ACTIONS: [&str; 5] = ["none", "shutdown", "sleep", "hibernate", "quit"];

/// Run an explicitly user-selected power action. No shell is involved.
pub fn power_action(action: &str) -> Result<(), String> {
    let spawn = |program: &str, args: &[&str]| -> Result<(), String> {
        let mut child = hidden_command(program).args(args)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .spawn().map_err(|error| format!("Could not run {program}: {error}"))?;
        std::thread::spawn(move || { let _ = child.wait(); });
        Ok(())
    };
    match action {
        #[cfg(target_os = "linux")]
        "shutdown" => spawn("systemctl", &["poweroff"]),
        #[cfg(target_os = "linux")]
        "sleep" => spawn("systemctl", &["suspend"]),
        #[cfg(target_os = "linux")]
        "hibernate" => spawn("systemctl", &["hibernate"]),
        #[cfg(target_os = "macos")]
        "shutdown" => spawn("osascript", &["-e", "tell application \"System Events\" to shut down"]),
        #[cfg(target_os = "macos")]
        "sleep" | "hibernate" => spawn("pmset", &["sleepnow"]),
        #[cfg(windows)]
        "shutdown" => spawn("shutdown", &["/s", "/t", "0"]),
        #[cfg(windows)]
        "sleep" => spawn("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
        #[cfg(windows)]
        "hibernate" => spawn("shutdown", &["/h"]),
        "none" | "quit" => Ok(()),
        _ => Err("This power action is not supported on this system".into()),
    }
}

/// Put a helper in its own process group (Unix) so it and its children can
/// be stopped together.
pub fn isolate_process_group(command: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

/// Stop a helper and every process it started (for example ffmpeg under yt-dlp).
pub fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = hidden_command("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

/// Run the configured virus scanner on a finished file. `[FILE]` in the
/// argument template is replaced by the path; arguments are split on spaces
/// and passed directly (never through a shell).
pub fn run_scanner(program: &str, template: &str, file: &Path) -> Result<(), String> {
    if program.trim().is_empty() { return Ok(()); }
    let file_arg = file.to_string_lossy().into_owned();
    let mut args: Vec<String> = template.split_whitespace()
        .map(|part| part.replace("[FILE]", &file_arg)).collect();
    if !template.contains("[FILE]") { args.push(file_arg); }
    let mut child = hidden_command(program.trim()).args(&args)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|error| format!("Virus scanner could not start: {error}"))?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}
