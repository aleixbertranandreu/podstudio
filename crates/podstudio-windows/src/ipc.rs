//! Windows Named Pipe IPC (`\\.\pipe\podstudio`) mirroring Linux's Unix socket IPC.
//!
//! Allows `podstudio.exe` CLI commands (`anc`, `transparency`, `adaptive`, `off`, `cycle`,
//! `toggle`, `open`, `popup`, `status`, `watch`) to talk to the running tray daemon.

#[cfg(windows)]
use crate::config::PIPE_NAME;
use serde_json::Value;

/// Sends a single JSON-line command to the running Windows daemon over `\\.\pipe\podstudio`.
#[cfg(windows)]
pub fn send_ipc(payload: &Value) -> Option<Value> {
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};

    let mut pipe = OpenOptions::new().read(true).write(true).open(PIPE_NAME).ok()?;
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

/// Returns true if a Windows `podstudio app` daemon is already listening on `\\.\pipe\podstudio`.
#[cfg(windows)]
pub fn is_running() -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Pipes::WaitNamedPipeW;
    unsafe { WaitNamedPipeW(&HSTRING::from(PIPE_NAME), 100).as_bool() }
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

    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        let mut opts = ServerOptions::new();
        opts.first_pipe_instance(first);
        let Ok(server) = opts.create(PIPE_NAME) else {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            first = false;
            continue;
        };
        first = false;

        if server.connect().await.is_err() {
            continue;
        }
        let h = handler.clone();
        tokio::spawn(async move {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            if let Ok(Some(line)) = lines.next_line().await {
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
