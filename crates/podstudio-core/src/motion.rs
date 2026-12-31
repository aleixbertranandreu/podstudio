//! Where the head points, from the headphones that measure it.
//!
//! The sensor is on the same list as the heart rate's, and its number changes with the firmware
//! too. It gives the turn of an earbud as a quaternion, and the list says how that earbud sits in
//! the ear: with both, the angles are the head's. LibrePods and MousePods described the readings
//! before; see docs/protocol.md.

use crate::heart::{ask_list, every, fields, Value, LISTED, LIST_END, MEASURED, SENSORS};

const NAME: &[u8] = b"devmotion";
/// How the earbud sits, followed by its kind and length: eight bytes.
const SITS: &[u8] = b"H2HTransformation";
const SITS_KIND: [u8; 4] = [8, 0, 0, 0x0A];
/// Twenty-five times a second.
const INTERVAL_US: u32 = 40_000;

const INTERVAL_SECS: f32 = INTERVAL_US as f32 / 1e6;

/// Real part first. The head's axes are right, up and back.
pub type Turn = [f32; 4];
/// Radians a second around each axis.
pub type Speed = [f32; 3];

fn then(a: Turn, b: Turn) -> Turn {
    let ([aw, ax, ay, az], [bw, bx, by, bz]) = (a, b);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

fn back([w, x, y, z]: Turn) -> Turn {
    [w, -x, -y, -z]
}

fn shorts<const N: usize>(data: &[u8]) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f32::from(i16::from_le_bytes([*data.get(2 * i)?, *data.get(2 * i + 1)?])) / 32768.0;
    }
    Some(out)
}

/// How the earbud sits, from its entry in the list.
fn sits(entry: &[u8]) -> Option<Turn> {
    let at = entry.windows(SITS.len()).position(|w| w == SITS)? + SITS.len().next_multiple_of(4);
    let [x, y, z, w] = shorts(entry.get(at..)?.strip_prefix(&SITS_KIND)?)?;
    let size = w * w + x * x + y * y + z * z;
    (0.9..1.1).contains(&size).then_some([w, x, y, z])
}

/// The earbud's turn. They leave out the real part, which is never negative.
fn turn(payload: &[u8]) -> Option<Turn> {
    if payload.first() != Some(&1) {
        return None;
    }
    let [x, y, z] = shorts(payload.get(20..)?)?;
    let size = x * x + y * y + z * z;
    // All zeros until the sensor starts.
    (size > 0.0 && size <= 1.0).then(|| [(1.0 - size).sqrt(), x, y, z])
}

/// How fast the earbud turns, as `turn` has it.
fn speed(payload: &[u8]) -> Option<Speed> {
    // 512 is one radian a second.
    shorts(payload.get(26..)?).map(|v| v.map(|x| x * 64.0))
}

/// Degrees from where the head pointed at the start: to the left, up, and leaning left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Angles {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// With up as the second axis, and backwards as the third.
fn angles([w, x, y, z]: Turn) -> Angles {
    Angles {
        yaw: (2.0 * (w * y + x * z)).atan2(1.0 - 2.0 * (x * x + y * y)).to_degrees(),
        pitch: (2.0 * (w * x - y * z)).clamp(-1.0, 1.0).asin().to_degrees(),
        roll: (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (x * x + z * z)).to_degrees(),
    }
}

/// Part of the way from one turn to another.
fn towards(a: Turn, b: Turn, part: f32) -> Turn {
    let near = if a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    let out: Turn = std::array::from_fn(|i| a[i] + (near * b[i] - a[i]) * part);
    let size = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    out.map(|x| x / size)
}

/// Slower than this, in radians a second, the head is still.
const STILL: f32 = 0.2;
/// After this long still, in seconds, it's looking at something else, or the chair turned.
const STAYS: f32 = 4.0;
const MOVES_OVER: f32 = 0.7;

/// Where the front is, for the sound: where the head points at first, and later wherever it
/// stays.
#[derive(Debug, Default)]
struct Front {
    centre: Option<Turn>,
    still: f32,
}

impl Front {
    /// The head's turn from there. Call it once per reading.
    fn see(&mut self, head: Turn, speed: Speed) -> Turn {
        let fast = speed.iter().map(|x| x * x).sum::<f32>().sqrt();
        self.still = if fast < STILL { self.still + INTERVAL_SECS } else { 0.0 };
        let mut centre = *self.centre.get_or_insert(head);
        if self.still > STAYS {
            centre = towards(centre, head, INTERVAL_SECS / MOVES_OVER);
        }
        self.centre = Some(centre);
        then(back(centre), head)
    }
}

/// What came of a packet from the sensors.
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    pub send: Vec<Vec<u8>>,
    pub angles: Option<Angles>,
    /// The head's turn from the front, and its speed, to keep sounds in place.
    pub turn: Option<(Turn, Speed)>,
}

