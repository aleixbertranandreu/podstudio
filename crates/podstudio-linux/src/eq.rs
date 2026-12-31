//! System-wide equalizer: a PipeWire filter-chain in its own process.
//!
//! WirePlumber (0.5+) treats it as a "smart filter": it places the filter in
//! front of the headphones' output and nothing else, so the default output,
//! its volume and every other device stay as they are. When the process ends,
//! the audio goes straight to the headphones again.

use podstudio_core::EqConfig;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use std::time::Duration;

const NODE: &str = "podstudio_eq";
/// (filter, frequency, Q) per band.
const BANDS: [(&str, f32, f32); 5] = [
    ("bq_lowshelf", 60.0, 0.7),
    ("bq_peaking", 230.0, 1.0),
    ("bq_peaking", 910.0, 1.0),
    ("bq_peaking", 3600.0, 1.0),
    ("bq_highshelf", 14000.0, 0.7),
];
const MAX_DB: f32 = 12.0;

/// How the configuration of a filter's process starts, up to its own module.
pub(crate) const FILTER_BASE: &str = "context.properties = { log.level = 0 }
context.spa-libs = {
  audio.convert.* = audioconvert/libspa-audioconvert
  support.* = support/libspa-support
}
context.modules = [
  { name = libpipewire-module-rt flags = [ ifexists nofail ] }
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-adapter }";

/// Smart filters need WirePlumber 0.5.
pub fn is_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let output = |prog: &str| {
            let out = Command::new(prog).arg("--version").output().ok()?;
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        output("pipewire").is_some()
            && output("wireplumber").is_some_and(|v| supports_smart_filters(&v))
    })
}

/// `version` is the output of `wireplumber --version`.
fn supports_smart_filters(version: &str) -> bool {
    version
        .split_whitespace()
        .filter_map(|word| {
            let mut parts = word.split('.').map(|p| p.parse::<u32>().ok());
            Some((parts.next()??, parts.next()??))
        })
        .next_back()
        .is_some_and(|v| v >= (0, 5))
}

/// Lowers everything by the largest boost so boosted bands can't clip.
fn preamp(bands: &[f32; 5]) -> f32 {
    let boost = bands.iter().copied().fold(0.0f32, f32::max);
    10f32.powf(-boost / 20.0)
}

fn clamped(cfg: &EqConfig) -> [f32; 5] {
    cfg.bands_db.map(|db| {
        if db.is_finite() {
            db.clamp(-MAX_DB, MAX_DB)
        } else {
            0.0
        }
    })
}

fn render_config(sink: &str, bands: &[f32; 5]) -> String {
    let mut nodes = format!(
        "          {{ type = builtin name = pre label = linear control = {{ \"Mult\" = {:.4} \"Add\" = 0.0 }} }}\n",
        preamp(bands)
    );
    let mut links = String::new();
    let mut previous = "pre".to_string();
    for (i, ((label, freq, q), gain)) in BANDS.iter().zip(bands).enumerate() {
        let name = format!("band_{}", i + 1);
        nodes += &format!(
            "          {{ type = builtin name = {name} label = {label} control = {{ \"Freq\" = {freq:.1} \"Q\" = {q:.1} \"Gain\" = {gain:.2} }} }}\n"
        );
        links += &format!(
            "          {{ output = \"{previous}:Out\" input = \"{name}:In\" }}\n"
        );
        previous = name;
    }
    format!(
        r#"# Written by PodStudio while the equalizer is on.
{FILTER_BASE}
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "PodStudio Equalizer"
      filter.graph = {{
        nodes = [
{nodes}        ]
        links = [
{links}        ]
      }}
      audio.channels = 2
      audio.position = [ FL FR ]
      capture.props = {{
        node.name = "{NODE}"
        media.class = Audio/Sink
        filter.smart = true
        filter.smart.name = "podstudio-eq"
        filter.smart.target = {{ node.name = "{sink}" }}
      }}
      playback.props = {{ node.name = "{NODE}_out" node.passive = true }}
    }}
  }}
]
"#
    )
}

/// Earlier builds left a drop-in here that loaded the filter in PipeWire itself.
fn remove_legacy_dropin() {
    if let Ok(home) = std::env::var("HOME") {
        let _ = fs::remove_file(
            PathBuf::from(home).join(".config/pipewire/pipewire.conf.d/99-podstudio-eq.conf"),
        );
    }
}

/// Ends with us: call it from a thread that lasts, since the kernel follows that one.
pub(crate) fn start_filter(path: &Path, config: &str, env: &[(&str, &OsStr)]) -> io::Result<Child> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, config)?;
    let mut cmd = Command::new("pipewire");
    cmd.arg("-c")
        .arg(path)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    // A bad config or an unreachable PipeWire ends the process right away.
    std::thread::sleep(Duration::from_millis(250));
    match child.try_wait()? {
        None => Ok(child),
        Some(_) => Err(io::Error::other("the filter process ended")),
    }
}

pub(crate) fn end(child: &mut Child) {
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let _ = child.wait();
}

