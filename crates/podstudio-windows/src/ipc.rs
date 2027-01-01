//! Windows Named Pipe IPC (`\\.\pipe\podstudio`) mirroring Linux's Unix socket IPC.
//!
//! Allows `podstudio.exe` CLI commands (`anc`, `transparency`, `adaptive`, `off`, `cycle`,
//! `toggle`, `open`, `popup`, `status`, `watch`) to talk to the running tray daemon.

#[cfg(windows)]
use crate::config::pipe_name;
use serde_json::Value;

/// Sends a single JSON-line command to the running Windows daemon over its pipe.
#[cfg(windows)]
pub fn send_ipc(payload: &Value) -> Option<Value> {
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::fs::OpenOptionsExt;

    /// `SECURITY_IDENTIFICATION`: whoever answers can know who asks, but not act for them.
    const IDENTIFICATION: u32 = 0x0001_0000;
    let open = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(IDENTIFICATION)
            .open(pipe_name())
    };
    // It's busy for a moment while it takes another command.
    let mut pipe = open().ok().or_else(|| {
        (0..10).find_map(|_| {
            is_running().then(|| std::thread::sleep(std::time::Duration::from_millis(30)))?;
            open().ok()
        })
    })?;
    let line = format!("{payload}\n");
    pipe.write_all(line.as_bytes()).ok()?;
    pipe.flush().ok()?;
    let mut reader = BufReader::new(pipe);
    let mut resp = String::new();
    reader.read_line(&mut resp).ok()?;
    serde_json::from_str(resp.trim()).ok()
}

#[cfg(not(windows))]
pub fn send_ipc(_payload: &Value) -> Option<Value> {
    None
}

/// Returns true if a Windows `podstudio app` daemon is already listening on its pipe.
#[cfg(windows)]
pub fn is_running() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Pipes::WaitNamedPipeW;
    unsafe { WaitNamedPipeW(&HSTRING::from(pipe_name()), 100).as_bool() }
}

#[cfg(not(windows))]
pub fn is_running() -> bool {
    false
}

/// Runs the async Windows Named Pipe server inside Tokio.
#[cfg(windows)]
pub async fn serve_pipe<F, Fut>(
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handler: F,
) where
    F: Fn(Value) -> Fut + Send + Sync + Clone + 'static,
    Fut: std::future::Future<Output = Value> + Send + 'static,
{
    use std::sync::atomic::Ordering;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ServerOptions;

    let name = pipe_name();
    let wait = std::time::Duration::from_secs(1);
    let mut next = None;
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        // Nobody else may answer in the app's name.
        let server = match next.take() {
            Some(server) => server,
            None => match ServerOptions::new().first_pipe_instance(first).create(&name) {
                Ok(server) => server,
                Err(err) => {
                    eprintln!("[commands] {err}");
                    tokio::time::sleep(wait).await;
                    continue;
                }
            },
        };
        first = false;
        if server.connect().await.is_err() {
            continue;
        }
        // There's always one waiting, so the next command finds it.
        next = ServerOptions::new().create(&name).ok();
        let h = handler.clone();
        tokio::spawn(async move {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let asked = tokio::time::timeout(wait * 5, lines.next_line()).await;
            if let Ok(Ok(Some(line))) = asked {
                if let Ok(val) = serde_json::from_str::<Value>(line.trim()) {
                    let resp = h(val).await;
                    let _ = writer.write_all(format!("{resp}\n").as_bytes()).await;
                    let _ = writer.flush().await;
                }
            }
        });
    }
}

#[cfg(not(windows))]
pub async fn serve_pipe<F, Fut>(
    _stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _handler: F,
) where
    F: Fn(Value) -> Fut + Send + Sync + Clone + 'static,
    Fut: std::future::Future<Output = Value> + Send + 'static,
{
}
