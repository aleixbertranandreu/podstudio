//! Spatial Audio: two speakers in front of you that stay in place when you turn your head.
//!
//! Like the equalizer, a filter that WirePlumber puts before the headphones' output, in a
//! process of its own. The sound is made by a plugin, `spatial/plugin.rs`, that the app carries
//! inside, and both share a small file: PodStudio writes where the head points, and the plugin,
//! when something last sounded. The headphones only measure while something does.

use crate::config::make_private;
use crate::eq::{end, start_filter, FILTER_BASE};
use podstudio_core::motion::{Speed, Turn};
use podstudio_core::SpatialConfig;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const NODE: &str = "podstudio_spatial";
static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spatial.so"));

/// The headphones go on measuring for this long after the last sound.
const LINGERS: Duration = Duration::from_secs(10);
/// Without a reading for this long, they're asked again.
const SILENT: Duration = Duration::from_secs(5);
const LOOKS: Duration = Duration::from_secs(1);

/// The clock the plugin uses.
fn monotonic() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Where the head points, for the plugin. It describes the format.
pub struct Head {
    path: PathBuf,
    /// Not there until it's needed.
    file: OnceLock<File>,
    /// How many times it's been written, and the last one.
    last: Mutex<(u32, Option<Instant>)>,
}

impl Head {
    fn new(path: PathBuf) -> Self {
        Self { path, file: OnceLock::new(), last: Mutex::default() }
    }

    fn open(&self) -> io::Result<()> {
        if self.file.get().is_none() {
            // Without emptying it: a filter that hasn't ended yet may be using it.
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&self.path)?;
            file.set_len(64)?;
            file.write_all_at(&[0; 64], 0)?;
            let _ = self.file.set(file);
        }
        Ok(())
    }

    pub fn write(&self, turn: Turn, speed: Speed) {
        let Some(file) = self.file.get() else { return };
        let mut last = self.last.lock().unwrap();
        // Never 0, which is for nothing written.
        let count = last.0.wrapping_add(2).max(2);
        let at = monotonic().as_nanos() as u64;
        let values = turn.into_iter().chain(speed).map(f32::to_bits);
        // The low half first, on any computer.
        let words = values.chain([at as u32, (at >> 32) as u32]);
        let body: Vec<u8> = words.flat_map(u32::to_ne_bytes).collect();
        // Odd while it's half written.
        let _ = file.write_all_at(&(count - 1).to_ne_bytes(), 0);
        let _ = file.write_all_at(&body, 4);
        let _ = file.write_all_at(&count.to_ne_bytes(), 0);
        *last = (count, Some(Instant::now()));
    }

    /// Leaves the sound as it is, or not.
    fn set_plain(&self, plain: bool) {
        if let Some(file) = self.file.get() {
            let _ = file.write_all_at(&u32::from(plain).to_ne_bytes(), 48);
        }
    }

    /// Whether a reading came not long ago.
    fn is_fresh(&self) -> bool {
        self.last.lock().unwrap().1.is_some_and(|at| at.elapsed() < SILENT)
    }

    /// Whether something sounds through the filter, or did not long ago.
    fn is_sounding(&self) -> bool {
        let mut at = [0u8; 8];
        let read = self.file.get().is_some_and(|f| f.read_exact_at(&mut at, 40).is_ok());
        let half = |i: usize| u64::from(u32::from_ne_bytes([at[i], at[i + 1], at[i + 2], at[i + 3]]));
        let at = half(0) | half(4) << 32;
        read && at > 0 && monotonic().saturating_sub(Duration::from_nanos(at)) < LINGERS
    }
}

