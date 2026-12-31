//! What's done to the sound: the equalizer, and Spatial Audio, two speakers in front of you
//! that stay in place when you turn your head.
//!
//! It's a PipeWire filter in a process of its own. WirePlumber (0.5+) treats it as a "smart
//! filter": it places it in front of the headphones' output and nothing else, so the default
//! output, its volume and every other device stay as they are. When the process ends, the sound
//! goes straight to the headphones again.
//!
//! The work is done by a plugin, `sound/plugin.rs`, that the app carries inside, and both share
//! a small file: PodStudio writes where the head points and the equalizer's gains, and the
//! plugin, when something last sounded. The headphones only measure while something does.

use crate::config::make_private;
use podstudio_core::motion::{Speed, Turn};
use podstudio_core::{EqConfig, SpatialConfig};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const NODE: &str = "podstudio_sound";
static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sound.so"));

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

/// The file that both share. The plugin describes its format.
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
            file.set_len(128)?;
            file.write_all_at(&[0; 128], 0)?;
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

    /// What to do with the sound.
    fn set(&self, wanted: &Wanted) {
        let Some(file) = self.file.get() else { return };
        let gains: Vec<u8> = wanted.gains.iter().flat_map(|db| db.to_ne_bytes()).collect();
        let _ = file.write_all_at(&u32::from(!wanted.spatial.enabled).to_ne_bytes(), 48);
        let _ = file.write_all_at(&gains, 64);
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

const MAX_DB: f32 = 12.0;

/// How the configuration of the filter's process starts, up to its own module.
const FILTER_BASE: &str = "context.properties = { log.level = 0 }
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

/// Ends with us: call it from a thread that lasts, since the kernel follows that one.
fn start_filter(path: &Path, config: &str, env: &[(&str, &OsStr)]) -> io::Result<Child> {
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

fn end(child: &mut Child) {
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let _ = child.wait();
}

#[derive(Clone, Copy, PartialEq)]
struct Wanted {
    /// The equalizer's, in dB. All 0 when it's off.
    gains: [f32; 5],
    spatial: SpatialConfig,
}

impl Wanted {
    fn new(eq: &EqConfig, spatial: SpatialConfig) -> Self {
        let in_range = |db: f32| if db.is_finite() { db.clamp(-MAX_DB, MAX_DB) } else { 0.0 };
        Self { gains: if eq.enabled { eq.bands_db.map(in_range) } else { [0.0; 5] }, spatial }
    }

    /// Whether there's something to do.
    fn is_something(&self) -> bool {
        self.spatial.enabled || self.gains != [0.0; 5]
    }
}

fn render_config(sink: &str, plugin: &Path) -> String {
    format!(
        r#"# Written by PodStudio while the equalizer or Spatial Audio are on.
{FILTER_BASE}
  {{ name = libpipewire-module-filter-chain
    args = {{
      node.description = "PodStudio"
      filter.graph = {{
        nodes = [ {{ type = ladspa name = sound plugin = "{}" label = podstudio }} ]
        inputs = [ "sound:InL" "sound:InR" ]
        outputs = [ "sound:OutL" "sound:OutR" ]
      }}
      audio.rate = 48000
      audio.channels = 2
      audio.position = [ FL FR ]
      capture.props = {{
        node.name = "{NODE}"
        media.class = Audio/Sink
        filter.smart = true
        filter.smart.name = "podstudio"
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

/// Earlier versions left the equalizer here, for PipeWire to load by itself.
fn remove_legacy_dropin() {
    if let Ok(home) = std::env::var("HOME") {
        let path = ".config/pipewire/pipewire.conf.d/99-podstudio-eq.conf";
        let _ = fs::remove_file(PathBuf::from(home).join(path));
    }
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
    wanted: Wanted,
    done: Sender<bool>,
}

/// Starts or stops the headphones' measuring.
type Follow = Box<dyn Fn(bool) + Send>;

/// Owns the filter process. One long-lived thread starts it, so the kernel can
/// end it with us (`PR_SET_PDEATHSIG` follows the parent *thread*).
pub struct Sound {
    requests: Sender<Request>,
    pub head: Arc<Head>,
}

impl Sound {
    /// `dir` is where its files go, the plugin among them: one from `private_dir`.
    pub fn new(dir: PathBuf, follow: impl Fn(bool) + Send + 'static) -> Self {
        let head = Arc::new(Head::new(dir.join("head")));
        let (requests, rx) = mpsc::channel();
        let mut worker =
            Worker { dir, head: head.clone(), follow: Box::new(follow), running: None, asked: None };
        std::thread::spawn(move || {
            remove_legacy_dropin();
            worker.run(rx)
        });
        Self { requests, head }
    }

    /// Cheap when nothing changed. Blocks until it's applied.
    pub fn apply(&self, sink: Option<&str>, eq: &EqConfig, spatial: SpatialConfig) -> bool {
        let wanted = Wanted::new(eq, spatial);
        let sink = sink.filter(|s| !s.is_empty()).map(str::to_string);
        let (done, result) = mpsc::channel();
        self.requests.send(Request { sink, wanted, done }).is_ok() && result.recv().unwrap_or(false)
    }
}

struct Worker {
    dir: PathBuf,
    head: Arc<Head>,
    follow: Follow,
    running: Option<(Child, String, Wanted)>,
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
                    let _ = r.done.send(self.set(r.sink, r.wanted));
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
        let wanted = matches!(&self.running, Some((.., now)) if now.spatial == on) && self.head.is_sounding();
        if !wanted {
            if self.asked.take().is_some() {
                (self.follow)(false);
            }
        } else if self.asked.is_none_or(|at| at.elapsed() > SILENT && !self.head.is_fresh()) {
            self.asked = Some(Instant::now());
            (self.follow)(true);
        }
    }

    fn set(&mut self, sink: Option<String>, wanted: Wanted) -> bool {
        let Some(sink) = sink else {
            self.stop();
            return true;
        };
        if let Some((child, current, now)) = &mut self.running {
            if *current == sink && matches!(child.try_wait(), Ok(None)) {
                if *now != wanted {
                    *now = wanted;
                    self.head.set(&wanted);
                }
                self.end_if_unused();
                return true;
            }
        }
        self.stop();
        if !wanted.is_something() {
            return true;
        }
        let started = self.start(&sink, &wanted);
        let ok = started.is_ok();
        self.running = started.ok().map(|child| (child, sink, wanted));
        ok
    }

    /// Ending the filter cuts what's playing, with a crack: with both off, it stays, doing nothing,
    /// until nothing sounds.
    fn end_if_unused(&mut self) {
        let off = matches!(&self.running, Some((.., now)) if !now.is_something());
        if off && !self.head.is_sounding() {
            self.stop();
        }
    }

    fn start(&self, sink: &str, wanted: &Wanted) -> io::Result<Child> {
        make_private(&self.dir)?;
        let plugin = self.dir.join("sound.so");
        unpack(&plugin)?;
        self.head.open()?;
        self.head.set(wanted);
        start_filter(
            &self.dir.join("sound.conf"),
            &render_config(sink, &plugin),
            &[("PODSTUDIO_SOUND", self.head.path.as_os_str())],
        )
    }

    fn stop(&mut self) {
        if let Some((mut child, ..)) = self.running.take() {
            end(&mut child);
        }
    }
}

#[cfg(test)]
#[path = "../sound/plugin.rs"]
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
    fn needs_wireplumber_0_5() {
        assert!(supports_smart_filters(
            "wireplumber\nCompiled with libwireplumber 0.5.12\nLinked with libwireplumber 0.5.12"
        ));
        assert!(!supports_smart_filters("Linked with libwireplumber 0.4.17"));
        assert!(!supports_smart_filters("garbage"));
    }

    #[test]
    fn only_on_the_headphones() {
        let conf = render_config("bluez_output.AA.1", Path::new("/run/x/sound.so"));
        assert!(conf.contains(r#"filter.smart.target = { node.name = "bluez_output.AA.1" }"#));
        assert!(conf.contains(r#"plugin = "/run/x/sound.so""#));
    }

    #[test]
    fn plugin_reads_what_the_app_writes() {
        let path = dir("head").join("head");
        let head = Head::new(path.clone());
        head.open().unwrap();
        let shared = plugin::Shared::open(&path).unwrap();
        assert!(shared.read().is_none() && !shared.is_plain(), "nothing yet");
        let eq = EqConfig { enabled: true, bands_db: [40.0, 0.0, -3.0, 0.0, f32::NAN], ..Default::default() };
        let off = SpatialConfig { enabled: false, follow: true };
        head.set(&Wanted::new(&eq, off));
        assert!(shared.is_plain());
        assert_eq!(shared.gains(), [12.0, 0.0, -3.0, 0.0, 0.0]);
        assert!(!Wanted::new(&EqConfig { enabled: false, ..eq }, off).is_something());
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
    /// `cargo test -p podstudio-linux sound_live -- --ignored`
    #[test]
    #[ignore]
    fn sound_live() {
        let (tx, asked) = mpsc::channel();
        let sound = Sound::new(dir("live"), move |on| tx.send(on).unwrap());
        let on = SpatialConfig { enabled: true, follow: true };
        let off = SpatialConfig { enabled: false, ..on };
        let eq = |db: f32| EqConfig {
            enabled: db != 0.0,
            bands_db: [db, 0.0, -db, 0.0, 0.0],
            ..Default::default()
        };
        let apply = |db, spatial| {
            assert!(sound.apply(Some("ps_test_sink"), &eq(db), spatial));
            std::thread::sleep(Duration::from_millis(700));
        };
        apply(0.0, on);
        // While something plays there.
        assert_eq!(asked.recv_timeout(Duration::from_secs(8)), Ok(true));
        apply(0.0, SpatialConfig { follow: false, ..on });
        assert_eq!(asked.recv_timeout(Duration::from_secs(3)), Ok(false));
        for (db, spatial) in [(0.0, off), (12.0, off), (-12.0, on), (6.0, off), (0.0, off), (0.0, on), (0.0, off)] {
            apply(db, spatial);
        }
        // Without the headphones there's nothing to keep.
        assert!(sound.apply(None, &eq(0.0), off));
        std::thread::sleep(Duration::from_millis(500));
    }
}
