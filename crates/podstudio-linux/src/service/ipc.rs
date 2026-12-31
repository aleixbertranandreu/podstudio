//! The socket that the `podstudio` command and bars use.

use super::*;

impl LinuxPodStudioService {
    /// Answers a line another program sent.
    pub(super) async fn answer(self: &Arc<Self>, line: &str) -> Value {
        let mut out = if line.contains("\"toggle_popover\"") {
            self.toggle_window();
            json!({ "ok": true })
        } else if line.contains("\"open_popover\"") {
            let _ = self.events.send(PodStudioEvent::OpenPopover);
            json!({ "ok": true })
        } else if line.contains("\"show_popup\"") {
            self.reply(self.show_popup())
        } else {
            match serde_json::from_str::<DaemonCommand>(line) {
                // Only whoever is looking at the app measures.
                Ok(DaemonCommand::SetHeartRate { .. }) => self.reply(Err(Failure::Unsupported)),
                Ok(cmd) => self.execute(cmd).await,
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            }
        };
        if let Some(state) = out.get_mut("state") {
            hide_heart(state);
        }
        out
    }

    pub(super) async fn serve_ipc(self: Arc<Self>) {
        if let Err(e) = config::make_runtime_dir() {
            eprintln!("No commands: {}: {e}", config::runtime_dir().display());
            return;
        }
        let sock_path = config::sock_file();
        let _ = fs::remove_file(&sock_path);

        let Ok(listener) = UnixListener::bind(&sock_path) else {
            return;
        };
        let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));

        while !self.stop.load(Ordering::Relaxed) {
            match tokio::time::timeout(Duration::from_millis(250), listener.accept()).await {
                Ok(Ok((stream, _))) => {
                    let me = self.clone();
                    tokio::spawn(async move {
                        let (r, mut w) = stream.into_split();
                        let mut reader = BufReader::new(r);
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.is_err() || line.trim().is_empty() {
                            return;
                        }
                        if line.contains("\"watch\"") {
                            let mut panel = me.watch_panel();
                            loop {
                                let now = panel.borrow_and_update().clone();
                                if w.write_all(format!("{now}\n").as_bytes()).await.is_err() {
                                    return;
                                }
                                tokio::select! {
                                    changed = panel.changed() => if changed.is_err() { return },
                                    // Nothing else is expected: it closed.
                                    _ = reader.read_line(&mut line) => return,
                                }
                            }
                        }
                        let resp = me.answer(line.trim()).await;
                        let _ = w.write_all(format!("{resp}\n").as_bytes()).await;
                    });
                }
                _ => continue,
            }
        }
        let _ = fs::remove_file(&sock_path);
    }
}

/// The heart rate stays in the app: other programs get the state without it.
pub(super) fn hide_heart(state: &mut Value) {
    state["aap"]["heart"] = json!(podstudio_core::heart::HeartRate::default());
}

/// The `podstudio` command up to 2.3 can't read a state without this, and it's often updated
/// apart from the app.
pub(super) fn suit_old_command(state: &mut Value) {
    state["aap"]["custom_transparency"] = json!({
        "enabled": false, "amplification": 0.0, "balance": 0.0, "tone": 0.0,
        "ambient_noise_reduction": 0.0, "conversation_boost": false,
    });
}
