//! Private folders for unfinished downloads. Each download gets its own, so
//! moving the result out and deleting the folder leaves nothing behind.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

const PREFIX: &str = "namao-";
/// Moves run one at a time: it is faster on hard drives, and two downloads
/// can't pick the same free file name.
static MOVES: Mutex<()> = Mutex::new(());

/// A new folder name inside `base`. `hidden` is for folders that sit among the user's files.
pub fn new_path(base: &Path, hidden: bool) -> PathBuf {
    base.join(format!("{}{PREFIX}{}", if hidden { "." } else { "" }, uuid::Uuid::new_v4().simple()))
}

/// Only folders that Namao named itself may ever be deleted.
fn is_staging(path: &Path) -> bool {
    path.is_absolute() && path.file_name().and_then(|name| name.to_str())
        .and_then(|name| name.trim_start_matches('.').strip_prefix(PREFIX))
        .is_some_and(|id| id.len() == 32 && id.chars().all(|ch| ch.is_ascii_hexdigit()))
}

/// Create a folder for one download in the user's temporary folder. Returns
/// `None` when none is set or it can't be used (for example an unplugged
/// drive); the download then goes straight to its destination.
pub fn create(temp_dir: &str) -> Option<PathBuf> {
    if temp_dir.trim().is_empty() { return None; }
    let path = new_path(Path::new(temp_dir.trim()), false);
    match fs::create_dir_all(&path) {
        Ok(()) => Some(path),
        Err(error) => { eprintln!("Temporary folder {temp_dir} can't be used: {error}"); None }
    }
}

/// Make sure files can be written to a folder the user picked.
pub fn check(temp_dir: &str) -> Result<(), String> {
    let probe = new_path(Path::new(temp_dir), false);
    fs::create_dir_all(&probe).and_then(|()| fs::write(probe.join("test"), b"ok"))
        .map_err(|error| format!("Cannot use the temporary folder {temp_dir}: {error}"))?;
    fs::remove_dir_all(&probe).map_err(|error| format!("Cannot delete files in {temp_dir}: {error}"))
}

/// Delete a private folder in the background. Windows may keep a file locked
/// for a moment after a program closes it, so this tries for a while.
pub fn discard(path: &str) {
    let path = PathBuf::from(path);
    if !is_staging(&path) { return; }
    std::thread::spawn(move || {
        for _ in 0..20 {
            match fs::remove_dir_all(&path) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
        eprintln!("Could not delete {}", path.display());
    });
}

/// `name.zip` → `name.1.zip`, the way the download engine numbers files.
fn free_name(dir: &Path, name: &OsString) -> OsString {
    if fs::symlink_metadata(dir.join(name)).is_err() { return name.clone(); }
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or(name).to_os_string();
    (1..).map(|number| {
        let mut next = stem.clone();
        next.push(format!(".{number}"));
        if let Some(extension) = path.extension() { next.push("."); next.push(extension); }
        next
    }).find(|next| fs::symlink_metadata(dir.join(next)).is_err()).unwrap_or_else(|| name.clone())
}

/// Returns true when the file was renamed, false when it had to be copied to another drive.
fn place(from: &Path, to: &Path) -> std::io::Result<bool> {
    if let Some(parent) = to.parent() { fs::create_dir_all(parent)?; }
    if fs::rename(from, to).is_ok() { return Ok(true); }
    let mut part = to.as_os_str().to_os_string();
    part.push(".namao-part");
    let part = PathBuf::from(part);
    // The final name only appears once the whole file is there.
    fs::copy(from, &part).and_then(|_| fs::rename(&part, to)).inspect_err(|_| { let _ = fs::remove_file(&part); })?;
    Ok(false)
}

/// Move finished files from their private folder into `destination`, keeping
/// the folders inside it, and return their new paths. When something fails
/// everything is put back, so it can be tried again.
pub fn move_into(files: &[String], staging: &Path, destination: &Path, overwrite: bool) -> Result<Vec<String>, String> {
    let _one_at_a_time = MOVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut names: BTreeMap<OsString, OsString> = BTreeMap::new();
    let mut done: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    let mut result = Vec::new();
    for raw in files {
        let from = PathBuf::from(raw);
        let Ok(relative) = from.strip_prefix(staging) else { result.push(raw.clone()); continue };
        let mut parts = relative.components();
        let Some(first) = parts.next().map(|part| part.as_os_str().to_os_string()) else { continue };
        let name = names.entry(first.clone())
            .or_insert_with(|| if overwrite { first } else { free_name(destination, &first) }).clone();
        let rest = parts.as_path();
        let to = if rest.as_os_str().is_empty() { destination.join(name) } else { destination.join(name).join(rest) };
        match place(&from, &to) {
            Ok(renamed) => {
                result.push(to.to_string_lossy().into_owned());
                done.push((from, to, renamed));
            }
            Err(error) => {
                for (from, to, renamed) in done {
                    let _ = if renamed { fs::rename(&to, &from) } else { fs::remove_file(&to) };
                }
                return Err(format!("Could not move {} to {}: {error}", from.file_name().unwrap_or_default().to_string_lossy(), destination.display()));
            }
        }
    }
    if result.is_empty() { return Err("The downloaded file was not found in the temporary folder".into()); }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let path = std::env::temp_dir().join(format!("staging-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn text(path: &Path) -> String { path.to_string_lossy().into_owned() }

    #[test]
    fn finished_files_move_out_and_never_replace_others() {
        let root = folder();
        let (staging, destination) = (new_path(&root, false), root.join("done"));
        fs::create_dir_all(staging.join("Show/Extras")).unwrap();
        fs::create_dir_all(destination.join("Show")).unwrap();
        fs::write(destination.join("a.zip"), "old").unwrap();
        fs::write(staging.join("a.zip"), "new").unwrap();
        fs::write(staging.join("Show/1.mkv"), "one").unwrap();
        fs::write(staging.join("Show/Extras/2.mkv"), "two").unwrap();
        let moved = move_into(&[text(&staging.join("a.zip"))], &staging, &destination, false).unwrap();
        assert_eq!(moved, [text(&destination.join("a.1.zip"))]);
        assert_eq!(fs::read_to_string(destination.join("a.zip")).unwrap(), "old");
        // Files of one torrent stay together under one new name.
        let files = [text(&staging.join("Show/1.mkv")), text(&staging.join("Show/Extras/2.mkv"))];
        move_into(&files, &staging, &destination, false).unwrap();
        assert_eq!(fs::read_to_string(destination.join("Show.1/Extras/2.mkv")).unwrap(), "two");
        fs::write(staging.join("a.zip"), "newer").unwrap();
        move_into(&[text(&staging.join("a.zip"))], &staging, &destination, true).unwrap();
        assert_eq!(fs::read_to_string(destination.join("a.zip")).unwrap(), "newer");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_move_puts_everything_back() {
        let root = folder();
        let (staging, destination) = (new_path(&root, false), root.join("done"));
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("1.bin"), "one").unwrap();
        let files = [text(&staging.join("1.bin")), text(&staging.join("missing.bin"))];
        assert!(move_into(&files, &staging, &destination, false).is_err());
        assert!(staging.join("1.bin").exists() && !destination.join("1.bin").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_private_folders_can_be_deleted() {
        let root = folder();
        assert!(is_staging(&new_path(&root, false)) && is_staging(&new_path(&root, true)));
        assert!(!is_staging(&root) && !is_staging(&root.join("namao-photos")) && !is_staging(Path::new("")));
        assert!(create("").is_none());
        check(&text(&root)).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }
}
