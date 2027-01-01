//! The other side of the window on Linux and Windows: `podstudio app`, which holds the
//! headphones, Bluetooth/audio service, and tray icon, and starts this window process only
//! when there's something to show. What they say to each other is in
//! `crates/podstudio-cli/src/window.rs`.

use podstudio_core::state::BleProximityEvent;
use podstudio_core::DaemonCommand;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, watch};

/// What the tray/daemon app asks the window for.
pub enum Asked {
    State(Value),
    MicTest(Value),
    Popup(BleProximityEvent),
    Open,
    Toggle,
    ToggleAt(f64, f64),
}

pub struct Remote {
    state: watch::Sender<Value>,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Value>>>,
    last_id: AtomicU64,
}

impl Remote {
    /// Listens to `podstudio app` until it exits, and calls `on` with each request.
    pub fn listen(
        on: impl Fn(Asked) + Send + 'static,
        gone: impl FnOnce() + Send + 'static,
    ) -> Arc<Self> {
        let me = Arc::new(Self {
            state: watch::Sender::new(Value::Null),
            waiting: Mutex::default(),
            last_id: AtomicU64::new(0),
        });
        let remote = me.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                let Ok(said) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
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
            return serde_json::from_value(said["popup"].take())
                .ok()
                .map(Asked::Popup);
        }
        if let (Some(x), Some(y)) = (said["anchor"]["x"].as_f64(), said["anchor"]["y"].as_f64()) {
            if said["show"].as_str() == Some("toggle") {
                return Some(Asked::ToggleAt(x, y));
            }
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
        let there = tokio::time::timeout(
            Duration::from_secs(3),
            state.wait_for(|s| !s.is_null()),
        )
        .await;
        there
            .ok()
            .and_then(Result::ok)
            .map(|s| s.clone())
            .unwrap_or(Value::Null)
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

/// Hands execution over to `podstudio app` so the web engine doesn't sit idle in the tray.
pub fn hand_over() -> ! {
    let bin = if cfg!(windows) {
        "podstudio.exe"
    } else {
        "podstudio"
    };
    let beside = std::env::current_exe().ok().map(|me| me.with_file_name(bin));
    let path = beside.filter(|p| p.exists()).unwrap_or_else(|| bin.into());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new(&path)
            .arg("app")
            .args(std::env::args_os().skip(1))
            .exec();
        eprintln!(
            "PodStudio needs its `podstudio` command, which comes with it. {}: {err}",
            path.display()
        );
        std::process::exit(1)
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        match Command::new(&path)
            .arg("app")
            .args(std::env::args_os().skip(1))
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
        {
            Ok(_) => std::process::exit(0),
            Err(err) => {
                eprintln!(
                    "PodStudio needs `podstudio.exe` beside it. {}: {err}",
                    path.display()
                );
                std::process::exit(1)
            }
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(matches!(
            remote.take(json!({ "show": "toggle", "anchor": { "x": 1800.0, "y": 1040.0 } })),
            Some(Asked::ToggleAt(x, y)) if (x - 1800.0).abs() < 0.1 && (y - 1040.0).abs() < 0.1
        ));
        assert!(matches!(remote.take(json!({ "state": { "a": 1 } })), Some(Asked::State(_))));
        assert_eq!(remote.state.borrow()["a"], 1);
        assert!(remote.take(json!({ "something": "newer" })).is_none());
    }
}
