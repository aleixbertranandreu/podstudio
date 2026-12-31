//! The window, in a program of its own: it carries a whole web engine, so it's only there
//! while someone looks at it. `podstudio-desktop --window` ends by itself a while after being
//! hidden.
//!
//! They talk through its standard input and output, a JSON per line, so nothing else can
//! listen: the heart rate goes this way. To the window: `state`, `mic_test`, `popup`, `show`
//! and `reply`. From it: `shown`, `command` and `test_mic`. See `apps/desktop/src-tauri/src/remote.rs`.

use podstudio_core::state::BleProximityEvent;
use podstudio_core::DaemonCommand;
use podstudio_linux::{LinuxPodStudioService, MicTestProgress};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};

pub enum Ask {
    Open,
    Toggle,
    Popup(BleProximityEvent),
}

impl Ask {
    fn message(&self) -> Value {
        match self {
            Self::Open => json!({ "show": "open" }),
            Self::Toggle => json!({ "show": "toggle" }),
            Self::Popup(ev) => json!({ "popup": ev }),
        }
    }
}

struct Running {
    program: Child,
    said: Lines<BufReader<ChildStdout>>,
    to: mpsc::UnboundedSender<Value>,
    state: watch::Sender<String>,
}

pub struct Window {
    service: Arc<LinuxPodStudioService>,
    running: Option<Running>,
    /// Asked for and not shown yet.
    pending: Option<Ask>,
}

impl Window {
    pub fn new(service: Arc<LinuxPodStudioService>) -> Self {
        Self { service, running: None, pending: None }
    }

    /// Shows or hides it, starting it if it isn't there.
    pub fn ask(&mut self, ask: Ask) {
        if self.running.is_none() {
            self.running = self.start();
        }
        if let Some(running) = &self.running {
            let _ = running.to.send(ask.message());
            self.pending = Some(ask);
        }
    }

    pub fn update(&self) {
        if let Some(running) = &self.running {
            running.state.send_replace(self.state());
        }
    }

    pub fn mic_test(&self, progress: &MicTestProgress) {
        if let Some(running) = &self.running {
            let _ = running.to.send(json!({ "mic_test": progress }));
        }
    }

    fn state(&self) -> String {
        json!({ "state": self.service.snapshot() }).to_string()
    }

    /// Waits for the window to say or need something. Forever without one.
    pub async fn follow(&mut self) {
        let Some(running) = &mut self.running else { return std::future::pending().await };
        let Ok(Some(line)) = running.said.next_line().await else {
            return self.ended().await;
        };
        // Libraries may write there too.
        let Ok(said) = serde_json::from_str::<Value>(&line) else { return };
        if said["shown"] == true {
            self.pending = None;
        }
        let Some(id) = said["id"].as_u64() else { return };
        let (service, to) = (self.service.clone(), running.to.clone());
        tokio::spawn(async move {
            let reply = if said["test_mic"] == true {
                match service.run_mic_test().await {
                    Ok(()) => json!({ "ok": true }),
                    Err(why) => json!({ "ok": false, "code": why.code() }),
                }
            } else {
                match serde_json::from_value::<DaemonCommand>(said["command"].clone()) {
                    Ok(cmd) => service.execute(cmd).await,
                    Err(err) => json!({ "ok": false, "error": err.to_string() }),
                }
            };
            let _ = to.send(json!({ "id": id, "reply": reply }));
        });
    }

    /// It ended, usually by itself. If it was just then that it was asked for, start again.
    async fn ended(&mut self) {
        let Some(running) = &mut self.running else { return };
        let ok = running.program.wait().await.is_ok_and(|s| s.success());
        self.running = None;
        match self.pending.take() {
            Some(ask) if ok => {
                // Hiding what's already gone would open it.
                self.ask(if matches!(ask, Ask::Toggle) { Ask::Open } else { ask });
            }
            Some(_) => eprintln!("[window] it couldn't open"),
            None => {}
        }
    }

    fn start(&self) -> Option<Running> {
        let path = program();
        let spawned = Command::new(&path)
            .arg("--window")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut program = match spawned {
            Ok(program) => program,
            Err(err) => {
                eprintln!("[window] {}: {err}", path.display());
                return None;
            }
        };
        let (stdin, stdout) = (program.stdin.take()?, program.stdout.take()?);
        let (to, asked) = mpsc::unbounded_channel();
        let (state, states) = watch::channel(self.state());
        tokio::spawn(write(stdin, states, asked));
        Some(Running { program, said: BufReader::new(stdout).lines(), to, state })
    }
}

/// Sends the state first and each time it changes, skipping the ones it had no time for.
async fn write(
    mut stdin: ChildStdin,
    mut states: watch::Receiver<String>,
    mut asked: mpsc::UnboundedReceiver<Value>,
) -> Option<()> {
    states.mark_changed();
    loop {
        let line = tokio::select! {
            biased;
            changed = states.changed() => {
                changed.ok()?;
                states.borrow_and_update().clone()
            }
            asked = asked.recv() => asked?.to_string(),
        };
        stdin.write_all(line.as_bytes()).await.ok()?;
        stdin.write_all(b"\n").await.ok()?;
    }
}

/// The window comes next to this program, unless only its folder is in PATH.
fn program() -> PathBuf {
    let name = "podstudio-desktop";
    std::env::current_exe()
        .ok()
        .map(|me| me.with_file_name(name))
        .filter(|path| path.exists())
        .unwrap_or_else(|| name.into())
}
