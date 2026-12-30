//! Heart rate from the headphones that measure it (AirPods Pro 3, Powerbeats Pro 2).
//!
//! Their sensors share a channel with head tracking. Each has a number, which changes with the
//! firmware, so PodStudio asks for the list and looks the heart rate one up. The messages are
//! Protocol Buffers. Facts about them come from the work of autopods, of Linux Client for
//! AirPods Pro and of LibrePods; see docs/protocol.md.
//!
//! Readings are only kept in memory, and only while the user is measuring.

use crate::aap::{AAP_HEADER, OP_CONTROL};
use serde::{Deserialize, Serialize};

/// What every sensor packet starts with. Two bytes with the message's length follow.
const SENSORS: [u8; 10] = [4, 0, 4, 0, 0x17, 0, 0, 0, 0x10, 0];
const NAME: &[u8] = b"HeartRateService";
/// Fields of a message: a sensor in the list, and something one of them measured.
const LISTED: u64 = 5;
const MEASURED: u64 = 7;
/// Comes once all of them have been listed.
const LIST_END: u64 = 12;
/// Below this the sensor is still settling, and can be off by half.
const SURE: u8 = 0x80;
const INTERVAL_US: u32 = 1_000_000;
/// The user's choice, stored in the headphones, of whether they may measure at all.
const CMD_ALLOWED: u8 = 0x30;

/// How long to wait for the list, or for a sure reading, before trying again.
const PATIENCE: f64 = 20.0;
/// Seconds each point of the history covers, and how many are kept: half an hour.
const SPAN: f64 = 10.0;
const POINTS: usize = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeartStatus {
    #[default]
    Off,
    /// Waiting for the first sure reading.
    Measuring,
    Live,
    /// Neither earbud is in.
    NotWorn,
    /// The sensor can't find a pulse for now.
    NoReading,
    /// Another device is using them, and they only measure for the one that is.
    InUse,
    /// They don't offer the sensor to this computer.
    Unavailable,
}

/// Whether the headphones can measure now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    Yes,
    NotWorn,
    InUse,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeartRate {
    pub status: HeartStatus,
    pub bpm: Option<u8>,
    pub low: Option<u8>,
    pub high: Option<u8>,
    pub average: Option<u8>,
    /// One value every ten seconds, oldest first; null where nothing was measured.
    pub history: Vec<Option<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Sensor(u8),
    ListEnd,
    Reading(u8),
    /// It's on, but not sure of what it sees.
    Unsure,
    Allowed(bool),
}

/// A number and what follows it.
fn varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (i, b) in data.iter().enumerate().take(9) {
        value |= u64::from(b & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value, &data[i + 1..]));
        }
    }
    None
}

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message, up to the first one that makes no sense.
fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, Value<'_>)> {
    std::iter::from_fn(move || {
        let (key, rest) = varint(data)?;
        let (value, rest) = varint(rest)?;
        let value = match key & 7 {
            0 => {
                data = rest;
                Value::Number(value)
            }
            2 => {
                let len = usize::try_from(value).ok().filter(|n| *n <= rest.len())?;
                let (bytes, after) = rest.split_at(len);
                data = after;
                Value::Bytes(bytes)
            }
            _ => return None,
        };
        Some((key >> 3, value))
    })
}

fn parse(pkt: &[u8], sensor: Option<u8>) -> Option<Event> {
    if pkt.len() >= 8 && pkt[..4] == AAP_HEADER && pkt[4..6] == OP_CONTROL.to_le_bytes() {
        return (pkt[6] == CMD_ALLOWED).then(|| Event::Allowed(pkt[7] == 1));
    }
    if pkt.len() <= 12 || pkt[..10] != SENSORS {
        return None;
    }
    for (field, value) in fields(&pkt[12..]) {
        let Value::Bytes(part) = value else { continue };
        if field == LIST_END {
            return Some(Event::ListEnd);
        }
        let (mut id, mut payload) = (0, None);
        for (inner, value) in fields(part) {
            match (inner, value) {
                (1, Value::Number(n)) => id = u8::try_from(n).unwrap_or(0),
                (3, Value::Bytes(b)) => payload = Some(b),
                _ => {}
            }
        }
        if field == LISTED && (1..128).contains(&id) && part.windows(NAME.len()).any(|w| w == NAME) {
            return Some(Event::Sensor(id));
        }
        if field == MEASURED && Some(id) == sensor {
            // Eighteen bytes: 1, beats per minute, how sure, a counter and a time. A longer
            // one follows when it stops.
            return Some(match payload? {
                [1, bpm @ 30..=220, sure, rest @ ..] if *sure >= SURE && rest.len() == 15 => {
                    Event::Reading(*bpm)
                }
                _ => Event::Unsure,
            });
        }
    }
    None
}

