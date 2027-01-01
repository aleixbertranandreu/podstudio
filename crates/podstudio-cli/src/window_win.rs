//! The app's window on Windows: `podstudio-desktop.exe --window`, which is there only while
//! there's something to show. See `window.rs` for how they talk; it's the same on Linux.

use podstudio_core::{BleProximityEvent, DaemonCommand, MicTestProgress};
use podstudio_windows::WindowsPodStudioService;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub enum AskWin {
    Open,
    Toggle,
    ToggleAt(f64, f64),
    Popup(BleProximityEvent),
}

impl AskWin {
    fn message(&self) -> Value {
        match self {
            Self::Open => json!({ "show": "open" }),
            Self::Toggle => json!({ "show": "toggle" }),
            Self::ToggleAt(x, y) => json!({ "show": "toggle", "anchor": { "x": x, "y": y } }),
            Self::Popup(ev) => json!({ "popup": ev }),
        }
    }
}

/// A thread that failed while holding it leaves nothing half done here.
pub fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Ends the window if this program ends in any way, even if something kills it.
struct JobGuard(HANDLE);

impl JobGuard {
    fn create() -> Option<Self> {
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            Some(Self(job))
        }
    }

    fn assign(&self, child: &Child) {
        if let Some(raw) = child.raw_handle() {
            unsafe {
                let _ = AssignProcessToJobObject(self.0, HANDLE(raw));
            }
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct Running {
    program: Child,
    said: Lines<BufReader<ChildStdout>>,
    to: mpsc::UnboundedSender<Value>,
    state: watch::Sender<String>,
}

pub struct WindowWin {
    service: Arc<WindowsPodStudioService>,
    job: Option<JobGuard>,
    running: Option<Running>,
    pending: Option<AskWin>,
}

impl WindowWin {
    pub fn new(service: Arc<WindowsPodStudioService>) -> Self {
        Self {
            service,
            job: JobGuard::create(),
            running: None,
            pending: None,
        }
    }

    pub fn ask(&mut self, ask: AskWin) {
        if self.running.is_none() {
            self.running = self.start();
        }
        if let Some(running) = &self.running {
            if let Some(id) = running.program.id() {
                // Only the program the user is clicking on may take the keyboard, or whoever it
                // says. The window needs it to hide when the user goes elsewhere.
                unsafe {
                    let _ = AllowSetForegroundWindow(id);
                }
            }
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

    pub async fn follow(&mut self) {
        let Some(running) = &mut self.running else {
            return std::future::pending().await;
        };
        let Ok(Some(line)) = running.said.next_line().await else {
            return self.ended().await;
        };
        let Ok(said) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        if said["shown"] == true {
            self.pending = None;
        }
        let Some(id) = said["id"].as_u64() else {
            return;
        };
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

    async fn ended(&mut self) {
        let Some(running) = &mut self.running else {
            return;
        };
        let ok = running.program.wait().await.is_ok_and(|s| s.success());
        self.running = None;
        match self.pending.take() {
            Some(ask) if ok => {
                let next = match ask {
                    AskWin::Toggle => AskWin::Open,
                    other => other,
                };
                self.ask(next);
            }
            Some(_) => eprintln!("[window] podstudio-desktop.exe couldn't open"),
            None => {}
        }
    }

    fn start(&self) -> Option<Running> {
        let path = program();
        let spawned = Command::new(&path)
            .arg("--window")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .spawn();
        let mut program = match spawned {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[window] {}: {err}", path.display());
                return None;
            }
        };
        if let Some(ref job) = self.job {
            job.assign(&program);
        }
        let (stdin, stdout) = (program.stdin.take()?, program.stdout.take()?);
        let (to, asked) = mpsc::unbounded_channel();
        let (state, states) = watch::channel(self.state());
        tokio::spawn(write(stdin, states, asked));
        Some(Running {
            program,
            said: BufReader::new(stdout).lines(),
            to,
            state,
        })
    }
}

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

fn program() -> PathBuf {
    let name = "podstudio-desktop.exe";
    std::env::current_exe()
        .ok()
        .map(|me| me.with_file_name(name))
        .filter(|path| path.exists())
        .unwrap_or_else(|| name.into())
}
