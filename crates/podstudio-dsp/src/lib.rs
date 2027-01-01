//! Pure-Rust real-time DSP engine shared between Linux (PipeWire LADSPA `sound.so`)
//! and Windows (Core Audio `PodStudioAPO.dll`).
//!
//! Zero external crate dependencies and zero heap allocations in the audio path.
//! Provides:
//! - Head-tracked binaural Spatial Audio using KEMAR dummy-head HRTF measurements (`ears.bin`).
//! - 5-band parametric equalizer (low-shelf, 3 peaking, high-shelf) with click-free smoothing.
//! - Lock-free shared-memory word layout (`WORDS = 32` `AtomicU32`s) used across processes.

use std::sync::atomic::{fence, AtomicU32, Ordering};

/// Samples processed per DSP sub-block (fading smoothly between filter updates).
pub const STEP: usize = 128;

/// Number of 32-bit atomic words in the cross-process shared memory block (128 bytes).
///
/// Layout:
/// - `0`: seqlock counter (odd while writer is updating head pose)
/// - `1..=4`: head orientation quaternion `[w, x, y, z]` (`f32::to_bits`)
/// - `5..=7`: angular velocity `[rx, ry, rz]` rad/s (`f32::to_bits`)
/// - `8..=9`: monotonic timestamp nanoseconds (`u64` split low, high)
/// - `10..=11`: last audible audio timestamp nanoseconds (written by DSP)
/// - `12`: `1` = spatial audio off (plain stereo), `0` = spatial audio on
/// - `16..=20`: 5-band equalizer gains in dB (`f32::to_bits`)
pub const WORDS: usize = 32;

/// Byte size of the shared memory region.
pub const SHARED_BYTES: usize = WORDS * 4;

static EARS: &[u8] = include_bytes!("ears.bin");
const TAPS: usize = 128;
const AZIMUTHS: usize = 72;
const ELEVATIONS: usize = 14;
const LOWEST: f32 = -40.0;
/// The far ear hears it up to 33 samples later.
const LENGTH: usize = TAPS + 34;

/// Virtual speaker azimuth to each side (degrees).
const SPEAKERS: f32 = 30.0;
/// What Bluetooth takes to play what leaves here, and what the head will have turned by then.
const AHEAD: f32 = 0.25;
/// Nobody keeps turning at the same speed: it fades with this time.
const TURNS_FOR: f32 = 0.15;
/// Smooths the steps between readings (~25 Hz).
const SETTLES: f32 = 0.025;
/// Without readings for this long, the speakers go back in front.
const LOST: f32 = 1.0;
const RETURNS: f32 = 0.4;
/// Turning spatial on/off crossfades over this time.
const CHANGES: f32 = 0.08;
/// Initial fade-in time to avoid clicks on stream start.
const COMES_IN: f32 = 0.02;
/// Peak threshold below which audio is considered silence.
pub const SILENCE: f32 = 1e-5;

/// The equalizer's bands: frequency (Hz) and Q. First and last are shelves.
pub const BANDS: [(f64, f64); 5] = [
    (60.0, 0.7),
    (230.0, 1.0),
    (910.0, 1.0),
    (3600.0, 1.0),
    (14000.0, 0.7),
];
/// Maximum gain slew rate (dB per second) for click-free slider drags.
const SLIDES: f32 = 160.0;

pub type Vector = [f32; 3];
/// Unit quaternion `[w, x, y, z]`. Axes: right, up, back.
pub type Turn = [f32; 4];
pub type Filter = [f32; LENGTH];

pub const AHEAD_OF_YOU: Turn = [1.0, 0.0, 0.0, 0.0];