/// Whether it's a packet with the list of sensors, which isn't head tracking.
pub fn is_list(pkt: &[u8]) -> bool {
    pkt.len() > 12
        && pkt[..10] == SENSORS
        && fields(&pkt[12..]).any(|(field, _)| field == LISTED)
}

fn message(body: &[u8]) -> Vec<u8> {
    let mut pkt = SENSORS.to_vec();
    pkt.extend((body.len() as u16).to_le_bytes());
    pkt.extend(body);
    pkt
}

fn ask_list() -> Vec<u8> {
    message(&[0x22, 0])
}

fn command(sensor: u8, seq: u8, on: bool) -> Vec<u8> {
    let mut body = vec![8, seq, 0x10, 2, 0x42, 0x0B, 8, sensor, 0x10, 2, 0x1A, 5, 1];
    body.extend((if on { INTERVAL_US } else { 0 }).to_le_bytes());
    message(&body)
}

/// Measures the heart rate over one connection, while the user wants to.
#[derive(Debug, Default)]
pub struct Monitor {
    wanted: bool,
    allowed: Option<bool>,
    sensor: Option<u8>,
    /// The number is known from the current list.
    found: bool,
    running: bool,
    seq: u8,
    /// When something was last asked for, or surely read.
    since: f64,
    /// When the history starts, and what's in the point being filled.
    started: f64,
    point: (u32, u32),
    total: (u32, u32),
    view: HeartRate,
}

impl Monitor {
    pub fn view(&self) -> &HeartRate {
        &self.view
    }

    pub fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// The user starts or stops measuring. Returns what to send.
    pub fn set(&mut self, on: bool, ready: Ready, now: f64) -> Vec<Vec<u8>> {
        if on == self.wanted {
            return Vec::new();
        }
        self.wanted = on;
        if !on {
            let out = self.stop();
            self.view = HeartRate::default();
            return out;
        }
        (self.point, self.total, self.started) = ((0, 0), (0, 0), now);
        self.view = HeartRate { status: HeartStatus::Measuring, ..Default::default() };
        let mut out = Vec::new();
        if self.allowed == Some(false) {
            out.push(crate::aap::build_control_packet(CMD_ALLOWED, 1).to_vec());
        }
        self.since = 0.0;
        out.extend(self.tick(ready, now));
        out
    }

    fn is_waiting(&self) -> bool {
        matches!(self.view.status, HeartStatus::NotWorn | HeartStatus::InUse)
    }

    fn stop(&mut self) -> Vec<Vec<u8>> {
        if !std::mem::take(&mut self.running) {
            return Vec::new();
        }
        self.sensor.map(|s| self.command(s, false)).into_iter().collect()
    }

    fn command(&mut self, sensor: u8, on: bool) -> Vec<u8> {
        self.seq = self.seq % 127 + 1;
        command(sensor, self.seq, on)
    }

