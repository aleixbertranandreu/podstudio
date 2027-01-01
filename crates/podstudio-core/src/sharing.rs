//! Sharing the headphones with another device, such as an iPhone.
//!
//! They stay connected to two devices, and one at a time owns them. The devices agree on who:
//! each tells the others what it's doing, and whoever starts playing takes them if that's at
//! least as important as what the owner does. Headphones only take part in this with devices
//! that say they're made by Apple. Facts about the messages come from LibrePods and
//! airpods-linux; see docs/protocol.md.

use crate::aap::{build_control_packet, AAP_HEADER, OP_CONTROL};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const OP_SOURCE: u16 = 0x0E;
const OP_TO_DEVICE: u16 = 0x10;
const OP_FROM_DEVICE: u16 = 0x11;
const OP_DEVICES: u16 = 0x2E;
const CMD_OWNS: u8 = 0x06;
/// In the list of devices, on the one that has them.
const HAS_THEM: u8 = 0x02;

/// A Bluetooth address, as it's written.
pub type Address = [u8; 6];

fn reversed(bytes: &[u8]) -> Option<Address> {
    let mut address: Address = bytes.try_into().ok()?;
    address.reverse();
    Some(address)
}

/// What a device does with sound, by importance. The numbers are Apple's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Activity(pub u16);

impl Activity {
    pub const IDLE: Self = Self(100);
    pub const MEDIA: Self = Self(301);
    pub const CALL: Self = Self(501);
}

/// What the app shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharing {
    /// How many other devices they're connected to.
    pub others: u8,
    /// Another device is playing on them, or in a call.
    pub busy: bool,
    pub call: bool,
    /// Another device has them, even if it's quiet: it was the last one used with them.
    #[serde(default)]
    pub elsewhere: bool,
    /// One of them takes turns with this one. Only those that the headphones take for Apple's
    /// do: a computer with Windows never says a word.
    #[serde(default)]
    pub in_turns: bool,
    /// Counts the times another device took them.
    pub lost: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Message {
    Owner(bool),
    Source(Address, u8),
    /// Each one, and whether it's the one that has them.
    Devices(Vec<(Address, bool)>),
    Doing(Address, Activity),
    /// Another device asks for them.
    Wanted,
}

fn parse(pkt: &[u8]) -> Option<Message> {
    if pkt.get(..4)? != AAP_HEADER {
        return None;
    }
    let op = u16::from_le_bytes(pkt.get(4..6)?.try_into().ok()?);
    let body = &pkt[6..];
    match op {
        OP_CONTROL if *body.first()? == CMD_OWNS => Some(Message::Owner(*body.get(1)? == 1)),
        OP_SOURCE => Some(Message::Source(reversed(body.get(..6)?)?, *body.get(6)?)),
        OP_DEVICES => {
            let list = body.get(3..3 + usize::from(*body.get(2)?) * 8)?;
            let device = |d: &[u8]| Some((d[..6].try_into().ok()?, d[7] & HAS_THEM != 0));
            Some(Message::Devices(list.chunks(8).filter_map(device).collect()))
        }
        OP_FROM_DEVICE => {
            let from = reversed(body.get(..6)?)?;
            let note = body.get(9..)?;
            if find(note, b"SetOwnershipToFalse").is_some() {
                return Some(Message::Wanted);
            }
            const KEY: &[u8] = b"otherDeviceAudioCategory";
            let value = &note[find(note, KEY)? + KEY.len()..];
            let doing = match *value.first()? {
                small @ 0x08..=0x2F => u16::from(small - 0x08),
                0x30 => u16::from(*value.get(1)?),
                0x31 => u16::from_le_bytes(value.get(1..3)?.try_into().ok()?),
                _ => return None,
            };
            Some(Message::Doing(from, Activity(doing)))
        }
        _ => None,
    }
}

fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|w| w == what)
}

/// A note for another device, in Apple's OPACK: a dictionary of up to 14 entries.
struct Note(Vec<u8>);

impl Note {
    fn new() -> Self {
        Self(vec![0xE0])
    }

    fn put(mut self, key: &str, value: &[u8]) -> Self {
        self.0[0] += 1;
        self.0.extend(text(key));
        self.0.extend(value);
        self
    }

    fn to(self, target: Address) -> Vec<u8> {
        let mut pkt = AAP_HEADER.to_vec();
        pkt.extend(OP_TO_DEVICE.to_le_bytes());
        pkt.extend(target.iter().rev());
        pkt.extend((self.0.len() as u16 + 1).to_le_bytes());
        pkt.push(1);
        pkt.extend(self.0);
        pkt
    }
}