/// Follows the head over one connection, while something wants to.
#[derive(Debug, Default)]
pub struct Tracker {
    /// For the angles.
    wanted: bool,
    /// For the sound.
    sound: bool,
    front: Front,
    sensor: Option<(u8, Turn)>,
    /// They listed their sensors, and this one wasn't there.
    missing: bool,
    seq: u8,
    centre: Option<Turn>,
}

impl Tracker {
    pub fn is_missing(&self) -> bool {
        self.is_on() && self.missing
    }

    pub fn is_on(&self) -> bool {
        self.wanted || self.sound
    }

    /// Returns what to send. Where the head points now becomes the centre.
    pub fn set(&mut self, on: bool) -> Vec<Vec<u8>> {
        let was = self.is_on();
        self.wanted = on;
        self.centre = None;
        self.changed(was, on)
    }

    /// The same, for the sound. Ask again if they stop measuring.
    pub fn set_sound(&mut self, on: bool) -> Vec<Vec<u8>> {
        let was = self.is_on();
        if !self.sound {
            self.front = Front::default();
        }
        self.sound = on;
        self.changed(was, on)
    }

    fn changed(&mut self, was: bool, on: bool) -> Vec<Vec<u8>> {
        if on {
            self.missing = false;
            // The number may have changed since the last time.
            return vec![ask_list()];
        }
        if self.is_on() {
            return Vec::new();
        }
        self.missing = false;
        self.sensor.filter(|_| was).map(|(id, _)| self.command(id, 0)).into_iter().collect()
    }

    fn command(&mut self, sensor: u8, interval_us: u32) -> Vec<u8> {
        self.seq = self.seq % 127 + 1;
        every(sensor, self.seq, interval_us)
    }