    /// Call it now and then, and when `ready` changes. Returns what to send.
    pub fn tick(&mut self, ready: Ready, now: f64) -> Vec<Vec<u8>> {
        if !self.wanted {
            return Vec::new();
        }
        self.advance(now);
        let waiting = match ready {
            Ready::Yes => None,
            Ready::NotWorn => Some(HeartStatus::NotWorn),
            Ready::InUse => Some(HeartStatus::InUse),
        };
        if let Some(why) = waiting {
            (self.view.status, self.view.bpm, self.since) = (why, None, 0.0);
            // They list their sensors again for whoever uses them next.
            self.found &= ready != Ready::InUse;
            return self.stop();
        }
        if self.is_waiting() {
            self.view.status = HeartStatus::Measuring;
        }
        if self.since > 0.0 && now - self.since < PATIENCE {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.since > 0.0 {
            // Start over: the sensor may have another number by now.
            let why = if self.found { HeartStatus::NoReading } else { HeartStatus::Unavailable };
            (self.view.status, self.view.bpm) = (why, None);
            out = self.stop();
            self.found = false;
        }
        self.since = now;
        out.push(match self.sensor.filter(|_| self.found) {
            Some(sensor) => {
                self.running = true;
                self.command(sensor, true)
            }
            None => ask_list(),
        });
        out
    }

    /// Takes any packet. Returns what to send if it came from the sensors for this.
    pub fn packet(&mut self, pkt: &[u8], now: f64) -> Option<Vec<Vec<u8>>> {
        match parse(pkt, self.sensor)? {
            Event::Allowed(yes) => {
                self.allowed = Some(yes);
                return None;
            }
            Event::Sensor(id) => {
                self.sensor = Some(id);
                self.found = true;
                if self.wanted && !self.running && !self.is_waiting() {
                    self.running = true;
                    self.since = now;
                    return Some(vec![self.command(id, true)]);
                }
            }
            Event::ListEnd => {
                if self.view.status == HeartStatus::Measuring && !self.found {
                    self.view.status = HeartStatus::Unavailable;
                }
            }
            Event::Reading(bpm) if self.wanted && self.running => {
                self.advance(now);
                self.since = now;
                self.view.status = HeartStatus::Live;
                self.view.bpm = Some(bpm);
                self.view.low = Some(self.view.low.map_or(bpm, |l| l.min(bpm)));
                self.view.high = Some(self.view.high.map_or(bpm, |h| h.max(bpm)));
                for sum in [&mut self.point, &mut self.total] {
                    *sum = (sum.0 + u32::from(bpm), sum.1 + 1);
                }
                self.view.average = mean(self.total);
                if let Some(last) = self.view.history.last_mut() {
                    *last = mean(self.point);
                }
            }
            Event::Reading(_) | Event::Unsure => {}
        }
        Some(Vec::new())
    }

    /// Opens the points of the history up to now.
    fn advance(&mut self, now: f64) {
        let points = |from: f64| ((now - from).max(0.0) / SPAN) as usize + 1;
        if points(self.started) > POINTS * 2 {
            // The computer slept.
            self.started = now;
            self.view.history.clear();
            self.point = (0, 0);
        }
        let due = points(self.started);
        let shown = &mut self.view.history;
        while shown.len() < due {
            shown.push(None);
            self.point = (0, 0);
        }
        if shown.len() > POINTS {
            let extra = shown.len() - POINTS;
            shown.drain(..extra);
            self.started += extra as f64 * SPAN;
        }
    }
}

fn mean((sum, count): (u32, u32)) -> Option<u8> {
    (count > 0).then(|| ((sum + count / 2) / count) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: f64 = 1000.0;

    fn listed(id: u8) -> Vec<u8> {
        let mut part = vec![8, id, 0x12, 17];
        part.extend(NAME);
        part.push(0);
        // Another sensor first, as they send it.
        let mut body = vec![8, 0x23, 0x10, 1, 0x2A, 0x0F, 8, 0x13, 0x12, 0x0B];
        body.extend(b"HostLibHID\0");
        body.extend([0x2A, part.len() as u8]);
        body.extend(part);
        message(&body)
    }

    fn measured(id: u8, bpm: u8, sure: u8) -> Vec<u8> {
        let mut body = vec![8, 0x27, 0x10, 1, 0x3A, 0x16, 8, id, 0x1A, 0x12, 1, bpm, sure];
        body.extend([4, 0, 2, 0x68, 0x84, 0x94, 0x45, 0x15, 6, 0, 0, 0, 0x20, 0, 0]);
        message(&body)
    }

    fn live(m: &mut Monitor) {
        assert_eq!(m.set(true, Ready::Yes, T), [ask_list()]);
        assert_eq!(m.packet(&listed(20), T).unwrap(), [command(20, 1, true)]);
    }

    #[test]
    fn finds_the_sensor_and_reads_it() {
        assert_eq!(parse(&listed(20), None), Some(Event::Sensor(20)));
        assert_eq!(parse(&measured(20, 93, 0xA5), Some(20)), Some(Event::Reading(93)));
        assert_eq!(parse(&measured(20, 169, 0x14), Some(20)), Some(Event::Unsure));
        assert_eq!(parse(&measured(20, 0, 0xEB), Some(20)), Some(Event::Unsure));
        assert_eq!(parse(&measured(20, 93, 0xA5), Some(19)), None, "another sensor");
        assert_eq!(parse(&measured(20, 93, 0xA5), None), None);
        assert!(is_list(&listed(20)) && !is_list(&measured(20, 93, 0xA5)));
    }

    #[test]
    fn damaged_packets_are_ignored() {
        for whole in [listed(20), measured(20, 93, 0xA5)] {
            for n in 0..whole.len() {
                assert_eq!(parse(&whole[..n], Some(20)), None, "{n} bytes");
            }
        }
        assert_eq!(parse(&message(&[0x3A, 255, 255, 255, 255, 255, 255, 255, 255, 255]), None), None);
        assert_eq!(parse(&message(&[0x3D, 1, 2, 3, 4]), None), None);
    }

    #[test]
    fn start_and_stop_commands() {
        let hex = |p: Vec<u8>| p.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let head = "0400040017000000100011000807";
        assert_eq!(hex(command(20, 7, true)), format!("{head}1002420b081410021a050140420f00"));
        assert_eq!(hex(command(20, 7, false)), format!("{head}1002420b081410021a050100000000"));
    }

    #[test]
    fn measures_while_wanted() {
        let mut m = Monitor::default();
        assert!(m.packet(&measured(20, 93, 0xA5), T).is_none());
        assert_eq!(m.view().status, HeartStatus::Off);
        live(&mut m);
        m.packet(&measured(20, 150, 0x14), T + 1.0);
        assert_eq!((m.view().status, m.view().bpm), (HeartStatus::Measuring, None), "not sure yet");
        for (i, bpm) in [70, 80, 75].into_iter().enumerate() {
            m.packet(&measured(20, bpm, 0xA5), T + 2.0 + i as f64);
        }
        let v = m.view();
        assert_eq!((v.status, v.bpm), (HeartStatus::Live, Some(75)));
        assert_eq!((v.low, v.high, v.average), (Some(70), Some(80), Some(75)));
        assert_eq!(v.history, [Some(75)]);
        assert_eq!(m.set(false, Ready::Yes, T + 9.0), [command(20, 2, false)]);
        assert_eq!(*m.view(), HeartRate::default(), "nothing is kept");
    }

    #[test]
    fn says_when_there_is_no_sensor_to_use() {
        // As AirPods Pro 3 answer over a channel for short messages.
        let other = message(&[8, 0x23, 0x10, 1, 0x2A, 8, 8, 0x12, 0x12, 4, b'S', b'P', b'L', b'0']);
        let end = message(&[8, 0x24, 0x10, 1, 0x62, 2, 8, 0x12]);
        let mut m = Monitor::default();
        assert_eq!(m.set(true, Ready::Yes, T), [ask_list()]);
        assert_eq!(m.packet(&other, T + 0.1), None);
        assert_eq!(m.packet(&end, T + 0.2), Some(vec![]));
        assert_eq!(m.view().status, HeartStatus::Unavailable);
        // It may show up later.
        assert_eq!(m.tick(Ready::Yes, T + 20.0), [ask_list()]);
        assert_eq!(m.view().status, HeartStatus::Unavailable);
        assert_eq!(m.packet(&listed(20), T + 20.1), Some(vec![command(20, 1, true)]));
        assert_eq!(m.packet(&end, T + 20.2), Some(vec![]));
        m.packet(&measured(20, 70, 0xA5), T + 21.0);
        assert_eq!(m.view().status, HeartStatus::Live);
        // Nor without an answer, while another device has its turn.
        let mut m = Monitor::default();
        m.set(true, Ready::Yes, T);
        assert_eq!(m.tick(Ready::Yes, T + 20.0), [ask_list()]);
        assert_eq!(m.view().status, HeartStatus::Unavailable);
    }

    #[test]
    fn rests_while_not_worn() {
        let mut m = Monitor::default();
        live(&mut m);
        m.packet(&measured(20, 70, 0xA5), T + 1.0);
        assert_eq!(m.tick(Ready::NotWorn, T + 2.0), [command(20, 2, false)]);
        assert_eq!((m.view().status, m.view().bpm), (HeartStatus::NotWorn, None));
        assert!(m.tick(Ready::NotWorn, T + 3.0).is_empty());
        assert_eq!(m.tick(Ready::Yes, T + 4.0), [command(20, 3, true)]);
    }

    #[test]
    fn waits_while_another_device_uses_them() {
        let mut m = Monitor::default();
        assert!(m.set(true, Ready::InUse, T).is_empty());
        assert_eq!(m.view().status, HeartStatus::InUse);
        assert_eq!(m.packet(&listed(20), T + 1.0), Some(vec![]));
        assert_eq!(m.tick(Ready::Yes, T + 2.0), [command(20, 1, true)]);
        m.packet(&measured(20, 70, 0xA5), T + 3.0);
        assert_eq!(m.tick(Ready::InUse, T + 4.0), [command(20, 2, false)]);
        assert_eq!((m.view().status, m.view().bpm), (HeartStatus::InUse, None));
        assert!(m.tick(Ready::InUse, T + 90.0).is_empty());
        // The sensor may have another number by then.
        assert_eq!(m.tick(Ready::Yes, T + 91.0), [ask_list()]);
        assert_eq!(m.view().status, HeartStatus::Measuring);
        assert_eq!(m.packet(&listed(22), T + 91.1), Some(vec![command(22, 3, true)]));
    }

    #[test]
    fn what_follows_a_stop_isnt_head_tracking() {
        let mut body = vec![8, 0x27, 0x10, 1, 0x3A, 0x8B, 3, 8, 20, 0x1A, 0x86, 3];
        body.extend([2; 390]);
        let last = message(&body);
        let mut m = Monitor::default();
        live(&mut m);
        m.set(false, Ready::Yes, T + 1.0);
        assert_eq!(m.packet(&last, T + 1.1), Some(vec![]));
        live_again(&mut m);
        assert_eq!(m.tick(Ready::Yes, T + 22.0).len(), 2, "starts over");
        assert_eq!(m.packet(&last, T + 22.1), Some(vec![]));
    }

    fn live_again(m: &mut Monitor) {
        assert_eq!(m.set(true, Ready::Yes, T + 2.0), [command(20, 3, true)]);
    }

    #[test]
    fn looks_for_the_sensor_again_without_readings() {
        let mut m = Monitor::default();
        live(&mut m);
        assert!(m.tick(Ready::Yes, T + 19.0).is_empty());
        assert_eq!(m.tick(Ready::Yes, T + 20.0), [command(20, 2, false), ask_list()]);
        assert_eq!(m.view().status, HeartStatus::NoReading);
        assert_eq!(m.packet(&listed(22), T + 21.0).unwrap(), [command(22, 3, true)]);
    }

    #[test]
    fn asks_for_permission_only_if_it_was_denied() {
        let mut m = Monitor::default();
        m.packet(&crate::aap::build_control_packet(CMD_ALLOWED, 2), T);
        let sent = m.set(true, Ready::Yes, T);
        assert_eq!(sent, [crate::aap::build_control_packet(CMD_ALLOWED, 1).to_vec(), ask_list()]);
    }

    #[test]
    fn the_history_has_gaps_and_an_end() {
        let mut m = Monitor::default();
        live(&mut m);
        m.packet(&measured(20, 70, 0xA5), T + 1.0);
        m.packet(&measured(20, 90, 0xA5), T + 35.0);
        assert_eq!(m.view().history, [Some(70), None, None, Some(90)]);
        for t in 0..4000 {
            m.packet(&measured(20, 60, 0xA5), T + 40.0 + t as f64);
        }
        assert_eq!(m.view().history.len(), POINTS);
        assert!(m.view().history.iter().all(|p| *p == Some(60)));
        m.packet(&measured(20, 65, 0xA5), T + 90_000.0);
        assert_eq!(m.view().history, [Some(65)], "after a night asleep");
    }
}