/// Up to 32 bytes: all the texts here are shorter.
fn text(s: &str) -> Vec<u8> {
    debug_assert!(s.len() <= 32);
    let mut out = vec![0x40 + s.len() as u8];
    out.extend(s.as_bytes());
    out
}

fn number(n: u16) -> Vec<u8> {
    match n {
        0..=39 => vec![0x08 + n as u8],
        40..=255 => vec![0x30, n as u8],
        _ => {
            let [low, high] = n.to_le_bytes();
            vec![0x31, low, high]
        }
    }
}

fn written(address: Address) -> String {
    address.map(|b| format!("{b:02X}")).join(":")
}

/// The kind of device, for what an iPhone writes when they move: "Moved to Mac".
const KIND: &str = "Mac";

fn doing(own: Address, target: Address, activity: Activity) -> Vec<u8> {
    let playing = if activity >= Activity::MEDIA { "YES" } else { "NO" };
    Note::new()
        .put("playingApp", &text("NA"))
        .put("hostStreamingState", &text(playing))
        .put("btAddress", &text(&written(own)))
        .put("btName", &text(KIND))
        .put("otherDeviceAudioCategory", &number(activity.0))
        .to(target)
}

fn hello(own: Address, target: Address) -> Vec<u8> {
    const YES: u8 = 1;
    Note::new()
        .put("idleTime", &number(0))
        .put("newTipi", &[YES])
        .put("btAddress", &text(&written(own)))
        .put("btName", &text(KIND))
        .put("nearbyAudioScore", &number(6))
        .to(target)
}

/// Takes turns with the other devices, over one connection.
#[derive(Debug, Default)]
pub struct Turns {
    own: Address,
    here: Activity,
    owner: bool,
    others: Vec<Address>,
    source: Option<(Address, u8)>,
    /// What the others said they're doing.
    said: HashMap<Address, Activity>,
    /// Something started here: take them as soon as the headphones say who has them.
    wants: bool,
    view: Sharing,
}

impl Turns {
    pub fn new(own: Address, here: Activity) -> Self {
        Self { own, here, wants: here >= Activity::MEDIA, ..Default::default() }
    }

    pub fn view(&self) -> &Sharing {
        &self.view
    }

    /// This computer started or stopped playing. Returns what to send.
    pub fn set_here(&mut self, here: Activity) -> Vec<Vec<u8>> {
        let before = std::mem::replace(&mut self.here, here);
        if here == before {
            return Vec::new();
        }
        let mut out: Vec<_> = self.others.iter().map(|o| doing(self.own, *o, here)).collect();
        // Only starting something takes them: going back from a call to music doesn't.
        self.wants = here > before && here >= Activity::MEDIA;
        out.extend(self.take());
        out
    }

    fn take(&mut self) -> Option<Vec<u8>> {
        let (from, kind) = self.source.filter(|_| self.wants)?;
        self.wants = false;
        if self.owner || self.others.is_empty() {
            return None;
        }
        let there = match kind {
            _ if from == self.own => Activity::IDLE,
            0 => Activity::IDLE,
            1 => Activity::CALL,
            _ => self.said.get(&from).copied().unwrap_or(Activity::MEDIA),
        };
        // Nothing interrupts a call.
        (there < Activity::CALL && self.here >= there)
            .then(|| build_control_packet(CMD_OWNS, 1).to_vec())
    }

    /// Something here needs them without playing, as measuring does. Never interrupts anyone.
    pub fn claim(&self) -> Option<Vec<u8>> {
        (!self.owner && !self.view.busy && !self.others.is_empty())
            .then(|| build_control_packet(CMD_OWNS, 1).to_vec())
    }

