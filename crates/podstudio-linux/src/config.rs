//! XDG paths, persistent config (`~/.config/podstudio/config.json`), and runtime state paths.

use podstudio_core::AppConfig;
use std::env;
use std::fs;
use std::ffi::CString;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("podstudio");
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config").join("podstudio")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

fn var(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn cache_dir() -> PathBuf {
    var("XDG_CACHE_HOME")
        .or_else(|| var("HOME").map(|home| home.join(".cache")))
        // Nowhere: it fails to be created, instead of ending up in /tmp, where others could
        // have left one ready.
        .unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

pub fn runtime_dir() -> PathBuf {
    match var("XDG_RUNTIME_DIR") {
        Some(dir) => dir.join("podstudio"),
        None => cache_dir().join("podstudio/run"),
    }
}

/// Creates it, and fails if others can write there.
pub fn make_runtime_dir() -> io::Result<PathBuf> {
    let dir = runtime_dir();
    make_private(&dir)?;
    Ok(dir)
}

/// Where to leave code that will run: never in a folder that others can write to.
pub fn private_dir(name: &str) -> PathBuf {
    var("XDG_RUNTIME_DIR")
        .filter(|dir| is_private(dir) && lets_run(dir))
        .unwrap_or_else(cache_dir)
        .join("podstudio")
        .join(name)
}

/// The runtime folder has to be this user's, and closed to everyone else.
fn is_private(dir: &Path) -> bool {
    let ours = |m: fs::Metadata| m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0;
    fs::metadata(dir).is_ok_and(ours)
}

/// Some systems don't let anything run from there.
fn lets_run(dir: &Path) -> bool {
    let Ok(path) = CString::new(dir.as_os_str().as_bytes()) else { return false };
    let mut info = MaybeUninit::<libc::statvfs>::uninit();
    unsafe {
        libc::statvfs(path.as_ptr(), info.as_mut_ptr()) == 0
            && info.assume_init().f_flag & libc::ST_NOEXEC == 0
    }
}

/// Creates it for this user only, and makes sure that it is.
pub fn make_private(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let there = fs::symlink_metadata(dir)?;
    let ours = there.is_dir() && there.uid() == unsafe { libc::geteuid() };
    if !ours || there.mode() & 0o022 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "others can write there"));
    }
    Ok(())
}

pub fn state_file() -> PathBuf {
    runtime_dir().join("state.json")
}

pub fn sock_file() -> PathBuf {
    runtime_dir().join("cmd.sock")
}

pub fn load_config() -> AppConfig {
    if let Ok(raw) = fs::read_to_string(config_file()) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) {
    let dir = config_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(data) = serde_json::to_string_pretty(cfg) {
        let target = config_file();
        let tmp = target.with_extension("json.tmp");
        if fs::write(&tmp, data).is_ok() {
            let _ = fs::rename(&tmp, &target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_runtime_folder_open_to_others_is_not_private() {
        let dir = env::temp_dir().join(format!("podstudio-runtime-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (mode, private) in [(0o700, true), (0o755, false), (0o777, false)] {
            fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(is_private(&dir), private, "{mode:o}");
        }
        assert!(!is_private(Path::new("/tmp")), "someone else's");
        let _ = fs::remove_dir(&dir);
    }
}