pub fn then(a: Turn, b: Turn) -> Turn {
    let ([aw, ax, ay, az], [bw, bx, by, bz]) = (a, b);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

pub fn size(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// Part of the way from one turn to another.
pub fn towards(a: Turn, b: Turn, part: f32) -> Turn {
    let near = if a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() < 0.0 {
        -1.0
    } else {
        1.0
    };
    let mut out: Turn = std::array::from_fn(|i| a[i] + (near * b[i] - a[i]) * part);
    let len = size(&out).max(1e-6);
    out.iter_mut().for_each(|x| *x /= len);
    out
}

/// Where the head will point when this audio reaches the ears.
pub fn ahead(head: Turn, speed: Vector, age: f32) -> Turn {
    let fast = size(&speed);
    // Still heads tremble: that isn't worth following ahead.
    let sure = ((fast - 0.1) / 0.25).clamp(0.0, 1.0);
    let angle = fast * sure * TURNS_FOR * (1.0 - (-(age + AHEAD) / TURNS_FOR).exp());
    if angle < 1e-4 {
        return head;
    }
    let part = (angle / 2.0).sin() / fast;
    then(
        head,
        [
            (angle / 2.0).cos(),
            speed[0] * part,
            speed[1] * part,
            speed[2] * part,
        ],
    )
}

/// How a speaker sounds at each ear. `speaker` is angle in degrees to the left.
pub fn place(head: Turn, speaker: f32) -> [Filter; 2] {
    let (sin, cos) = speaker.to_radians().sin_cos();
    let [w, x, y, z] = head;
    let [_, right, up, back] = then(then([w, -x, -y, -z], [0.0, -sin, 0.0, -cos]), head);
    let elevation = up.clamp(-1.0, 1.0).asin().to_degrees();
    let azimuth = (-right).atan2(-back).to_degrees();
    [ear(azimuth, elevation), ear(-azimuth, elevation)]
}

/// Both virtual stereo speakers (`+30°` left, `-30°` right) for a given head pose.
pub fn both(head: Turn) -> [[Filter; 2]; 2] {
    [place(head, SPEAKERS), place(head, -SPEAKERS)]
}

/// Left-ear HRTF filter interpolated from the 4 surrounding KEMAR measurements.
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
        let value =
            |i| f32::from(i16::from_le_bytes([EARS[at + 2 * i], EARS[at + 2 * i + 1]])) * part;
        late += value(0) / 256.0;
        taps.iter_mut()
            .enumerate()
            .for_each(|(i, tap)| *tap += value(i + 1) / 8192.0);
    }
    let late = (late.round() as usize).min(LENGTH - TAPS);
    let mut out = [0.0; LENGTH];
    out[late..late + TAPS].copy_from_slice(&taps);
    out
}

/* ── Shared-memory seqlock helpers ───────────────────── */

/// Read the latest head pose `(turn, speed, timestamp_ns)` from an atomic shared block.
pub fn shared_read_pose(words: &[AtomicU32; WORDS]) -> Option<(Turn, Vector, u64)> {
    let count = words[0].load(Ordering::Acquire);
    let head = std::array::from_fn(|i| f32::from_bits(words[1 + i].load(Ordering::Relaxed)));
    let speed = std::array::from_fn(|i| f32::from_bits(words[5 + i].load(Ordering::Relaxed)));
    let at = u64::from(words[8].load(Ordering::Relaxed))
        | (u64::from(words[9].load(Ordering::Relaxed)) << 32);
    fence(Ordering::Acquire);
    let whole = count != 0 && count & 1 == 0 && count == words[0].load(Ordering::Relaxed);
    let right = (size(&head) - 1.0).abs() < 0.1 && size(&speed).is_finite();
    (whole && right).then_some((head, speed, at))
}

/// Write a new head pose into the atomic shared block using a seqlock.
/// `seq` should be maintained by the writer and incremented by 2 on every call (starts >= 2).
pub fn shared_write_pose(
    words: &[AtomicU32; WORDS],
    seq: u32,
    turn: Turn,
    speed: Vector,
    at_ns: u64,
) {
    let even = if seq == 0 { 2 } else { seq & !1 };
    words[0].store(even.wrapping_sub(1), Ordering::Release);
    fence(Ordering::Release);
    for (i, v) in turn.iter().enumerate() {
        words[1 + i].store(v.to_bits(), Ordering::Relaxed);
    }
    for (i, v) in speed.iter().enumerate() {
        words[5 + i].store(v.to_bits(), Ordering::Relaxed);
    }
    words[8].store(at_ns as u32, Ordering::Relaxed);
    words[9].store((at_ns >> 32) as u32, Ordering::Relaxed);
    words[0].store(even, Ordering::Release);
}

