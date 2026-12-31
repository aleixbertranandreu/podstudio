//! The other side of the window on Linux: `podstudio app`, which has the headphones and the
//! tray icon, and starts this one when there's something to show. What they say to each other
//! is in `crates/podstudio-cli/src/window.rs`.

use podstudio_core::state::BleProximityEvent;
use podstudio_core::DaemonCommand;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

/// What the app asks the window for.
pub enum Asked {
    State(Value),
    MicTest(Value),
    Popup(BleProximityEvent),
    Open,
    Toggle,
}

pub struct Remote {
    state: watch::Sender<Value>,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    last_id: AtomicU64,
}

impl Remote {
    /// Listens to the app until it's gone, and calls `on` with what it asks.
    pub fn listen(on: impl Fn(Asked) + Send + 'static, gone: impl FnOnce() + Send + 'static) -> Arc<Self> {
        let me = Arc::new(Self {
            state: watch::Sender::new(Value::Null),
            waiting: Mutex::default(),
            last_id: AtomicU64::new(0),
        });
        let remote = me.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let Ok(said) = serde_json::from_str::<Value>(&line) else { continue };
                if let Some(asked) = remote.take(said) {
                    on(asked);
                }
            }
            gone();
        });
        me
    }

    fn take(&self, mut said: Value) -> Option<Asked> {
        if let Some(id) = said["id"].as_u64() {
            if let Some(waiting) = self.waiting.lock().unwrap().remove(&id) {
                let _ = waiting.send(said["reply"].take());
            }
            return None;
        }
        if said.get("state").is_some() {
            let state = said["state"].take();
            self.state.send_replace(state.clone());
            return Some(Asked::State(state));
        }
        if said.get("mic_test").is_some() {
            return Some(Asked::MicTest(said["mic_test"].take()));
        }
        if said.get("popup").is_some() {
            return serde_json::from_value(said["popup"].take()).ok().map(Asked::Popup);
        }
        match said["show"].as_str()? {
            "open" => Some(Asked::Open),
            "toggle" => Some(Asked::Toggle),
            _ => None,
        }
    }

    /// The last state. It's the first thing the app sends.
    pub async fn state(&self) -> Value {
        let mut state = self.state.subscribe();
        let there = tokio::time::timeout(Duration::from_secs(3), state.wait_for(|s| !s.is_null())).await;
        there.ok().and_then(Result::ok).map(|s| s.clone()).unwrap_or(Value::Null)
    }

    pub async fn run(&self, cmd: DaemonCommand) -> Value {
        self.ask(json!({ "command": cmd })).await
    }

    pub async fn test_mic(&self) -> Result<(), String> {
        let reply = self.ask(json!({ "test_mic": true })).await;
        if reply["ok"] == true {
            return Ok(());
        }
        Err(reply["code"].as_str().unwrap_or_default().into())
    }

    async fn ask(&self, mut what: Value) -> Value {
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        what["id"] = json!(id);
        let (reply, answer) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id, reply);
        say(&what);
        answer.await.unwrap_or_else(|_| json!({ "ok": false }))
    }

    /// Tells the app that it's done what it was asked to show or hide.
    pub fn shown(&self) {
        say(&json!({ "shown": true }));
    }
}

fn say(what: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{what}").and_then(|()| out.flush());
}

/// Becomes `podstudio app`. This program carries a web engine, too much to stay in the tray.
pub fn hand_over() -> ! {
    let mut tried = None;
    for (path, outside) in candidates() {
        let mut app = Command::new(&path);
        app.arg("app").args(std::env::args_os().skip(1));
        if outside {
            leave_appimage(&mut app);
        }
        // Only comes back if it couldn't.
        tried = Some(format!("{}: {}", path.display(), app.exec()));
    }
    eprintln!("PodStudio needs its `podstudio` command, which comes with it. {}", tried.unwrap_or_default());
    std::process::exit(1)
}

/// Where `podstudio` may be, and whether it's out of the AppImage this is running from.
fn candidates() -> Vec<(PathBuf, bool)> {
    let beside = |program: PathBuf| program.with_file_name("podstudio");
    let mut found = Vec::new();
    // Next to the AppImage it needs nothing from it, so it isn't kept mounted. An AppImage
    // doesn't update what's next to it: only if it's from the same version.
    if let Some(path) = std::env::var_os("APPIMAGE").map(|a| beside(a.into())) {
        if is_this_version(&path) {
            found.push((path, true));
        }
    }
    if let Some(path) = std::env::current_exe().ok().map(beside).filter(|p| p.exists()) {
        found.push((path, false));
    }
    found.push(("podstudio".into(), false));
    found
}

fn is_this_version(path: &Path) -> bool {
    let version = concat!("podstudio ", env!("CARGO_PKG_VERSION"));
    Command::new(path)
        .arg("version")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == version)
}

/// Takes out of the environment what the AppImage put there for itself, and lets go of it.
fn leave_appimage(app: &mut Command) {
    let Some(mount) = std::env::var("APPDIR").ok().filter(|dir| !dir.is_empty()) else { return };
    for (name, value) in std::env::vars_os() {
        let Some(value) = value.to_str().filter(|v| v.contains(&mount)) else { continue };
        match without(value, &mount) {
            Some(rest) => app.env(name, rest),
            None => app.env_remove(name),
        };
    }
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GDK_BACKEND"] {
        app.env_remove(name);
    }
    unsafe {
        app.pre_exec(|| {
            // Its mount lasts while something it opened is open.
            libc::close_range(3, libc::c_uint::MAX, 0);
            Ok(())
        });
    }
}

/// A list of paths without the ones in `dir`. None if there are no others.
fn without(paths: &str, dir: &str) -> Option<String> {
    let rest: Vec<&str> = paths.split(':').filter(|p| !p.is_empty() && !p.contains(dir)).collect();
    (!rest.is_empty()).then(|| rest.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_appimage_out_of_the_paths() {
        let mount = "/tmp/.mount_PodStuAb";
        let path = format!("{mount}/usr/bin:/usr/bin:/bin");
        assert_eq!(without(&path, mount).as_deref(), Some("/usr/bin:/bin"));
        assert_eq!(without(&format!("{mount}/usr/lib:"), mount), None);
    }

    #[test]
    fn answers_reach_whoever_asked() {
        let remote = Remote {
            state: watch::Sender::new(Value::Null),
            waiting: Mutex::default(),
            last_id: AtomicU64::new(0),
        };
        let (reply, mut answer) = oneshot::channel();
        remote.waiting.lock().unwrap().insert(7, reply);
        assert!(remote.take(json!({ "id": 7, "reply": { "ok": true } })).is_none());
        assert_eq!(answer.try_recv().unwrap(), json!({ "ok": true }));
        assert!(matches!(remote.take(json!({ "show": "toggle" })), Some(Asked::Toggle)));
        assert!(matches!(remote.take(json!({ "state": { "a": 1 } })), Some(Asked::State(_))));
        assert_eq!(remote.state.borrow()["a"], 1);
        assert!(remote.take(json!({ "something": "newer" })).is_none());
    }
}