    /// Takes any packet. Returns what to send.
    pub fn packet(&mut self, pkt: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let message = parse(pkt);
        self.view.in_turns |= matches!(message, Some(Message::Doing(..) | Message::Wanted));
        match message {
            Some(Message::Owner(yes)) => {
                self.now_owned(yes);
                self.view.elsewhere = !yes && !self.others.is_empty();
            }
            Some(Message::Source(from, kind)) => {
                self.source = Some((from, kind));
                out.extend(self.take());
            }
            Some(Message::Devices(list)) => {
                // They only say it with a message of its own when it changes, which leaves out
                // whoever has them from the moment it connects.
                if list.iter().any(|(_, has_them)| *has_them) {
                    self.now_owned(list.contains(&(self.own, true)));
                }
                self.view.elsewhere = list.iter().any(|(d, has_them)| *has_them && *d != self.own);
                let others: Vec<_> =
                    list.into_iter().map(|(d, _)| d).filter(|d| *d != self.own).collect();
                for new in others.iter().filter(|d| !self.others.contains(d)) {
                    out.push(doing(self.own, *new, self.here));
                    out.push(hello(self.own, *new));
                }
                self.said.retain(|d, _| others.contains(d));
                self.others = others;
            }
            Some(Message::Doing(from, activity)) => {
                self.said.insert(from, activity);
            }
            Some(Message::Wanted) if self.here < Activity::CALL => {
                out.push(build_control_packet(CMD_OWNS, 0).to_vec());
                self.now_owned(false);
            }
            Some(Message::Wanted) | None => return out,
        }
        let there = self.source.filter(|(from, kind)| *from != self.own && *kind != 0);
        self.view.others = self.others.len() as u8;
        self.view.busy = there.is_some();
        self.view.call = there.is_some_and(|(_, kind)| kind == 1);
        out
    }