fn render_config(sink: &str, plugin: &Path) -> String {
    format!(
        r#"# Written by PodStudio while Spatial Audio is on.
{FILTER_BASE}
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "PodStudio Spatial Audio"
      filter.graph = {{
        nodes = [ {{ type = ladspa name = spatial plugin = "{}" label = podstudio_spatial }} ]
        inputs = [ "spatial:InL" "spatial:InR" ]
        outputs = [ "spatial:OutL" "spatial:OutR" ]
      }}
      audio.rate = 48000
      audio.channels = 2
      audio.position = [ FL FR ]
      capture.props = {{
        node.name = "{NODE}"
        media.class = Audio/Sink
        filter.smart = true
        filter.smart.name = "podstudio-spatial"
        filter.smart.before = [ "podstudio-eq" ]
        filter.smart.target = {{ node.name = "{sink}" }}
      }}
      playback.props = {{ node.name = "{NODE}_out" node.passive = true }}
    }}
  }}
]
"#,
        plugin.display()
    )
}

/// Leaves the plugin where PipeWire can load it.
fn unpack(path: &Path) -> io::Result<()> {
    if fs::read(path).is_ok_and(|there| there == PLUGIN) {
        return Ok(());
    }
    // Replaced and not rewritten: a filter may be running the old one.
    let new = path.with_extension("new");
    fs::write(&new, PLUGIN)?;
    fs::rename(&new, path)
}

struct Request {
    /// The output, while there's one.
    sink: Option<String>,
    cfg: SpatialConfig,
    done: Sender<bool>,
}

/// Starts or stops the headphones' measuring.
type Follow = Box<dyn Fn(bool) + Send>;

/// Owns the filter process, from one long-lived thread. See `Equalizer`.
pub struct Spatial {
    requests: Sender<Request>,
    pub head: Arc<Head>,
}

impl Spatial {
    /// `dir` is where its files go, the plugin among them: one from `private_dir`.
    pub fn new(dir: PathBuf, follow: impl Fn(bool) + Send + 'static) -> Self {
        let head = Arc::new(Head::new(dir.join("head")));
        let (requests, rx) = mpsc::channel();
        let mut worker =
            Worker { dir, head: head.clone(), follow: Box::new(follow), running: None, asked: None };
        std::thread::spawn(move || worker.run(rx));
        Self { requests, head }
    }

    /// Cheap when nothing changed. Blocks until it's applied.
    pub fn apply(&self, sink: Option<&str>, cfg: SpatialConfig) -> bool {
        let sink = sink.filter(|s| !s.is_empty()).map(str::to_string);
        let (done, result) = mpsc::channel();
        self.requests.send(Request { sink, cfg, done }).is_ok() && result.recv().unwrap_or(false)
    }
}

struct Worker {
    dir: PathBuf,
    head: Arc<Head>,
    follow: Follow,
    running: Option<(Child, String, SpatialConfig)>,
    /// When the headphones were last asked to measure, while they should.
    asked: Option<Instant>,
}

impl Worker {
    fn run(&mut self, rx: Receiver<Request>) {
        loop {
            let request = match self.running {
                Some(_) => rx.recv_timeout(LOOKS),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match request {
                Ok(r) => {
                    let _ = r.done.send(self.set(r.sink, r.cfg));
                }
                Err(RecvTimeoutError::Timeout) => self.end_if_unused(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.mind_head();
        }
        self.stop();
    }

    /// Has the headphones measure while it's of use.
    fn mind_head(&mut self) {
        let on = SpatialConfig { enabled: true, follow: true };
        let wanted = matches!(&self.running, Some((.., cfg)) if *cfg == on) && self.head.is_sounding();
        if !wanted {
            if self.asked.take().is_some() {
                (self.follow)(false);
            }
        } else if self.asked.is_none_or(|at| at.elapsed() > SILENT && !self.head.is_fresh()) {
            self.asked = Some(Instant::now());
            (self.follow)(true);
        }
    }

    fn set(&mut self, sink: Option<String>, cfg: SpatialConfig) -> bool {
        let Some(sink) = sink else {
            self.stop();
            return true;
        };
        if let Some((child, current, now)) = &mut self.running {
            if *current == sink && matches!(child.try_wait(), Ok(None)) {
                *now = cfg;
                self.head.set_plain(!cfg.enabled);
                self.end_if_unused();
                return true;
            }
        }
        self.stop();
        if !cfg.enabled {
            return true;
        }
        let started = self.start(&sink);
        let ok = started.is_ok();
        self.running = started.ok().map(|child| (child, sink, cfg));
        ok
    }

    /// Ending the filter cuts what's playing, with a crack: once off, it stays, doing nothing,
    /// until nothing sounds.
    fn end_if_unused(&mut self) {
        let off = matches!(&self.running, Some((.., cfg)) if !cfg.enabled);
        if off && !self.head.is_sounding() {
            self.stop();
        }
    }

    fn start(&self, sink: &str) -> io::Result<Child> {
        make_private(&self.dir)?;
        let plugin = self.dir.join("spatial.so");
        unpack(&plugin)?;
        self.head.open()?;
        self.head.set_plain(false);
        start_filter(
            &self.dir.join("spatial.conf"),
            &render_config(sink, &plugin),
            &[("PODSTUDIO_HEAD", self.head.path.as_os_str())],
        )
    }

    fn stop(&mut self) {
        if let Some((mut child, ..)) = self.running.take() {
            end(&mut child);
        }
    }
}

#[cfg(test)]
#[path = "../spatial/plugin.rs"]
mod plugin;

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("podstudio-{name}-{}", std::process::id()));
        make_private(&dir).unwrap();
        dir
    }

