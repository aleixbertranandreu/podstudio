//! Two speakers in front of you that stay in place while your head turns, and the equalizer.
//!
//! A LADSPA plugin that PodStudio puts in a PipeWire filter, in a process of its own. build.rs
//! compiles it by itself, so it only uses the standard library. `ears.py` makes the measurements.
//!
//! PodStudio leaves where the head points and the equalizer's gains in a small file,
//! `PODSTUDIO_SOUND`, that both map: see sound.rs for its other end.

use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{fence, AtomicU32, Ordering};

const RATE: c_ulong = 48_000;
/// Sounds are placed again this often, fading from one place to the next.
const STEP: usize = 128;
const STEP_SECS: f32 = STEP as f32 / RATE as f32;

static EARS: &[u8] = include_bytes!("ears.bin");
const TAPS: usize = 128;
const AZIMUTHS: usize = 72;
const ELEVATIONS: usize = 14;
const LOWEST: f32 = -40.0;
/// The far ear hears it up to 33 samples later.
const LENGTH: usize = TAPS + 34;

/// To each side.
const SPEAKERS: f32 = 30.0;
/// What Bluetooth takes to play what leaves here, and what the head will have turned by then.
const AHEAD: f32 = 0.25;
/// Nobody keeps turning at the same speed: it fades with this time.
const TURNS_FOR: f32 = 0.15;
/// Smooths the steps between readings, 25 a second.
const SETTLES: f32 = 0.025;
/// Without readings for this long, the speakers go back in front.
const LOST: f32 = 1.0;
const RETURNS: f32 = 0.4;
/// Turning it on and off goes from one sound to the other in this time.
const CHANGES: f32 = 0.08;
/// What was playing gets here halfway through a wave: it comes in with this time.
const COMES_IN: f32 = 0.02;
/// Below it there's nothing to keep the headphones measuring for.
const SILENCE: f32 = 1e-5;

/// The equalizer's bands: frequency and Q. The first and the last are shelves.
const BANDS: [(f64, f64); 5] = [(60.0, 0.7), (230.0, 1.0), (910.0, 1.0), (3600.0, 1.0), (14000.0, 0.7)];
/// How fast they move, in dB a second.
const SLIDES: f32 = 160.0;

type Vector = [f32; 3];
/// Real part first. The axes are right, up and back.
type Turn = [f32; 4];
type Filter = [f32; LENGTH];