/// Read whether spatial audio is bypassed (`true` = plain stereo, `false` = spatial enabled).
pub fn shared_is_plain(words: &[AtomicU32; WORDS]) -> bool {
    words[12].load(Ordering::Relaxed) == 1
}

/// Write spatial bypass flag and 5-band EQ gains (dB).
pub fn shared_write_controls(words: &[AtomicU32; WORDS], spatial_enabled: bool, gains_db: [f32; 5]) {
    words[12].store(u32::from(!spatial_enabled), Ordering::Relaxed);
    for (i, db) in gains_db.iter().enumerate() {
        let clean = if db.is_finite() { db.clamp(-24.0, 24.0) } else { 0.0 };
        words[16 + i].store(clean.to_bits(), Ordering::Relaxed);
    }
}

/// Read the 5-band EQ gains (dB) from the shared block.
pub fn shared_gains(words: &[AtomicU32; WORDS]) -> [f32; 5] {
    std::array::from_fn(|i| {
        let db = f32::from_bits(words[16 + i].load(Ordering::Relaxed));
        if db.is_finite() {
            db.clamp(-24.0, 24.0)
        } else {
            0.0
        }
    })
}

/// Record the monotonic timestamp (ns) when audible audio last passed through the DSP.
pub fn shared_mark_sounded(words: &[AtomicU32; WORDS], at_ns: u64) {
    words[10].store(at_ns as u32, Ordering::Relaxed);
    words[11].store((at_ns >> 32) as u32, Ordering::Relaxed);
}

/// Read the monotonic timestamp (ns) when audio last passed through the DSP.
pub fn shared_last_sounded(words: &[AtomicU32; WORDS]) -> u64 {
    u64::from(words[10].load(Ordering::Relaxed))
        | (u64::from(words[11].load(Ordering::Relaxed)) << 32)
}

/* ── 5-Band Parametric Equalizer ─────────────────────── */

/// One biquad band: `[b0, b1, b2, a1, a2]` normalized by `a0`.
type Band = [f64; 5];