    fn now_owned(&mut self, yes: bool) {
        if self.owner && !yes {
            self.wants = false;
            if self.here >= Activity::MEDIA {
                self.view.lost = self.view.lost.wrapping_add(1);
            }
        }
        self.owner = yes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PC: Address = [0xAA, 0, 0, 0, 0, 1];
    const PHONE: Address = [0xBB, 0, 0, 0, 0, 2];

    fn packet(op: u16, body: &[u8]) -> Vec<u8> {
        let mut pkt = AAP_HEADER.to_vec();
        pkt.extend(op.to_le_bytes());
        pkt.extend(body);
        pkt
    }

    fn source(from: Address, kind: u8) -> Vec<u8> {
        let mut body: Vec<u8> = from.iter().rev().copied().collect();
        body.push(kind);
        packet(OP_SOURCE, &body)
    }

    fn devices(list: &[Address]) -> Vec<u8> {
        let mut body = vec![1, 0, list.len() as u8];
        for d in list {
            body.extend(d);
            body.extend([2, 1]);
        }
        packet(OP_DEVICES, &body)
    }

    /// The same note as it arrives from another device.
    fn from_phone(mut pkt: Vec<u8>) -> Vec<u8> {
        pkt[4] = OP_FROM_DEVICE as u8;
        pkt[6..12].copy_from_slice(&[2, 0, 0, 0, 0, 0xBB]);
        pkt
    }

    fn wanted() -> Vec<u8> {
        from_phone(Note::new().put("audioRoutingSetOwnershipToFalse", &[1]).to(PC))
    }

    fn owner(yes: bool) -> Vec<u8> {
        build_control_packet(CMD_OWNS, yes.into()).to_vec()
    }

    /// Next to a phone that's playing.
    fn shared() -> Turns {
        let mut t = Turns::new(PC, Activity::IDLE);
        assert_eq!(t.packet(&devices(&[PC, PHONE])).len(), 2, "says hello");
        assert!(t.packet(&devices(&[PHONE, PC])).is_empty(), "once");
        assert!(t.packet(&source(PHONE, 2)).is_empty());
        t
    }

    #[test]
    fn notes_are_written_as_apple_does() {
        let hex = |p: Vec<u8>| p.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let pkt = Note::new().put("btName", &text("Mac")).put("a", &number(301)).put("b", &number(6)).to(PHONE);
        assert_eq!(
            hex(pkt),
            "04000400100002000000 00bb 1500 01 e3 466274 4e616d65 434d6163 4161 312d01 4162 0e"
                .replace(' ', "")
        );
    }

    #[test]
    fn starting_something_takes_them_from_music() {
        let mut t = shared();
        assert!(t.view().busy && !t.view().call);
        assert_eq!(t.view().others, 1);
        let out = t.set_here(Activity::MEDIA);
        assert_eq!(out, [doing(PC, PHONE, Activity::MEDIA), owner(true)]);
        t.packet(&owner(true));
        t.packet(&source(PC, 2));
        assert!(!t.view().busy);
        assert_eq!(t.set_here(Activity::IDLE).len(), 1, "pausing doesn't give them back");
        assert_eq!(t.set_here(Activity::MEDIA).len(), 1, "still ours");
    }

    #[test]
    fn claims_them_only_if_nobody_plays() {
        assert_eq!(Turns::new(PC, Activity::IDLE).claim(), None, "nobody to agree with");
        let mut t = shared();
        assert_eq!(t.claim(), None);
        t.packet(&source(PHONE, 0));
        assert_eq!(t.claim(), Some(owner(true)));
        t.packet(&owner(true));
        assert_eq!(t.claim(), None, "already ours");
    }

    #[test]
    fn never_takes_them_from_a_call() {
        let mut t = shared();
        t.packet(&source(PHONE, 1));
        assert!(t.view().call);
        assert!(!t.set_here(Activity::MEDIA).contains(&owner(true)));
        let mut t = shared();
        t.packet(&from_phone(doing(PHONE, PC, Activity::CALL)));
        assert!(!t.set_here(Activity::MEDIA).contains(&owner(true)));
    }

    #[test]
    fn hands_them_over_when_the_phone_plays() {
        let mut t = shared();
        t.set_here(Activity::MEDIA);
        t.packet(&owner(true));
        assert_eq!(t.packet(&wanted()), [owner(false)]);
        assert_eq!(t.view().lost, 1);
        t.packet(&owner(false));
        assert_eq!(t.view().lost, 1, "counted once");
        // The player stops, and the user starts it again.
        t.set_here(Activity::IDLE);
        t.packet(&source(PHONE, 2));
        assert!(t.set_here(Activity::MEDIA).contains(&owner(true)));
    }

    /// The list as it was after waking up a computer with an iPhone around.
    fn devices_with(owner: Address) -> Vec<u8> {
        let mut body = vec![1, 0, 2];
        for (d, base) in [(PC, 0x00), (PHONE, 0x14)] {
            body.extend(d);
            body.extend([2, if d == owner { base | 2 } else { base }]);
        }
        packet(OP_DEVICES, &body)
    }

    #[test]
    fn has_them_from_the_start_if_it_came_first() {
        let mut t = Turns::new(PC, Activity::IDLE);
        t.packet(&devices_with(PC));
        t.packet(&source(PC, 2));
        assert_eq!(t.set_here(Activity::MEDIA), [doing(PC, PHONE, Activity::MEDIA)], "no need to ask");
        t.packet(&devices_with(PHONE));
        assert_eq!(t.view().lost, 1, "the phone took them");
        assert!(t.view().elsewhere && !t.view().busy, "it has them, but plays nothing");
        t.packet(&devices_with(PC));
        assert!(!t.view().elsewhere);
        t.packet(&devices_with(PHONE));
        t.packet(&owner(false));
        assert_eq!(t.view().lost, 2, "counted once each time");
    }

    #[test]
    fn only_those_that_speak_take_turns() {
        let mut t = Turns::new(PC, Activity::IDLE);
        t.packet(&devices(&[PC, PHONE]));
        assert!(!t.view().in_turns, "it may be any computer");
        t.packet(&from_phone(doing(PHONE, PC, Activity::IDLE)));
        assert!(t.view().in_turns);
        t.packet(&devices(&[PC]));
        assert!(t.view().in_turns, "it did while it was here");
    }

    #[test]
    fn keeps_them_during_a_call_here() {
        let mut t = shared();
        t.set_here(Activity::CALL);
        t.packet(&owner(true));
        assert!(t.packet(&wanted()).is_empty());
        assert_eq!(t.view().lost, 0);
    }

    #[test]
    fn joining_while_playing_waits_for_who_has_them() {
        let mut t = Turns::new(PC, Activity::MEDIA);
        assert_eq!(t.packet(&devices(&[PC, PHONE])).len(), 2);
        assert_eq!(t.packet(&source(PHONE, 0)), [owner(true)]);
        assert!(t.packet(&source(PHONE, 0)).is_empty(), "asks once");
    }

    #[test]
    fn alone_there_is_nothing_to_agree() {
        let mut t = Turns::new(PC, Activity::IDLE);
        assert!(t.packet(&devices(&[PC])).is_empty());
        t.packet(&source(PC, 0));
        assert!(t.set_here(Activity::MEDIA).is_empty());
        assert_eq!(*t.view(), Sharing::default());
    }

    #[test]
    fn damaged_packets_are_ignored() {
        for whole in [source(PHONE, 2), devices(&[PC, PHONE]), wanted(), from_phone(doing(PHONE, PC, Activity::MEDIA))] {
            for n in 0..whole.len() {
                parse(&whole[..n]);
            }
        }
        assert_eq!(parse(&packet(OP_DEVICES, &[0, 0, 200, 1, 2])), None);
        assert_eq!(parse(&from_phone(doing(PHONE, PC, Activity::MEDIA))), Some(Message::Doing(PHONE, Activity::MEDIA)));
    }
}
