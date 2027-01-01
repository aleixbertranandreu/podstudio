//! Two speakers in front of you that stay in place while your head turns, and the equalizer.
//!
//! A LADSPA plugin that PodStudio puts in a PipeWire filter, in a process of its own. `build.rs`
//! compiles it by itself, pulling the shared DSP engine directly from `crates/podstudio-dsp`.
//!
//! PodStudio leaves where the head points and the equalizer's gains in a small file,
//! `PODSTUDIO_SOUND`, that both map: see `src/sound.rs` for its other end.

#[path = "../../podstudio-dsp/src/lib.rs"]
#[allow(dead_code)]
mod dsp;

use dsp::{
    shared_gains, shared_is_plain, shared_mark_sounded, shared_read_pose, SoundProcessor, Turn,
    Vector, SILENCE, STEP,
};
pub use dsp::WORDS;
use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicU32;

const RATE: c_ulong = 48_000;

/// What both programs share: where the head points and when, when something last sounded, and
/// what to do with the sound.
pub struct Shared(*const [AtomicU32; WORDS]);

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn mmap(
        at: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        off: i64,
    ) -> *mut c_void;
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

    pub fn words(&self) -> &[AtomicU32; WORDS] {
        unsafe { &*self.0 }
    }

    /// None if there's nothing, or it's just being written.
    pub fn read(&self) -> Option<(Turn, Vector, u64)> {
        shared_read_pose(self.words())
    }

    pub fn is_plain(&self) -> bool {
        shared_is_plain(self.words())
    }

    pub fn gains(&self) -> [f32; 5] {
        shared_gains(self.words())
    }

    pub fn sounded(&self, at: u64) {
        shared_mark_sounded(self.words(), at);
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { munmap(self.0 as *mut c_void, WORDS * 4) };
    }
}

struct Filtered {
    /// Left in, right in, left out, right out.
    ports: [*mut f32; 4],
    shared: Option<Shared>,
    dsp: SoundProcessor,
}

impl Filtered {
    fn new() -> Self {
        Self::with(std::env::var_os("PODSTUDIO_SOUND").and_then(|p| Shared::open(Path::new(&p))))
    }

    fn with(shared: Option<Shared>) -> Self {
        let spatial_on = !shared.as_ref().is_some_and(Shared::is_plain);
        let gains = shared.as_ref().map(Shared::gains).unwrap_or_default();
        Self {
            ports: [std::ptr::null_mut(); 4],
            shared,
            dsp: SoundProcessor::new(RATE as u32, spatial_on, gains),
        }
    }

    fn step(&mut self, input: [&[f32]; 2]) -> [[f32; STEP]; 2] {
        let off = self.shared.as_ref().is_some_and(Shared::is_plain);
        let gains = self.shared.as_ref().map(Shared::gains).unwrap_or_default();
        let latest = self.shared.as_ref().and_then(Shared::read);
        self.dsp.step(input, off, gains, latest, now())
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
static HINTS: [RangeHint; 4] = [const {
    RangeHint {
        kind: 0,
        low: 0.0,
        high: 0.0,
    }
}; 4];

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
    if index == 0 {
        &DESCRIPTOR
    } else {
        std::ptr::null()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn left(degrees: f32) -> Turn {
        let half = degrees.to_radians() / 2.0;
        [half.cos(), 0.0, half.sin(), 0.0]
    }

    #[test]
    fn sound_has_no_gaps_and_fits() {
        let path = std::env::temp_dir().join(format!("podstudio-plain-{}", std::process::id()));
        std::fs::write(&path, [0; WORDS * 4]).unwrap();
        let mut s = Filtered::with(Shared::open(&path));
        std::fs::remove_file(&path).unwrap();
        let (mut at, mut last) = (0, 0.0f32);
        for step in 0..600 {
            let n = [STEP, 100, 7][step % 3];
            let sound: [f32; STEP] = std::array::from_fn(|i| {
                ((at + i) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()
            });
            at += n;
            let off = (200..400).contains(&step);
            let words = s.shared.as_ref().unwrap().words();
            words[12].store(off.into(), Ordering::Relaxed);
            let db = if (250..300).contains(&step) || step > 450 {
                9.0f32
            } else {
                0.0
            };
            words[17].store(db.to_bits(), Ordering::Relaxed);
            words[18].store((-db).to_bits(), Ordering::Relaxed);
            s.dsp
                .set_reading(Some((left((step as f32 / 20.0).sin() * 60.0), [0.0; 3], now())));
            let heard = s.step([&sound[..n], &sound[..n]]);
            if (360..=400).contains(&step) && s.dsp.gain() == 1.0 {
                assert_eq!(heard[0][..n], sound[..n], "both off, it's the same sound");
            }
            for x in &heard[0][..n] {
                assert!(x.abs() <= 1.0, "too loud: {x}");
                assert!((x - last).abs() < 0.12, "a click: {last} to {x}");
                last = *x;
            }
        }
    }
}
