//! The headphones' microphone without giving up stereo sound.
//!
//! Bluetooth only offers a microphone in call mode, where music drops to call quality.
//! Headphones with the H2 chip can also send it over their control channel, as AAC-ELD,
//! while they keep playing in stereo. This decodes it and offers it to every app as a
//! normal PipeWire source, which runs in its own process like the equalizer.
//!
//! The headphones' microphone only turns on when some app records. Nobody has to watch for
//! that: the source reads from a pipe we keep full of silence, so the pipe drains exactly
//! when a recording starts.
//!
//! While it's on we also play silence. With nothing playing for two seconds, the headphones
//! lose about a quarter of what they hear.
//!
//! Turning it off is delicate. If something is playing at that moment, one earbud can go
//! silent until the stream restarts. So if it isn't quiet, we pause the stream for an instant.

use crate::audio::{self, Playback};
use podstudio_core::aap::{mic_frames, PKT_MIC_START, PKT_MIC_STOP};
use std::ffi::{c_char, c_int, c_uint, c_void, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Name of the source in PipeWire.
#[cfg(not(test))]
pub const NODE: &str = "podstudio_mic";
/// Tests don't get mixed up with a PodStudio that's running.
#[cfg(test)]
pub const NODE: &str = "podstudio_mic_test";

const RATE: u32 = 64_000;
/// Samples per AAC frame (7.5 ms).
const FRAME: usize = 480;
/// The same 7.5 ms in the headphones' clock.
const FRAME_TICKS: u32 = 180;
/// Longest loss worth hiding. After more than this, they had just stopped sending.
const MAX_CONCEALED: u32 = 4;
/// Speech arrives quiet: +12 dB.
const GAIN: f32 = 4.0;

const PIPE_IDLE: c_int = 4096;
/// Holds more than PipeWire's largest cycle, so a full pipe means nobody is reading.
const PIPE_ACTIVE: c_int = 32_768;
const IDLE_TICK: Duration = Duration::from_millis(500);
/// Audio is late enough to put silence in its place.
const LATE: Duration = Duration::from_millis(60);
/// Most audio to queue ahead of time. The rest is dropped, or the delay would grow.
const AHEAD: Duration = Duration::from_millis(120);
/// A pipe that stays full this long: the recording ended.
const ENDED: Duration = Duration::from_millis(700);
const START_ATTEMPTS: u32 = 5;
/// Longest wait for a quiet moment to turn the microphone off. Short, because the headphones
/// play worse while it's on, and people listen to what they've just recorded.
const MAX_LINGER: Duration = Duration::from_secs(2);
/// What the headphones take to turn it off.
const STOPPING: Duration = Duration::from_millis(250);

/// A running source. Dropping it turns the microphone off and removes it.
pub struct StereoMic {
    packets: SyncSender<Vec<u8>>,
}

impl StereoMic {
    /// `send` writes to the headphones and `on_use` hears when the microphone turns on and off.
    /// `None` if the source can't be created.
    pub fn start(
        mac: &str,
        name: &str,
        send: impl Fn(&[u8]) + Send + 'static,
        on_use: impl Fn(bool) + Send + 'static,
    ) -> Option<Self> {
        fdk()?;
        // About two seconds. If we ever fall that far behind, better to lose some.
        let (packets, rx) = mpsc::sync_channel(64);
        let (ready, is_ready) = mpsc::channel();
        let (mac, name) = (mac.to_string(), name.to_string());
        // This thread starts the source, so it has to live as long as it (`PR_SET_PDEATHSIG`).
        std::thread::spawn(move || {
            let source = Source::new(&name);
            let _ = ready.send(source.is_ok());
            if let Ok(source) = source {
                Feeder { mac, source, rx, send, on_use }.run();
            }
        });
        is_ready.recv().unwrap_or(false).then_some(Self { packets })
    }

    /// Takes any packet from the headphones; `true` if it was microphone audio.
    pub fn feed(&self, pkt: &[u8]) -> bool {
        let is_audio = podstudio_core::aap::is_mic_audio(pkt);
        if is_audio {
            let _ = self.packets.try_send(pkt.to_vec());
        }
        is_audio
    }
}

/// Without the decoder there's no stereo microphone, only the one in call mode.
pub fn is_available() -> bool {
    fdk().is_some()
}

struct Feeder<S: Fn(&[u8]), U: Fn(bool)> {
    mac: String,
    source: Source,
    rx: Receiver<Vec<u8>>,
    send: S,
    on_use: U,
}

impl<S: Fn(&[u8]), U: Fn(bool)> Feeder<S, U> {
    fn run(mut self) {
        loop {
            if !self.discard() {
                return;
            }
            if self.source.wait_for_reader(IDLE_TICK) {
                (self.send)(&PKT_MIC_START);
                (self.on_use)(true);
                if !self.record_until_quiet() {
                    return;
                }
                (self.on_use)(false);
            }
            self.source.revive();
        }
    }

    /// Throws away what arrived while nobody records. `false` if the headphones went away.
    fn discard(&self) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(_) => {}
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    /// Serves recordings until there's a good moment to turn the microphone off.
    fn record_until_quiet(&mut self) -> bool {
        loop {
            let silence = Silence::play(&self.mac);
            let connected = self.record();
            // It would keep the headphones from ever going quiet.
            drop(silence);
            if !connected {
                return false;
            }
            self.source.renew();
            let ended = Instant::now();
            loop {
                if self.source.wait_for_reader(IDLE_TICK) {
                    // Another recording: the microphone is still on.
                    if !self.discard() {
                        return false;
                    }
                    break;
                }
                if !self.discard() {
                    return false;
                }
                let output = audio::headphone_output(&self.mac);
                match turn_off(output.as_ref().map(|o| o.1), ended.elapsed()) {
                    TurnOff::Wait => {}
                    TurnOff::Now => {
                        (self.send)(&PKT_MIC_STOP);
                        return true;
                    }
                    TurnOff::PausingSound => {
                        let sink = output.map(|o| o.0).unwrap_or_default();
                        audio::with_output_paused(&sink, || {
                            (self.send)(&PKT_MIC_STOP);
                            std::thread::sleep(STOPPING);
                        });
                        return true;
                    }
                }
            }
        }
    }

    /// Runs while somebody records. `false` if the headphones went away.
    fn record(&mut self) -> bool {
        let Some(mut decoder) = Decoder::new() else {
            return true;
        };
        self.source.resize(PIPE_ACTIVE);
        let mut asked = Instant::now();
        let mut attempts = 1;
        let mut heard = false;
        // Everything up to this moment is written.
        let mut written = Instant::now();
        let mut full_since: Option<Instant> = None;
        loop {
            let pcm = match self.rx.recv_timeout(Duration::from_millis(10)) {
                Ok(pkt) => decoder.decode(&pkt),
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return false,
            };
            let now = Instant::now();
            heard |= !pcm.is_empty();
            if !heard && attempts < START_ATTEMPTS && asked.elapsed() > Duration::from_secs(1) {
                (self.send)(&PKT_MIC_START);
                asked = now;
                attempts += 1;
            }

            // They send nothing while it's quiet, but the recording has to go on.
            let pcm = if !pcm.is_empty() {
                if written + duration(pcm.len()) > now + AHEAD {
                    continue;
                }
                pcm
            } else if now > written + LATE {
                vec![0; samples(now - written)]
            } else {
                continue;
            };
            written += duration(pcm.len());
            if self.source.write(&pcm) {
                full_since = None;
            } else if full_since.get_or_insert(now).elapsed() > ENDED {
                return true;
            }
        }
    }
}

/// Keeps the headphones' stream busy without a sound, until dropped.
struct Silence(Child);

impl Silence {
    fn play(mac: &str) -> Option<Self> {
        let (sink, _) = audio::headphone_output(mac)?;
        let zeros = std::fs::File::open("/dev/zero").ok()?;
        let mut cmd = Command::new("pacat");
        cmd.args(["--playback", "--raw", "--format=s16le", "--rate=48000", "--channels=2"])
            .args(["--latency-msec=100", "--client-name=PodStudio", "--stream-name=Microphone"])
            .arg(format!("--device={sink}"))
            .stdin(zeros)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        end_with_us(&mut cmd);
        cmd.spawn().ok().map(Self)
    }
}

impl Drop for Silence {
    fn drop(&mut self) {
        end(&mut self.0);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TurnOff {
    Wait,
    Now,
    PausingSound,
}

fn turn_off(output: Option<Playback>, waited: Duration) -> TurnOff {
    match output {
        None | Some(Playback::Quiet) => TurnOff::Now,
        Some(Playback::Active) if waited < MAX_LINGER => TurnOff::Wait,
        Some(Playback::Active) => TurnOff::PausingSound,
    }
}

fn duration(samples: usize) -> Duration {
    Duration::from_nanos(samples as u64 * 1_000_000_000 / u64::from(RATE))
}

fn samples(time: Duration) -> usize {
    (time.as_nanos() as u64 * u64::from(RATE) / 1_000_000_000) as usize
}

/// Makes it louder, bending the peaks instead of cutting them.
fn amplify(sample: i16) -> i16 {
    const KNEE: f32 = 0.7;
    let x = f32::from(sample) / 32768.0 * GAIN;
    let level = x.abs();
    let level = if level > KNEE {
        KNEE + (1.0 - KNEE) * ((level - KNEE) / (1.0 - KNEE)).tanh()
    } else {
        level
    };
    (level.copysign(x) * 32767.0) as i16
}

/// The PipeWire source and the pipe that feeds it.
struct Source {
    pipe: OwnedFd,
    pipe_path: PathBuf,
    config_path: PathBuf,
    child: Child,
}

impl Source {
    fn new(name: &str) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let id = format!("{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let dir = crate::config::runtime_dir();
        std::fs::create_dir_all(&dir)?;
        clean_up(&dir);
        let pipe_path = dir.join(format!("mic-{id}.pipe"));
        let config_path = dir.join(format!("mic-{id}.conf"));
        let result = make_pipe(&pipe_path).and_then(|pipe| {
            std::fs::write(&config_path, render_config(name, &pipe_path))?;
            Ok((pipe, spawn(&config_path)?))
        });
        match result {
            Ok((pipe, child)) => {
                let mut source = Self { pipe, pipe_path, config_path, child };
                source.rest();
                Ok(source)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&pipe_path);
                let _ = std::fs::remove_file(&config_path);
                Err(e)
            }
        }
    }

    /// Starts it again if PipeWire was restarted.
    fn revive(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            if let Ok(child) = spawn(&self.config_path) {
                self.child = child;
            }
        }
    }

    /// PipeWire keeps the last moments of a recording and would hand them to the next one.
    /// Swaps it for a clean source. The old one goes last, so there's always one to choose.
    fn renew(&mut self) {
        self.rest();
        if let Ok(child) = spawn(&self.config_path) {
            end(&mut std::mem::replace(&mut self.child, child));
        }
    }

    fn resize(&self, bytes: c_int) {
        unsafe { libc::fcntl(self.pipe.as_raw_fd(), libc::F_SETPIPE_SZ, bytes) };
    }

    /// Leaves the pipe short and full of silence, waiting for the next recording.
    fn rest(&mut self) {
        let mut buf = [0u8; 4096];
        let fd = self.pipe.as_raw_fd();
        while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
        self.resize(PIPE_IDLE);
        while self.write(&[0; FRAME]) {}
    }

    fn wait_for_reader(&self, timeout: Duration) -> bool {
        let mut fd = libc::pollfd { fd: self.pipe.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
        unsafe { libc::poll(&mut fd, 1, timeout.as_millis() as c_int) > 0 }
    }

    /// `false` if the pipe is full.
    fn write(&self, pcm: &[i16]) -> bool {
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        // Whole samples always fit: writes and the pipe's size are both even.
        let n = unsafe { libc::write(self.pipe.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
        n > 0
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        end(&mut self.child);
        let _ = std::fs::remove_file(&self.pipe_path);
        let _ = std::fs::remove_file(&self.config_path);
    }
}

/// The kernel ends the process when the thread that starts it does.
fn end_with_us(cmd: &mut Command) {
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
}

fn end(child: &mut Child) {
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let _ = child.wait();
}

/// Removes what a PodStudio that didn't close properly left behind.
fn clean_up(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix("mic-")?.split('-').next());
        if pid.is_some_and(|pid| !Path::new("/proc").join(pid).exists()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn make_pipe(path: &Path) -> io::Result<OwnedFd> {
    let c_path = CString::new(path.as_os_str().as_bytes())?;
    let _ = std::fs::remove_file(path);
    // Only for this user: it carries what the microphone hears.
    if unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // Open for reading too, so writing never fails when PipeWire closes its end.
    let flags = libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC;
    match unsafe { libc::open(c_path.as_ptr(), flags) } {
        fd if fd < 0 => Err(io::Error::last_os_error()),
        fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
    }
}

fn spawn(config: &Path) -> io::Result<Child> {
    let mut cmd = Command::new("pipewire");
    cmd.arg("-c")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    end_with_us(&mut cmd);
    let mut child = cmd.spawn()?;
    // A bad config or an unreachable PipeWire ends the process right away.
    std::thread::sleep(Duration::from_millis(250));
    match child.try_wait()? {
        None => Ok(child),
        Some(_) => Err(io::Error::other("the microphone process ended")),
    }
}

fn render_config(name: &str, pipe: &Path) -> String {
    // The name comes from the headphones.
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\\'))
        .collect();
    format!(
        r#"# Written by PodStudio while the headphones are connected.
context.properties = {{ log.level = 0 }}
context.spa-libs = {{
  audio.convert.* = audioconvert/libspa-audioconvert
  support.* = support/libspa-support
}}
context.modules = [
  {{ name = libpipewire-module-rt flags = [ ifexists nofail ] }}
  {{ name = libpipewire-module-protocol-native }}
  {{ name = libpipewire-module-client-node }}
  {{ name = libpipewire-module-adapter }}
  {{ name = libpipewire-module-pipe-tunnel
    args = {{
      tunnel.mode = source
      pipe.filename = "{pipe}"
      audio.format = S16LE
      audio.rate = {RATE}
      audio.channels = 1
      audio.position = [ MONO ]
      stream.props = {{
        node.name = "{NODE}"
        node.description = "{name} (stereo)"
        media.class = Audio/Source
        device.icon-name = "audio-headset"
        priority.session = 100
      }}
    }}
  }}
]
"#,
        pipe = pipe.display()
    )
}

type Handle = *mut c_void;

/// The part of libfdk-aac we use. Loaded at run time because not every system has it.
struct Fdk {
    open: unsafe extern "C" fn(c_int, c_uint) -> Handle,
    configure: unsafe extern "C" fn(Handle, *mut *mut u8, *const c_uint) -> c_int,
    fill: unsafe extern "C" fn(Handle, *mut *mut u8, *const c_uint, *mut c_uint) -> c_int,
    decode: unsafe extern "C" fn(Handle, *mut i16, c_int, c_uint) -> c_int,
    close: unsafe extern "C" fn(Handle),
}

fn fdk() -> Option<&'static Fdk> {
    static FDK: OnceLock<Option<Fdk>> = OnceLock::new();
    FDK.get_or_init(|| unsafe {
        let lib = libc::dlopen(c"libfdk-aac.so.2".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if lib.is_null() {
            return None;
        }
        let symbol = |name: &std::ffi::CStr| {
            let sym = libc::dlsym(lib, name.as_ptr() as *const c_char);
            (!sym.is_null()).then_some(sym)
        };
        // SAFETY: signatures from aacdecoder_lib.h, unchanged through version 2.
        Some(Fdk {
            open: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(c_int, c_uint) -> Handle>(
                symbol(c"aacDecoder_Open")?,
            ),
            configure: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut *mut u8, *const c_uint) -> c_int,
            >(symbol(c"aacDecoder_ConfigRaw")?),
            fill: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut *mut u8, *const c_uint, *mut c_uint) -> c_int,
            >(symbol(c"aacDecoder_Fill")?),
            decode: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut i16, c_int, c_uint) -> c_int,
            >(symbol(c"aacDecoder_DecodeFrame")?),
            close: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle)>(symbol(
                c"aacDecoder_Close",
            )?),
        })
    })
    .as_ref()
}

struct Decoder {
    fdk: &'static Fdk,
    handle: Handle,
    /// When the next frame should start, in the headphones' clock.
    expected: Option<u32>,
}

impl Decoder {
    fn new() -> Option<Self> {
        const RAW: c_int = 0;
        let fdk = fdk()?;
        let handle = unsafe { (fdk.open)(RAW, 1) };
        if handle.is_null() {
            return None;
        }
        let decoder = Self { fdk, handle, expected: None };
        // AudioSpecificConfig: AAC-ELD, mono, 480 samples, no SBR. It says 48 kHz because the
        // frames use that rate's tables, though they really hold 64 kHz audio.
        let mut config = [0xF8u8, 0xE6, 0x30, 0x00];
        let len = config.len() as c_uint;
        let ok = unsafe { (fdk.configure)(handle, &mut config.as_mut_ptr(), &len) } == 0;
        ok.then_some(decoder)
    }

    /// The audio in a packet, with short losses hidden.
    fn decode(&mut self, pkt: &[u8]) -> Vec<i16> {
        let mut pcm = Vec::with_capacity(FRAME * 4);
        for (at, frame) in mic_frames(pkt) {
            let lost = self.expected.map_or(0, |e| at.wrapping_sub(e) / FRAME_TICKS);
            if (1..=MAX_CONCEALED).contains(&lost) {
                for _ in 0..lost {
                    self.frame(None, &mut pcm);
                }
            }
            self.frame(Some(frame), &mut pcm);
            self.expected = Some(at.wrapping_add(FRAME_TICKS));
        }
        pcm
    }

    fn frame(&mut self, data: Option<&[u8]>, pcm: &mut Vec<i16>) {
        const CONCEAL: c_uint = 1;
        let mut flags = CONCEAL;
        if let Some(data) = data {
            let mut data = data.to_vec();
            let len = data.len() as c_uint;
            let mut left = len;
            unsafe { (self.fdk.fill)(self.handle, &mut data.as_mut_ptr(), &len, &mut left) };
            flags = 0;
        }
        // Room for more than we expect: it refuses to write past what it's told.
        let mut out = [0i16; FRAME * 4];
        let rc = unsafe {
            (self.fdk.decode)(self.handle, out.as_mut_ptr(), out.len() as c_int, flags)
        };
        if rc == 0 {
            pcm.extend(out[..FRAME].iter().map(|&s| amplify(s)));
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { (self.fdk.close)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn louder_without_clipping() {
        assert_eq!(amplify(0), 0);
        assert_eq!(amplify(1000), 3999);
        assert_eq!(amplify(-1000), -3999);
        assert!(amplify(i16::MAX) > 32_000 && amplify(i16::MIN) < -32_000);
        assert!(amplify(8000) > amplify(7000), "peaks keep their shape");
    }

    #[test]
    fn device_names_cannot_break_the_config() {
        let conf = render_config("Ana's \"Pods\"\n\\ }", Path::new("/run/x.pipe"));
        assert!(conf.contains(r#"node.description = "Ana's Pods } (stereo)""#));
        assert!(conf.contains(r#"pipe.filename = "/run/x.pipe""#));
    }

    #[test]
    fn never_turns_off_under_playing_sound() {
        let soon = Duration::from_secs(1);
        assert_eq!(turn_off(Some(Playback::Active), soon), TurnOff::Wait);
        assert_eq!(turn_off(Some(Playback::Active), MAX_LINGER), TurnOff::PausingSound);
        assert_eq!(turn_off(Some(Playback::Quiet), soon), TurnOff::Now);
        assert_eq!(turn_off(None, soon), TurnOff::Now);
    }

    #[test]
    fn time_and_samples_agree() {
        assert_eq!(duration(FRAME), Duration::from_micros(7500));
        assert_eq!(samples(Duration::from_micros(7500)), FRAME);
    }

    #[test]
    fn a_drained_pipe_means_somebody_records() {
        let path = std::env::temp_dir().join(format!("ps-mic-test-{}", std::process::id()));
        let mut source = Source {
            pipe: make_pipe(&path).unwrap(),
            pipe_path: path.clone(),
            config_path: path.with_extension("conf"),
            child: Command::new("sleep").arg("60").spawn().unwrap(),
        };
        source.rest();
        assert!(!source.wait_for_reader(Duration::from_millis(20)), "at rest it's full");
        let mut buf = [0u8; 4096];
        let n = unsafe { libc::read(source.pipe.as_raw_fd(), buf.as_mut_ptr().cast(), 4096) };
        assert!(n > 0);
        assert!(source.wait_for_reader(Duration::from_millis(20)));
        drop(source);
        assert!(!path.exists());
    }

    /// Replays packets (`f64` seconds, `u16` size, packet) as if the headphones sent them:
    /// `PS_MIC_DUMP=file cargo test -p podstudio-linux mic_replay -- --ignored`
    #[test]
    #[ignore]
    fn mic_replay() {
        let dump = std::fs::read(std::env::var("PS_MIC_DUMP").unwrap()).unwrap();
        let (started, on_start) = mpsc::channel();
        let mic = StereoMic::start("none", "PodStudio replay", move |pkt| {
            if pkt == PKT_MIC_START {
                let _ = started.send(Instant::now());
            }
        }, |_| {})
        .unwrap();
        let start = on_start.recv_timeout(Duration::from_secs(20)).unwrap();
        let mut rest = &dump[..];
        while let Some((head, tail)) = rest.split_at_checked(10) {
            let at = f64::from_le_bytes(head[..8].try_into().unwrap());
            let len = usize::from(u16::from_le_bytes([head[8], head[9]]));
            let due = start + Duration::from_secs_f64(0.4 + at);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            assert!(mic.feed(&tail[..len]));
            rest = &tail[len..];
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