fn then(a: Turn, b: Turn) -> Turn {
    let ([aw, ax, ay, az], [bw, bx, by, bz]) = (a, b);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

fn size(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// Part of the way from one turn to another.
fn towards(a: Turn, b: Turn, part: f32) -> Turn {
    let near = if a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    let mut out: Turn = std::array::from_fn(|i| a[i] + (near * b[i] - a[i]) * part);
    let len = size(&out).max(1e-6);
    out.iter_mut().for_each(|x| *x /= len);
    out
}

/// Where the head will point when this sounds.
fn ahead(head: Turn, speed: Vector, age: f32) -> Turn {
    let fast = size(&speed);
    // Still heads tremble: that isn't worth following ahead.
    let sure = ((fast - 0.1) / 0.25).clamp(0.0, 1.0);
    let angle = fast * sure * TURNS_FOR * (1.0 - (-(age + AHEAD) / TURNS_FOR).exp());
    if angle < 1e-4 {
        return head;
    }
    let part = (angle / 2.0).sin() / fast;
    then(head, [(angle / 2.0).cos(), speed[0] * part, speed[1] * part, speed[2] * part])
}

/// How a speaker sounds at each ear. The angle is to the left.
fn place(head: Turn, speaker: f32) -> [Filter; 2] {
    let (sin, cos) = speaker.to_radians().sin_cos();
    let [w, x, y, z] = head;
    let [_, right, up, back] = then(then([w, -x, -y, -z], [0.0, -sin, 0.0, -cos]), head);
    let elevation = up.clamp(-1.0, 1.0).asin().to_degrees();
    let azimuth = (-right).atan2(-back).to_degrees();
    [ear(azimuth, elevation), ear(-azimuth, elevation)]
}

/// The left ear, between the four directions measured around this one.
fn ear(azimuth: f32, elevation: f32) -> Filter {
    let across = azimuth.rem_euclid(360.0) / 5.0;
    let height = ((elevation - LOWEST) / 10.0).clamp(0.0, (ELEVATIONS - 1) as f32);
    let (a, e) = (across as usize, (height as usize).min(ELEVATIONS - 2));
    let (across, height) = (across - a as f32, height - e as f32);
    let (mut late, mut taps) = (0.0, [0.0; TAPS]);
    for (a, e, part) in [
        (a, e, (1.0 - across) * (1.0 - height)),
        (a + 1, e, across * (1.0 - height)),
        (a, e + 1, (1.0 - across) * height),
        (a + 1, e + 1, across * height),
    ] {
        let at = (e * AZIMUTHS + a % AZIMUTHS) * (TAPS + 1) * 2;
        let value = |i| f32::from(i16::from_le_bytes([EARS[at + 2 * i], EARS[at + 2 * i + 1]])) * part;
        late += value(0) / 256.0;
        taps.iter_mut().enumerate().for_each(|(i, tap)| *tap += value(i + 1) / 8192.0);
    }
    let late = (late.round() as usize).min(LENGTH - TAPS);
    let mut out = [0.0; LENGTH];
    out[late..late + TAPS].copy_from_slice(&taps);
    out
}

/// What both programs share: where the head points and when, when something last sounded, and
/// what to do with the sound.
///
/// 0: a count, odd while it's being written. 1-4: the turn. 5-7: its speed, in radians a second.
/// 8-9: when, on the monotonic clock. 10-11: when something sounded, written from here.
/// 12: 1 to leave the speakers where they are, in the head. 16-20: the equalizer's gains, in dB.
pub struct Shared(*const [AtomicU32; WORDS]);

pub const WORDS: usize = 32;

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(at: *mut c_void, len: usize) -> c_int;
    fn clock_gettime(clock: c_int, time: *mut [i64; 2]) -> c_int;
}

/// CLOCK_MONOTONIC, in nanoseconds.
pub fn now() -> u64 {
    let mut time = [0i64; 2];
    unsafe { clock_gettime(1, &mut time) };
    time[0] as u64 * 1_000_000_000 + time[1] as u64
}

impl Shared {
    pub fn open(path: &Path) -> Option<Self> {
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        // O_RDWR | O_CLOEXEC, then PROT_READ | PROT_WRITE and MAP_SHARED.
        unsafe {
            let fd = open(path.as_ptr(), 0o2000002);
            if fd < 0 {
                return None;
            }
            let at = mmap(std::ptr::null_mut(), WORDS * 4, 3, 1, fd, 0);
            close(fd);
            (at as isize != -1).then_some(Self(at as *const _))
        }
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        unsafe { &*self.0 }
    }

    fn word(&self, i: usize) -> u32 {
        self.words()[i].load(Ordering::Relaxed)
    }

    /// None if there's nothing, or it's just being written.
    pub fn read(&self) -> Option<(Turn, Vector, u64)> {
        let count = self.words()[0].load(Ordering::Acquire);
        let head = std::array::from_fn(|i| f32::from_bits(self.word(1 + i)));
        let speed = std::array::from_fn(|i| f32::from_bits(self.word(5 + i)));
        let at = u64::from(self.word(8)) | u64::from(self.word(9)) << 32;
        fence(Ordering::Acquire);
        let whole = count != 0 && count & 1 == 0 && count == self.word(0);
        let right = (size(&head) - 1.0).abs() < 0.1 && size(&speed).is_finite();
        (whole && right).then_some((head, speed, at))
    }

    pub fn is_plain(&self) -> bool {
        self.word(12) == 1
    }

    pub fn gains(&self) -> [f32; 5] {
        std::array::from_fn(|i| {
            let db = f32::from_bits(self.word(16 + i));
            if db.is_finite() { db.clamp(-24.0, 24.0) } else { 0.0 }
        })
    }

    pub fn sounded(&self, at: u64) {
        self.words()[10].store(at as u32, Ordering::Relaxed);
        self.words()[11].store((at >> 32) as u32, Ordering::Relaxed);
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { munmap(self.0 as *mut c_void, WORDS * 4) };
    }
}

/// One band for one side, with the gain it has now. b0, b1, b2, a1 and a2.
type Band = [f64; 5];

/// Audio EQ Cookbook, by Robert Bristow-Johnson.
fn band(i: usize, db: f32) -> Band {
    let (freq, q) = BANDS[i];
    let a = 10f64.powf(f64::from(db) / 40.0);
    let (sin, cos) = (std::f64::consts::TAU * freq / RATE as f64).sin_cos();
    let alpha = sin / (2.0 * q);
    let [b0, b1, b2, a0, a1, a2] = if (1..=3).contains(&i) {
        let (up, down) = (alpha * a, alpha / a);
        [1.0 + up, -2.0 * cos, 1.0 - up, 1.0 + down, -2.0 * cos, 1.0 - down]
    } else {
        // The high one is the low one the other way round.
        let c = if i == 0 { cos } else { -cos };
        let turn = if i == 0 { 1.0 } else { -1.0 };
        let (more, less, bend) = (a + 1.0, a - 1.0, 2.0 * a.sqrt() * alpha);
        [
            a * (more - less * c + bend),
            2.0 * a * (less - more * c) * turn,
            a * (more - less * c - bend),
            more + less * c + bend,
            -2.0 * (less + more * c) * turn,
            more + less * c - bend,
        ]
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

struct Equalizer {
    gains: [f32; 5],
    bands: [Band; 5],
    /// Lowers everything by the largest boost, so that nothing goes over the top.
    pre: f64,
    /// What each band remembers of each side.
    past: [[[f64; 2]; 5]; 2],
}

impl Equalizer {
    fn new(gains: [f32; 5]) -> Self {
        let bands = std::array::from_fn(|i| band(i, gains[i]));
        Self { gains, bands, pre: room(&gains), past: Default::default() }
    }

    /// Whether it changes anything.
    fn is_flat(&self) -> bool {
        self.gains == [0.0; 5] && self.past.iter().flatten().flatten().all(|x| x.abs() < 1e-6)
    }

    /// Moves the bands towards `gains` and goes through `n` samples of both sides.
    fn run(&mut self, sound: &mut [[f32; STEP]; 2], n: usize, gains: [f32; 5]) {
        if gains == [0.0; 5] && self.is_flat() {
            self.past = Default::default();
            return;
        }
        let (bands, pre) = (self.bands, self.pre);
        if gains != self.gains {
            let most = SLIDES * n as f32 / RATE as f32;
            for (i, (now, to)) in self.gains.iter_mut().zip(gains).enumerate() {
                *now += (to - *now).clamp(-most, most);
                self.bands[i] = band(i, *now);
            }
            self.pre = room(&self.gains);
        }
        for (side, past) in sound.iter_mut().zip(&mut self.past) {
            for (i, x) in side[..n].iter_mut().enumerate() {
                let part = (i + 1) as f64 / n as f64;
                let mut y = f64::from(*x) * (pre + (self.pre - pre) * part);
                for ((from, to), [s1, s2]) in bands.iter().zip(&self.bands).zip(past.iter_mut()) {
                    let [b0, b1, b2, a1, a2]: Band = std::array::from_fn(|k| from[k] + (to[k] - from[k]) * part);
                    let x = y;
                    y = b0 * x + *s1;
                    *s1 = b1 * x - a1 * y + *s2;
                    *s2 = b2 * x - a2 * y;
                }
                *x = y as f32;
            }
        }
    }
}

fn room(gains: &[f32; 5]) -> f64 {
    10f64.powf(-f64::from(gains.iter().copied().fold(0.0f32, f32::max)) / 20.0)
}

struct Filtered {
    /// Left in, right in, left out, right out.
    ports: [*mut f32; 4],
    shared: Option<Shared>,
    reading: Option<(Turn, Vector, u64)>,
    head: Turn,
    /// How each speaker sounds at each ear.
    filters: [[Filter; 2]; 2],
    /// What came just before.
    past: [[f32; LENGTH]; 2],
    gain: f32,
    /// How much of the speakers there is, 0 when they're off.
    effect: f32,
    equalizer: Equalizer,
    /// How much of the sound has come in.
    level: f32,
}

const AHEAD_OF_YOU: Turn = [1.0, 0.0, 0.0, 0.0];

fn both(head: Turn) -> [[Filter; 2]; 2] {
    [place(head, SPEAKERS), place(head, -SPEAKERS)]
}

impl Filtered {
    fn new() -> Self {
        Self::with(std::env::var_os("PODSTUDIO_SOUND").and_then(|p| Shared::open(Path::new(&p))))
    }

    /// It starts as it's meant to be, without sliding there.
    fn with(shared: Option<Shared>) -> Self {
        let off = shared.as_ref().is_some_and(Shared::is_plain);
        Self {
            ports: [std::ptr::null_mut(); 4],
            effect: if off { 0.0 } else { 1.0 },
            equalizer: Equalizer::new(shared.as_ref().map(Shared::gains).unwrap_or_default()),
            shared,
            reading: None,
            head: AHEAD_OF_YOU,
            filters: both(AHEAD_OF_YOU),
            past: [[0.0; LENGTH]; 2],
            gain: 1.0,
            level: 0.0,
        }
    }

    /// Follows the head for the next step.
    fn turn(&mut self) {
        let time = now();
        if let Some(reading) = self.shared.as_ref().and_then(Shared::read) {
            self.reading = Some(reading);
        }
        let age = self.reading.map(|(.., at)| time.saturating_sub(at) as f32 / 1e9);
        let (to, takes) = match (self.reading, age) {
            (Some((head, speed, _)), Some(age)) if age < LOST => (ahead(head, speed, age), SETTLES),
            _ => (AHEAD_OF_YOU, RETURNS),
        };
        self.head = towards(self.head, to, 1.0 - (-STEP_SECS / takes).exp());
    }

    /// Up to `STEP` samples of each side.
    fn step(&mut self, input: [&[f32]; 2]) -> [[f32; STEP]; 2] {
        let n = input[0].len();
        let off = self.shared.as_ref().is_some_and(Shared::is_plain);
        let effect = self.effect;
        self.effect = approach(effect, if off { 0.0 } else { 1.0 }, n, CHANGES);
        let plain = effect == 0.0 && self.effect == 0.0;
        let before = self.filters;
        if !plain {
            self.turn();
            self.filters = both(self.head);
        }
        let moved = before != self.filters;
        let mut out = [[0.0f32; STEP]; 2];
        for (speaker, sound) in input.iter().enumerate() {
            // The past, then this.
            let mut line = [0.0f32; LENGTH + STEP];
            line[..LENGTH].copy_from_slice(&self.past[speaker]);
            line[LENGTH..LENGTH + n].copy_from_slice(sound);
            for ear in (0..2).filter(|_| !plain) {
                let new = hear(&line, &self.filters[speaker][ear], n);
                let old = if moved { hear(&line, &before[speaker][ear], n) } else { new };
                for i in 0..n {
                    let part = (i + 1) as f32 / n as f32;
                    out[ear][i] += old[i] + (new[i] - old[i]) * part;
                }
            }
            self.past[speaker].copy_from_slice(&line[n..n + LENGTH]);
        }
        for (side, sound) in out.iter_mut().zip(input) {
            for (i, (x, y)) in side.iter_mut().zip(sound).enumerate() {
                *x = y + (*x - y) * (effect + (self.effect - effect) * i as f32 / n as f32);
            }
        }
        let gains = self.shared.as_ref().map(Shared::gains).unwrap_or_default();
        self.equalizer.run(&mut out, n, gains);
        let plain = plain && self.equalizer.is_flat();
        // Two loud speakers can add up to more than fits.
        let peak = out.iter().flat_map(|side| &side[..n]).fold(0.0f32, |p, x| p.max(x.abs()));
        let most = if plain { 1.0 } else { 0.98 };
        let fits = if peak > most { most / peak } else { 1.0 };
        let from = self.gain.min(fits);
        self.gain = fits.min(from + STEP_SECS * 0.5);
        let level = self.level;
        self.level = approach(level, 1.0, n, COMES_IN);
        for side in &mut out {
            for (i, x) in side[..n].iter_mut().enumerate() {
                let part = i as f32 / n as f32;
                *x *= (from + (self.gain - from) * part) * (level + (self.level - level) * part);
            }
        }
        out
    }

    unsafe fn run(&mut self, samples: usize) {
        if self.ports.iter().any(|p| p.is_null()) {
            return;
        }
        let mut loudest = 0.0f32;
        for at in (0..samples).step_by(STEP) {
            let n = STEP.min(samples - at);
            // Copied first: the host may use the same memory for what goes in and out.
            let mut input = [[0.0f32; STEP]; 2];
            for (side, port) in input.iter_mut().zip(self.ports) {
                side[..n].copy_from_slice(std::slice::from_raw_parts(port.add(at), n));
                for x in &mut side[..n] {
                    *x = if x.is_finite() { *x } else { 0.0 };
                    loudest = loudest.max(x.abs());
                }
            }
            let out = self.step([&input[0][..n], &input[1][..n]]);
            for (side, port) in out.iter().zip(&self.ports[2..]) {
                std::slice::from_raw_parts_mut(port.add(at), n).copy_from_slice(&side[..n]);
            }
        }
        if let Some(shared) = self.shared.as_ref().filter(|_| loudest > SILENCE) {
            shared.sounded(now());
        }
    }
}

/// `n` samples closer to a value, when going from 0 to 1 takes `secs`.
fn approach(from: f32, to: f32, n: usize, secs: f32) -> f32 {
    let most = n as f32 / (secs * RATE as f32);
    from + (to - from).clamp(-most, most)
}

/// `n` samples of what an ear hears. Goes tap by tap so that the compiler does many at once.
fn hear(line: &[f32; LENGTH + STEP], filter: &Filter, n: usize) -> [f32; STEP] {
    let mut out = [0.0; STEP];
    for (late, tap) in filter.iter().enumerate().filter(|(_, tap)| **tap != 0.0) {
        for (x, y) in out[..n].iter_mut().zip(&line[LENGTH - late..LENGTH - late + n]) {
            *x += tap * y;
        }
    }
    out
}

/* ── LADSPA ──────────────────────────────────────────── */

type Handle = *mut c_void;

#[repr(C)]
struct RangeHint {
    kind: c_int,
    low: f32,
    high: f32,
}

#[repr(C)]
struct Descriptor {
    unique_id: c_ulong,
    label: *const c_char,
    properties: c_int,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: c_ulong,
    port_kinds: *const c_int,
    port_names: *const *const c_char,
    port_hints: *const RangeHint,
    data: *mut c_void,
    instantiate: extern "C" fn(*const Descriptor, c_ulong) -> Handle,
    connect_port: unsafe extern "C" fn(Handle, c_ulong, *mut f32),
    activate: Option<extern "C" fn(Handle)>,
    run: unsafe extern "C" fn(Handle, c_ulong),
    run_adding: Option<extern "C" fn(Handle, c_ulong)>,
    set_run_adding_gain: Option<extern "C" fn(Handle, f32)>,
    deactivate: Option<extern "C" fn(Handle)>,
    cleanup: unsafe extern "C" fn(Handle),
}

unsafe impl Sync for Descriptor {}

struct Names([*const c_char; 4]);
unsafe impl Sync for Names {}

const fn text(s: &'static [u8]) -> *const c_char {
    s.as_ptr().cast()
}

/// Audio, in or out.
static KINDS: [c_int; 4] = [9, 9, 10, 10];
static NAMES: Names = Names([text(b"InL\0"), text(b"InR\0"), text(b"OutL\0"), text(b"OutR\0")]);
static HINTS: [RangeHint; 4] = [const { RangeHint { kind: 0, low: 0.0, high: 0.0 } }; 4];

static DESCRIPTOR: Descriptor = Descriptor {
    unique_id: 0x506F64,
    label: text(b"podstudio\0"),
    properties: 0,
    name: text(b"PodStudio\0"),
    maker: text(b"PodStudio\0"),
    copyright: text(b"MIT\0"),
    port_count: 4,
    port_kinds: KINDS.as_ptr(),
    port_names: NAMES.0.as_ptr(),
    port_hints: HINTS.as_ptr(),
    data: std::ptr::null_mut(),
    instantiate,
    connect_port,
    activate: None,
    run,
    run_adding: None,
    set_run_adding_gain: None,
    deactivate: None,
    cleanup,
};

extern "C" fn instantiate(_: *const Descriptor, rate: c_ulong) -> Handle {
    // PodStudio's filter always asks for this one.
    if rate != RATE {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Filtered::new())).cast()
}

unsafe extern "C" fn connect_port(handle: Handle, port: c_ulong, data: *mut f32) {
    if let Some(p) = (*handle.cast::<Filtered>()).ports.get_mut(port as usize) {
        *p = data;
    }
}

unsafe extern "C" fn run(handle: Handle, samples: c_ulong) {
    (*handle.cast::<Filtered>()).run(samples as usize);
}

unsafe extern "C" fn cleanup(handle: Handle) {
    drop(Box::from_raw(handle.cast::<Filtered>()));
}

#[no_mangle]
extern "C" fn ladspa_descriptor(index: c_ulong) -> *const Descriptor {
    if index == 0 { &DESCRIPTOR } else { std::ptr::null() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(degrees: f32) -> Turn {
        let half = degrees.to_radians() / 2.0;
        [half.cos(), 0.0, half.sin(), 0.0]
    }

    fn power(f: &Filter) -> f32 {
        f.iter().map(|x| x * x).sum()
    }

    fn arrives(f: &Filter) -> usize {
        f.iter().position(|x| *x != 0.0).unwrap()
    }

    #[test]
    fn each_speaker_is_on_its_side() {
        let [l, r] = both(AHEAD_OF_YOU);
        assert!(power(&l[0]) > 3.0 * power(&l[1]), "the left one, louder at the left ear");
        assert!(arrives(&l[0]) < arrives(&l[1]));
        assert_eq!((l[0], l[1]), (r[1], r[0]), "and the same the other way round");
    }

    #[test]
    fn stay_in_place_when_the_head_turns() {
        // Looking at the left speaker.
        let [near, far] = place(left(30.0), 30.0);
        assert_eq!(arrives(&near), arrives(&far));
        assert!((power(&near) / power(&far) - 1.0).abs() < 0.01);
        // Turned further left, it's on the right.
        let [near, far] = place(left(90.0), 30.0);
        assert!(power(&far) > 3.0 * power(&near));
    }

    #[test]
    fn looks_ahead_only_when_it_moves() {
        assert_eq!(ahead(left(10.0), [0.0, 0.05, 0.0], 0.02), left(10.0));
        let turn = 2.0 * ahead(AHEAD_OF_YOU, [0.0, 2.0, 0.0], 0.0)[2].asin().to_degrees();
        assert!((10.0..18.0).contains(&turn), "{turn}");
    }

    #[test]
    fn sound_has_no_gaps_and_fits() {
        let path = std::env::temp_dir().join(format!("podstudio-plain-{}", std::process::id()));
        std::fs::write(&path, [0; WORDS * 4]).unwrap();
        let mut s = Filtered::with(Shared::open(&path));
        std::fs::remove_file(&path).unwrap();
        let (mut at, mut last) = (0, 0.0f32);
        for step in 0..600 {
            // The system asks for any number of them.
            let n = [STEP, 100, 7][step % 3];
            let sound: [f32; STEP] = std::array::from_fn(|i| {
                ((at + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()
            });
            at += n;
            // Off and on again meanwhile.
            let off = (200..400).contains(&step);
            let words = s.shared.as_ref().unwrap().words();
            words[12].store(off.into(), Ordering::Relaxed);
            // The equalizer too, at other times: alone, and with the speakers.
            let db = if (250..300).contains(&step) || step > 450 { 9.0f32 } else { 0.0 };
            words[17].store(db.to_bits(), Ordering::Relaxed);
            words[18].store((-db).to_bits(), Ordering::Relaxed);
            s.reading = Some((left((step as f32 / 20.0).sin() * 60.0), [0.0; 3], now()));
            let heard = s.step([&sound[..n], &sound[..n]]);
            if (360..=400).contains(&step) && s.gain == 1.0 {
                assert_eq!(heard[0][..n], sound[..n], "both off, it's the same sound");
            }
            for x in &heard[0][..n] {
                assert!(x.abs() <= 1.0, "too loud: {x}");
                // The tone itself moves 0.058 at most.
                assert!((x - last).abs() < 0.12, "a click: {last} to {x}");
                last = *x;
            }
        }
    }

    #[test]
    fn equalizer_does_what_it_says() {
        let gains = [6.0, -9.0, 3.0, -4.0, 8.0];
        // How loud a tone comes out, without what's taken off everything.
        let hears = |freq: f64, gains: [f32; 5]| {
            let mut eq = Equalizer::new(gains);
            let mut most = 0.0f32;
            for step in 0..750 {
                let tone = std::array::from_fn(|i| {
                    ((step * STEP + i) as f64 * freq * std::f64::consts::TAU / 48_000.0).sin() as f32 / 4.0
                });
                let mut sound = [tone; 2];
                eq.run(&mut sound, STEP, gains);
                assert_eq!(sound[0], sound[1]);
                if step > 375 {
                    most = sound[0].iter().fold(most, |m, x| m.max(x.abs()));
                }
            }
            20.0 * (most * 4.0 / room(&gains) as f32).log10()
        };
        for (i, (freq, _)) in BANDS.iter().enumerate() {
            let mut one = [0.0; 5];
            one[i] = gains[i];
            // A shelf is halfway at its frequency, and whole beyond it.
            let (freq, db) = match i {
                0 => (15.0, gains[i]),
                4 => (21_000.0, gains[i]),
                _ => (*freq, gains[i]),
            };
            let heard = hears(freq, one);
            assert!((heard - db).abs() < 0.6, "{freq} Hz: {heard} dB instead of {db}");
        }
        assert!(hears(910.0, [0.0; 5]).abs() < 0.01);
    }

    #[test]
    fn measurements_are_whole() {
        assert_eq!(EARS.len(), ELEVATIONS * AZIMUTHS * (TAPS + 1) * 2);
    }
}