    /// Takes any packet. None if it has nothing to do with this.
    pub fn packet(&mut self, pkt: &[u8]) -> Option<Moved> {
        if pkt.len() <= 12 || pkt[..10] != SENSORS {
            return None;
        }
        let (mut out, mut mine) = (Moved::default(), false);
        let (mut found, mut listed) = (false, false);
        for (field, value) in fields(&pkt[12..]) {
            let Value::Bytes(part) = value else { continue };
            let (mut id, mut payload) = (0, None);
            for (inner, value) in fields(part) {
                match (inner, value) {
                    (1, Value::Number(n)) => id = u8::try_from(n).unwrap_or(0),
                    (3, Value::Bytes(b)) => payload = Some(b),
                    _ => {}
                }
            }
            listed |= field == LISTED || field == LIST_END;
            if field == LISTED && part.windows(NAME.len()).any(|w| w == NAME) {
                let Some(sits) = sits(part).filter(|_| (1..128).contains(&id)) else { continue };
                // Each earbud sits its own way.
                if self.sensor.is_some_and(|(_, before)| before != sits) {
                    self.centre = None;
                    self.front = Front::default();
                }
                self.sensor = Some((id, sits));
                (found, mine) = (true, true);
            }
            let Some((_, sits)) = self.sensor.filter(|(sensor, _)| field == MEASURED && *sensor == id)
            else {
                continue;
            };
            mine = true;
            let Some(payload) = payload else { continue };
            let Some(head) = turn(payload).map(|turn| then(turn, back(sits))) else { continue };
            if self.wanted {
                let centre = *self.centre.get_or_insert(head);
                out.angles = Some(angles(then(back(centre), head)));
            }
            if let Some([x, y, z]) = speed(payload).filter(|_| self.sound) {
                let [_, x, y, z] = then(then(sits, [0.0, x, y, z]), back(sits));
                out.turn = Some((self.front.see(head, [x, y, z]), [x, y, z]));
            }
        }
        if listed && self.is_on() {
            self.missing = self.sensor.is_none();
            if let Some((id, _)) = self.sensor.filter(|_| found) {
                out.send.push(self.command(id, INTERVAL_US));
            }
            mine = true;
        }
        mine.then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heart::message;

    /// Two moments of AirPods Pro 3, ten seconds apart, and how that earbud sits.
    const SITTING: [u8; 8] = [0xCC, 0x50, 0x2A, 0xEB, 0x3B, 0xAD, 0xAF, 0x32];
    const FIRST: [u8; 6] = [0x9F, 0xCB, 0xB0, 0x56, 0x9A, 0xFF];
    const LAST: [u8; 6] = [0x49, 0xC4, 0x41, 0x51, 0x36, 0x02];

    fn part(field: u8, id: u8, inner: u8, data: &[u8]) -> Vec<u8> {
        let mut body = vec![8, id, inner << 3 | 2];
        let two = |n: usize| [(n & 0x7F) as u8 | 0x80, (n >> 7) as u8];
        body.extend(two(data.len()));
        body.extend(data);
        [&[field << 3 | 2], &two(body.len())[..], &body].concat()
    }

    fn listed(id: u8, name: &[u8]) -> Vec<u8> {
        let entry = [name, b"6\0\0", SITS, &[1, 0, 0], &SITS_KIND, &SITTING, &[2, 0]].concat();
        let other = part(5, 14, 2, b"activity\0");
        message(&[&[8, 1], &other[..], &part(5, id, 2, &entry)].concat())
    }

    fn measured(id: u8, seq: &[u8], turn: &[u8]) -> Vec<u8> {
        let payload = [&[1], &[0; 19][..], turn, &[0; 32]].concat();
        message(&[&[8], seq, &[0x10, 1], &part(7, id, 3, &payload)].concat())
    }

    #[test]
    fn follows_the_head() {
        let mut t = Tracker::default();
        assert_eq!(t.packet(&measured(16, &[5], &FIRST)), None);
        assert_eq!(t.set(true), [ask_list()]);
        assert_eq!(t.packet(&listed(16, NAME)).unwrap().send, [every(16, 1, 40_000)]);
        let mut at = |seq: &[u8], turn: &[u8]| t.packet(&measured(16, seq, turn)).unwrap().angles;
        assert_eq!(at(&[5], &[0; 6]), None, "not started");
        assert_eq!(at(&[6], &FIRST), Some(Angles::default()));
        // The number of the message can take two bytes, which moves everything after it.
        let end = at(&[0x80, 1], &LAST).unwrap();
        for (is, was) in [(end.yaw, 0.0), (end.pitch, 0.0), (end.roll, 0.0)] {
            assert!((is - was as f32).abs() < 15.0, "{end:?}");
        }
        assert_ne!(end, Angles::default());
        assert_eq!(t.set(false), [every(16, 2, 0)]);
        assert_eq!(t.packet(&measured(16, &[7], &FIRST)).unwrap().angles, None);
    }

    #[test]
    fn games_and_sound_share_the_sensor() {
        let mut t = Tracker::default();
        assert_eq!(t.set_sound(true), [ask_list()]);
        assert_eq!(t.packet(&listed(16, NAME)).unwrap().send, [every(16, 1, 40_000)]);
        let moved = t.packet(&measured(16, &[5], &FIRST)).unwrap();
        assert!(moved.angles.is_none() && moved.turn.is_some());
        t.set(true);
        assert!(t.set_sound(false).is_empty(), "a game still wants it");
        let moved = t.packet(&measured(16, &[6], &FIRST)).unwrap();
        assert!(moved.angles.is_some() && moved.turn.is_none());
        assert_eq!(t.set(false), [every(16, 2, 0)]);
    }

    #[test]
    fn the_front_moves_to_where_the_head_stays() {
        let left = |deg: f32| {
            let half = deg.to_radians() / 2.0;
            [half.cos(), 0.0, half.sin(), 0.0]
        };
        let readings = |secs: f32| 0..(secs / INTERVAL_SECS) as usize;
        let mut front = Front::default();
        front.see(left(0.0), [0.0; 3]);
        let seen = readings(3.5).map(|_| front.see(left(40.0), [0.0; 3])).last().unwrap();
        assert!((angles(seen).yaw - 40.0).abs() < 0.01, "a glance changes nothing");
        // Moving starts the count again.
        front.see(left(41.0), [0.0, 1.0, 0.0]);
        let seen = readings(3.5).map(|_| front.see(left(40.0), [0.0; 3])).last().unwrap();
        assert!((angles(seen).yaw - 40.0).abs() < 0.01);
        let seen = readings(4.0).map(|_| front.see(left(40.0), [0.0; 3])).last().unwrap();
        assert!(angles(seen).yaw.abs() < 1.0, "{seen:?}");
    }

    #[test]
    fn each_angle_is_its_own() {
        let half = 10f32.to_radians();
        let (c, s) = (half.cos(), half.sin());
        let near = |a: Angles, yaw: f32, pitch: f32, roll: f32| {
            let off = [a.yaw - yaw, a.pitch - pitch, a.roll - roll];
            assert!(off.iter().all(|d| d.abs() < 0.01), "{a:?}");
        };
        near(angles([c, 0.0, s, 0.0]), 20.0, 0.0, 0.0);
        near(angles([c, s, 0.0, 0.0]), 0.0, 20.0, 0.0);
        near(angles([c, 0.0, 0.0, s]), 0.0, 0.0, 20.0);
        near(angles(then([c, 0.0, s, 0.0], [c, s, 0.0, 0.0])), 20.0, 20.0, 0.0);
    }

    #[test]
    fn says_when_they_do_not_have_it() {
        let mut t = Tracker::default();
        assert!(t.packet(&listed(20, b"HeartRate")).is_none() && !t.is_missing());
        t.set(true);
        assert_eq!(t.packet(&listed(20, b"HeartRate")), Some(Moved::default()));
        assert!(t.is_missing());
        assert!(t.packet(&listed(16, NAME)).is_some() && !t.is_missing());
    }

    #[test]
    fn damaged_packets_are_ignored() {
        let mut t = Tracker::default();
        t.set(true);
        for whole in [listed(16, NAME), measured(16, &[5], &FIRST)] {
            for n in 0..whole.len() {
                assert!(t.packet(&whole[..n]).is_none_or(|m| m.angles.is_none()), "{n} bytes");
            }
        }
    }
}