/// Audio EQ Cookbook (Robert Bristow-Johnson).
fn band(i: usize, db: f32, sample_rate: f64) -> Band {
    let (freq, q) = BANDS[i];
    // Clamp below Nyquist to keep coefficients stable on 44.1 kHz or lower rates.
    let freq = freq.min(sample_rate * 0.45);
    let a = 10f64.powf(f64::from(db) / 40.0);
    let (sin, cos) = (std::f64::consts::TAU * freq / sample_rate).sin_cos();
    let alpha = sin / (2.0 * q);
    let [b0, b1, b2, a0, a1, a2] = if (1..=3).contains(&i) {
        let (up, down) = (alpha * a, alpha / a);
        [
            1.0 + up,
            -2.0 * cos,
            1.0 - up,
            1.0 + down,
            -2.0 * cos,
            1.0 - down,
        ]
    } else {
        // The high shelf is the low shelf with inverted cosine/turn.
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

pub fn room(gains: &[f32; 5]) -> f64 {
    10f64.powf(-f64::from(gains.iter().copied().fold(0.0f32, f32::max)) / 20.0)
}

pub struct Equalizer {
    sample_rate: f64,
    gains: [f32; 5],
    bands: [Band; 5],
    /// Lowers everything by the largest boost so nothing clips.
    pre: f64,
    /// Direct Form II transposed state per channel and band.
    past: [[[f64; 2]; 5]; 2],
}

impl Equalizer {
    pub fn new(gains: [f32; 5], sample_rate: u32) -> Self {
        let sr = f64::from(sample_rate.max(8_000));
        let bands = std::array::from_fn(|i| band(i, gains[i], sr));
        Self {
            sample_rate: sr,
            gains,
            bands,
            pre: room(&gains),
            past: Default::default(),
        }
    }

    /// Whether the equalizer is currently a transparent no-op.
    pub fn is_flat(&self) -> bool {
        self.gains == [0.0; 5]
            && self.past.iter().flatten().flatten().all(|x| x.abs() < 1e-6)
    }

    /// Slews bands toward `gains` and processes `n` samples of both channels in place.
    pub fn run(&mut self, sound: &mut [[f32; STEP]; 2], n: usize, gains: [f32; 5]) {
        if gains == [0.0; 5] && self.is_flat() {
            self.past = Default::default();
            return;
        }
        let (bands, pre) = (self.bands, self.pre);
        if gains != self.gains {
            let most = SLIDES * n as f32 / self.sample_rate as f32;
            for (i, (now, to)) in self.gains.iter_mut().zip(gains).enumerate() {
                *now += (to - *now).clamp(-most, most);
                self.bands[i] = band(i, *now, self.sample_rate);
            }
            self.pre = room(&self.gains);
        }
        for (side, past) in sound.iter_mut().zip(&mut self.past) {
            for (i, x) in side[..n].iter_mut().enumerate() {
                let part = (i + 1) as f64 / n as f64;
                let mut y = f64::from(*x) * (pre + (self.pre - pre) * part);
                for ((from, to), [s1, s2]) in bands.iter().zip(&self.bands).zip(past.iter_mut()) {
                    let [b0, b1, b2, a1, a2]: Band =
                        std::array::from_fn(|k| from[k] + (to[k] - from[k]) * part);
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

/* ── Complete Stereo DSP Engine ──────────────────────── */

/// Real-time Spatial Audio + 5-band Equalizer engine.
pub struct SoundProcessor {
    sample_rate: f32,
    reading: Option<(Turn, Vector, u64)>,
    head: Turn,
    filters: [[Filter; 2]; 2],
    past: [[f32; LENGTH]; 2],
    gain: f32,
    effect: f32,
    equalizer: Equalizer,
    level: f32,
}

impl SoundProcessor {
    /// Create a processor initialized immediately to `spatial_on` and `initial_gains`.
    pub fn new(sample_rate: u32, spatial_on: bool, initial_gains: [f32; 5]) -> Self {
        let sr = sample_rate.max(8_000);
        Self {
            sample_rate: sr as f32,
            reading: None,
            head: AHEAD_OF_YOU,
            filters: both(AHEAD_OF_YOU),
            past: [[0.0; LENGTH]; 2],
            gain: 1.0,
            effect: if spatial_on { 1.0 } else { 0.0 },
            equalizer: Equalizer::new(initial_gains, sr),
            level: 0.0,
        }
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }

    pub fn set_reading(&mut self, reading: Option<(Turn, Vector, u64)>) {
        self.reading = reading;
    }

    fn turn(&mut self, now_ns: u64, latest: Option<(Turn, Vector, u64)>, n: usize) {
        if let Some(reading) = latest {
            self.reading = Some(reading);
        }
        let step_secs = n as f32 / self.sample_rate;
        let age = self
            .reading
            .map(|(.., at)| now_ns.saturating_sub(at) as f32 / 1e9);
        let (to, takes) = match (self.reading, age) {
            (Some((head, speed, _)), Some(age)) if age < LOST => {
                (ahead(head, speed, age), SETTLES)
            }
            _ => (AHEAD_OF_YOU, RETURNS),
        };
        self.head = towards(self.head, to, 1.0 - (-step_secs / takes).exp());
    }

    /// Process up to `STEP` stereo samples.
    pub fn step(
        &mut self,
        input: [&[f32]; 2],
        spatial_off: bool,
        gains: [f32; 5],
        latest_pose: Option<(Turn, Vector, u64)>,
        now_ns: u64,
    ) -> [[f32; STEP]; 2] {
        let n = input[0].len().min(STEP);
        let step_secs = n as f32 / self.sample_rate;
        let effect = self.effect;
        self.effect = approach(
            effect,
            if spatial_off { 0.0 } else { 1.0 },
            n,
            CHANGES,
            self.sample_rate,
        );
        let plain = effect == 0.0 && self.effect == 0.0;
        let before = self.filters;
        if !plain {
            self.turn(now_ns, latest_pose, n);
            self.filters = both(self.head);
        }
        let moved = before != self.filters;
        let mut out = [[0.0f32; STEP]; 2];
        for (speaker, sound) in input.iter().enumerate() {
            let mut line = [0.0f32; LENGTH + STEP];
            line[..LENGTH].copy_from_slice(&self.past[speaker]);
            line[LENGTH..LENGTH + n].copy_from_slice(&sound[..n]);
            for ear in (0..2).filter(|_| !plain) {
                let new = hear(&line, &self.filters[speaker][ear], n);
                let old = if moved {
                    hear(&line, &before[speaker][ear], n)
                } else {
                    new
                };
                for i in 0..n {
                    let part = (i + 1) as f32 / n as f32;
                    out[ear][i] += old[i] + (new[i] - old[i]) * part;
                }
            }
            self.past[speaker].copy_from_slice(&line[n..n + LENGTH]);
        }
        for (side, sound) in out.iter_mut().zip(input) {
            for (i, (x, y)) in side.iter_mut().zip(&sound[..n]).enumerate() {
                *x = y + (*x - y) * (effect + (self.effect - effect) * i as f32 / n as f32);
            }
        }
        self.equalizer.run(&mut out, n, gains);
        let plain = plain && self.equalizer.is_flat();
        // Prevent clipping when two spatialized channels sum.
        let peak = out
            .iter()
            .flat_map(|side| &side[..n])
            .fold(0.0f32, |p, x| p.max(x.abs()));
        let most = if plain { 1.0 } else { 0.98 };
        let fits = if peak > most { most / peak } else { 1.0 };
        let from = self.gain.min(fits);
        self.gain = fits.min(from + step_secs * 0.5);
        let level = self.level;
        self.level = approach(level, 1.0, n, COMES_IN, self.sample_rate);
        for side in &mut out {
            for (i, x) in side[..n].iter_mut().enumerate() {
                let part = i as f32 / n as f32;
                *x *= (from + (self.gain - from) * part) * (level + (self.level - level) * part);
            }
        }
        out
    }

    /// Process an interleaved stereo `f32` buffer (used by Windows APO `APOProcess`).
    /// Returns the peak input amplitude observed.
    pub fn process_interleaved_stereo(
        &mut self,
        input: &[f32],
        output: &mut [f32],
        frames: usize,
        words: Option<&[AtomicU32; WORDS]>,
        now_ns: u64,
    ) -> f32 {
        let mut loudest = 0.0f32;
        let spatial_off = words.map(shared_is_plain).unwrap_or(true);
        let gains = words.map(shared_gains).unwrap_or([0.0; 5]);

        for at in (0..frames).step_by(STEP) {
            let n = STEP.min(frames - at);
            let mut in_buf = [[0.0f32; STEP]; 2];
            for i in 0..n {
                let idx = (at + i) * 2;
                let l = input.get(idx).copied().unwrap_or(0.0);
                let r = input.get(idx + 1).copied().unwrap_or(0.0);
                let l = if l.is_finite() { l } else { 0.0 };
                let r = if r.is_finite() { r } else { 0.0 };
                loudest = loudest.max(l.abs()).max(r.abs());
                in_buf[0][i] = l;
                in_buf[1][i] = r;
            }
            let pose = words.and_then(shared_read_pose);
            let out = self.step([&in_buf[0][..n], &in_buf[1][..n]], spatial_off, gains, pose, now_ns);
            for i in 0..n {
                let idx = (at + i) * 2;
                if idx + 1 < output.len() {
                    output[idx] = out[0][i];
                    output[idx + 1] = out[1][i];
                }
            }
        }
        // `words` may be read-only memory here.
        loudest
    }
}

fn approach(from: f32, to: f32, n: usize, secs: f32, sample_rate: f32) -> f32 {
    let most = n as f32 / (secs * sample_rate);
    from + (to - from).clamp(-most, most)
}

/// `n` samples of what an ear hears. Tap-outer loop auto-vectorizes cleanly.
fn hear(line: &[f32; LENGTH + STEP], filter: &Filter, n: usize) -> [f32; STEP] {
    let mut out = [0.0; STEP];
    for (late, tap) in filter.iter().enumerate().filter(|(_, tap)| **tap != 0.0) {
        for (x, y) in out[..n]
            .iter_mut()
            .zip(&line[LENGTH - late..LENGTH - late + n])
        {
            *x += tap * y;
        }
    }
    out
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
        assert!(power(&l[0]) > 3.0 * power(&l[1]));
        assert!(arrives(&l[0]) < arrives(&l[1]));
        assert_eq!((l[0], l[1]), (r[1], r[0]));
    }

    #[test]
    fn stay_in_place_when_the_head_turns() {
        let [near, far] = place(left(30.0), 30.0);
        assert_eq!(arrives(&near), arrives(&far));
        assert!((power(&near) / power(&far) - 1.0).abs() < 0.01);
        let [near, far] = place(left(90.0), 30.0);
        assert!(power(&far) > 3.0 * power(&near));
    }

    #[test]
    fn looks_ahead_only_when_it_moves() {
        assert_eq!(ahead(left(10.0), [0.0, 0.05, 0.0], 0.02), left(10.0));
        let turn = 2.0 * ahead(AHEAD_OF_YOU, [0.0, 2.0, 0.0], 0.0)[2]
            .asin()
            .to_degrees();
        assert!((10.0..18.0).contains(&turn), "{turn}");
    }

    #[test]
    fn equalizer_does_what_it_says_at_48k_and_44k() {
        let gains = [6.0, -9.0, 3.0, -4.0, 8.0];
        for sr in [48_000u32, 44_100u32] {
            let hears = |freq: f64, gains: [f32; 5]| {
                let mut eq = Equalizer::new(gains, sr);
                let mut most = 0.0f32;
                for step in 0..750 {
                    let tone = std::array::from_fn(|i| {
                        ((step * STEP + i) as f64 * freq * std::f64::consts::TAU / f64::from(sr))
                            .sin() as f32
                            / 4.0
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
                let (freq, db) = match i {
                    0 => (15.0, gains[i]),
                    4 => (19_000.0, gains[i]),
                    _ => (*freq, gains[i]),
                };
                let heard = hears(freq, one);
                assert!(
                    (heard - db).abs() < 0.9,
                    "{sr}Hz @ {freq}Hz: {heard} dB instead of {db}"
                );
            }
            assert!(hears(910.0, [0.0; 5]).abs() < 0.01);
        }
    }

    #[test]
    fn shared_seqlock_roundtrip_and_interleaved_processing() {
        let words: [AtomicU32; WORDS] = std::array::from_fn(|_| AtomicU32::new(0));
        shared_write_controls(&words, true, [3.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(!shared_is_plain(&words));
        assert_eq!(shared_gains(&words), [3.0, 0.0, 0.0, 0.0, 0.0]);

        shared_write_pose(&words, 2, left(25.0), [0.0, 0.5, 0.0], 1_000_000);
        let (t, s, at) = shared_read_pose(&words).unwrap();
        assert_eq!((t, s, at), (left(25.0), [0.0, 0.5, 0.0], 1_000_000));

        let mut proc = SoundProcessor::new(48_000, true, [0.0; 5]);
        let mut input = vec![0.0f32; 512 * 2];
        for i in 0..512 {
            let v = (i as f32 * 0.05).sin() * 0.25;
            input[i * 2] = v;
            input[i * 2 + 1] = v;
        }
        let mut output = vec![0.0f32; 512 * 2];
        let peak = proc.process_interleaved_stereo(&input, &mut output, 512, Some(&words), 2_000_000);
        assert!(peak > 0.2);
        // It may not write there. Linux's plugin does it itself.
        assert_eq!(shared_last_sounded(&words), 0);
        shared_mark_sounded(&words, 2_000_000);
        assert_eq!(shared_last_sounded(&words), 2_000_000);
        assert!(output.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }

    #[test]
    fn measurements_are_whole() {
        assert_eq!(EARS.len(), ELEVATIONS * AZIMUTHS * (TAPS + 1) * 2);
    }
}