    #[test]
    fn goes_before_the_equalizer_and_only_on_the_headphones() {
        let conf = render_config("bluez_output.AA.1", Path::new("/run/x/spatial.so"));
        assert!(conf.contains(r#"filter.smart.target = { node.name = "bluez_output.AA.1" }"#));
        assert!(conf.contains(r#"filter.smart.before = [ "podstudio-eq" ]"#));
        assert!(conf.contains(r#"plugin = "/run/x/spatial.so""#));
    }

    #[test]
    fn plugin_reads_what_the_app_writes() {
        let path = dir("head").join("head");
        let head = Head::new(path.clone());
        head.open().unwrap();
        let shared = plugin::Shared::open(&path).unwrap();
        assert!(shared.read().is_none() && !shared.is_plain(), "nothing yet");
        head.set_plain(true);
        assert!(shared.is_plain());
        assert!(!head.is_fresh() && !head.is_sounding());
        head.write([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]);
        let (turn, speed, at) = shared.read().unwrap();
        assert_eq!((turn, speed), ([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]));
        assert!(plugin::now() - at < 1_000_000_000);
        shared.sounded(plugin::now());
        assert!(head.is_fresh() && head.is_sounding());
        head.write([1.0, 0.0, 0.0, 0.0], [0.0; 3]);
        assert!(head.is_sounding(), "each one keeps to its part");
    }

    #[test]
    fn does_not_load_code_from_where_others_write() {
        use std::os::unix::fs::PermissionsExt;
        let mine = dir("private");
        assert!(make_private(&mine).is_ok());
        let link = mine.join("link");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&mine, &link).unwrap();
        assert!(make_private(&link).is_err(), "someone's link");
        fs::set_permissions(&mine, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(make_private(&mine).is_err());
    }

    /// Needs a running PipeWire and an output named `ps_test_sink`:
    /// `cargo test -p podstudio-linux spatial_live -- --ignored`
    #[test]
    #[ignore]
    fn spatial_live() {
        let (tx, asked) = mpsc::channel();
        let spatial = Spatial::new(dir("live"), move |on| tx.send(on).unwrap());
        let on = SpatialConfig { enabled: true, follow: true };
        assert!(spatial.apply(Some("ps_test_sink"), on));
        // While something plays there.
        assert_eq!(asked.recv_timeout(Duration::from_secs(8)), Ok(true));
        assert!(spatial.apply(Some("ps_test_sink"), SpatialConfig { follow: false, ..on }));
        assert_eq!(asked.recv_timeout(Duration::from_secs(3)), Ok(false));
        let off = SpatialConfig { enabled: false, ..on };
        for cfg in [off, on, off] {
            assert!(spatial.apply(Some("ps_test_sink"), cfg));
            std::thread::sleep(Duration::from_millis(700));
        }
        // Without the headphones there's nothing to keep.
        assert!(spatial.apply(None, off));
        std::thread::sleep(Duration::from_millis(500));
    }
}