struct Request {
    /// Output to filter and its gains, or `None` to turn the filter off.
    wanted: Option<(String, [f32; 5])>,
    done: Sender<bool>,
}

/// Owns the filter process. One long-lived thread starts it, so the kernel can
/// end it with us (`PR_SET_PDEATHSIG` follows the parent *thread*).
pub struct Equalizer {
    requests: Sender<Request>,
}

impl Equalizer {
    pub fn new(config_path: PathBuf) -> Self {
        let (requests, rx) = mpsc::channel();
        std::thread::spawn(move || {
            remove_legacy_dropin();
            Worker {
                config_path,
                running: None,
            }
            .run(rx)
        });
        Self { requests }
    }

    /// Filters `sink` with `cfg`, or stops when there's nothing to do.
    /// Cheap when nothing changed. Blocks until it's applied.
    pub fn apply(&self, sink: Option<&str>, cfg: &EqConfig) -> bool {
        let wanted = sink
            .filter(|s| cfg.enabled && !s.is_empty())
            .map(|s| (s.to_string(), clamped(cfg)));
        let (done, result) = mpsc::channel();
        self.requests.send(Request { wanted, done }).is_ok() && result.recv().unwrap_or(false)
    }
}

struct Worker {
    config_path: PathBuf,
    running: Option<(Child, String, [f32; 5])>,
}

impl Worker {
    fn run(mut self, rx: Receiver<Request>) {
        while let Ok(first) = rx.recv() {
            // Dragging a slider queues many requests: only the last one matters.
            let mut batch = vec![first];
            batch.extend(rx.try_iter());
            let ok = self.set(batch.last().and_then(|r| r.wanted.clone()));
            for r in batch {
                let _ = r.done.send(ok);
            }
        }
        self.stop();
    }

    fn set(&mut self, wanted: Option<(String, [f32; 5])>) -> bool {
        let Some((sink, bands)) = wanted else {
            self.stop();
            return true;
        };
        if let Some((child, current, gains)) = &mut self.running {
            if *current == sink && matches!(child.try_wait(), Ok(None)) {
                if *gains == bands {
                    return true;
                }
                if set_gains(&bands) {
                    *gains = bands;
                    return true;
                }
            }
        }
        self.stop();
        match start_filter(&self.config_path, &render_config(&sink, &bands), &[]) {
            Ok(child) => {
                self.running = Some((child, sink, bands));
                true
            }
            Err(_) => false,
        }
    }

    fn stop(&mut self) {
        if let Some((mut child, ..)) = self.running.take() {
            end(&mut child);
        }
    }
}

/// Changes the gains of the running filter without interrupting the sound.
fn set_gains(bands: &[f32; 5]) -> bool {
    let mut params = format!("\"pre:Mult\" {:.4}", preamp(bands));
    for (i, gain) in bands.iter().enumerate() {
        params += &format!(" \"band_{}:Gain\" {gain:.2}", i + 1);
    }
    Command::new("pw-cli")
        .args(["set-param", NODE, "Props", &format!("{{ params = [ {params} ] }}")])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success() && out.stderr.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_wireplumber_0_5() {
        assert!(supports_smart_filters(
            "wireplumber\nCompiled with libwireplumber 0.5.12\nLinked with libwireplumber 0.5.12"
        ));
        assert!(!supports_smart_filters("Linked with libwireplumber 0.4.17"));
        assert!(!supports_smart_filters("garbage"));
    }

    #[test]
    fn boosts_leave_headroom() {
        assert_eq!(preamp(&[0.0, -3.0, 0.0, 0.0, 0.0]), 1.0);
        assert!((preamp(&[6.0206, 0.0, 0.0, 0.0, 0.0]) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn config_targets_only_the_headphones() {
        let conf = render_config("bluez_output.AA.1", &[1.0, 0.0, 0.0, 0.0, -2.5]);
        assert!(conf.contains(r#"filter.smart.target = { node.name = "bluez_output.AA.1" }"#));
        assert!(conf.contains(r#""Gain" = -2.50"#));
        assert!(conf.contains(r#"{ output = "band_4:Out" input = "band_5:In" }"#));
    }

    /// Needs a running PipeWire and an output named `ps_test_sink`:
    /// `cargo test -p podstudio-linux eq_live -- --ignored`
    #[test]
    #[ignore]
    fn eq_live() {
        let eq = Equalizer::new(std::env::temp_dir().join("podstudio-eq-test.conf"));
        let cfg = |db: f32| EqConfig {
            enabled: true,
            bands_db: [db, 0.0, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        let sink = Some("ps_test_sink");
        assert!(eq.apply(sink, &cfg(0.0)));
        std::thread::sleep(Duration::from_secs(3));
        assert!(eq.apply(sink, &cfg(-12.0)));
        std::thread::sleep(Duration::from_secs(3));
        assert!(eq.apply(sink, &cfg(12.0)));
        std::thread::sleep(Duration::from_secs(3));
        assert!(eq.apply(None, &cfg(0.0)));
    }
}
