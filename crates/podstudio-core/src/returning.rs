//! When headphones that aren't here should be: they were just put on, or their owner is back
//! at the computer with them already on.
//!
//! Their broadcasts say whether they're worn, and are heard from further away than it's worth
//! connecting. So what counts isn't the moment they go on, but whether they're awaited: from
//! when they come off or go out of reach, until they connect.

use std::collections::HashMap;

/// Tries before giving up until something changes, and seconds after the first one. Each
/// wait is twice as long as the one before.
const TRIES: u32 = 5;
const FIRST_WAIT: f64 = 20.0;
/// Without a word for this long, they went away: hearing them again is a new chance.
const AWAY_SECS: f64 = 60.0;
/// Connected for less than this, it didn't work out: it counts as one more try.
const SETTLED_SECS: f64 = 60.0;
/// What another device needs to finish taking them. Until then their broadcasts may still say
/// that nobody uses them.
const TAKING_SECS: f64 = 10.0;

/// Why headphones disconnected, as far as BlueZ can tell. Before 5.82 it says nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// Out of reach, or this computer went to sleep.
    Lost,
    /// Someone disconnected them on this computer.
    Dismissed,
    /// They left on their own: back in the case, or another device took them.
    Gone,
}

impl Left {
    /// From the `Disconnected` signal, such as `org.bluez.Reason.Timeout`.
    pub fn from_reason(reason: &str) -> Self {
        match reason.rsplit('.').next().unwrap_or("") {
            "Timeout" | "Suspend" => Self::Lost,
            "Local" => Self::Dismissed,
            _ => Self::Gone,
        }
    }
}

#[derive(Debug)]
struct Seen {
    worn: Option<bool>,
    awaited: bool,
    tries: u32,
    tried: f64,
    heard: f64,
    /// Since when they're connected here.
    since: Option<f64>,
    /// When they left with nobody here sending them away, until it's known who has them.
    gone: Option<f64>,
    /// A device that doesn't take turns took them, such as a computer with Windows. Joining
    /// it would only take them back.
    rival: bool,
}

impl Default for Seen {
    /// Nothing known about them: PodStudio just started. If they're on, they're wanted.
    fn default() -> Self {
        Self {
            worn: None,
            awaited: true,
            tries: 0,
            tried: f64::MIN,
            heard: f64::MIN,
            since: None,
            gone: None,
            rival: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct Returning(HashMap<String, Seen>);

impl Returning {
    fn of(&mut self, mac: &str) -> &mut Seen {
        self.0.entry(mac.to_string()).or_default()
    }

    /// They broadcast something. True if it's time to connect, when nothing else advises
    /// against it.
    pub fn heard(&mut self, mac: &str, worn: bool, in_use: bool, now: f64) -> bool {
        let seen = self.of(mac);
        if let Some(at) = seen.gone {
            // In the case, or long enough ago that whoever has them now didn't take them.
            if !worn || !(0.0..AWAY_SECS).contains(&(now - at)) {
                seen.gone = None;
            } else if in_use {
                seen.rival = true;
                seen.gone = None;
            }
        }
        if !worn {
            seen.awaited = true;
        }
        if !worn || now - seen.heard > AWAY_SECS {
            seen.tries = 0;
        }
        seen.worn = Some(worn);
        seen.heard = now;
        let wait = match seen.tries {
            0 => FIRST_WAIT,
            n => FIRST_WAIT * f64::from(1 << (n - 1)),
        };
        // The clock may go back.
        let waited = now < seen.tried || now - seen.tried > wait;
        let settled = seen.gone.is_none_or(|at| now - at > TAKING_SECS);
        worn && seen.awaited && seen.tries < TRIES && waited && settled
    }

    /// Connecting now.
    pub fn tried(&mut self, mac: &str, now: f64) {
        let seen = self.of(mac);
        seen.tries += 1;
        seen.tried = now;
    }

    /// They're connected. It may be said many times.
    pub fn arrived(&mut self, mac: &str, now: f64) {
        let seen = self.of(mac);
        seen.awaited = false;
        seen.gone = None;
        seen.since.get_or_insert(now);
    }

    /// They disconnected. If they aren't expected back, they have to come off first.
    pub fn left(&mut self, mac: &str, expected: bool, now: f64) {
        let seen = self.of(mac);
        seen.worn = None;
        seen.awaited = expected;
        // The clock may go back.
        if seen.since.take().is_some_and(|since| !(0.0..SETTLED_SECS).contains(&(now - since))) {
            seen.tries = 0;
        }
    }

    /// They left on their own, and nothing here was taking turns with them: whoever has them
    /// next took them.
    pub fn vanished(&mut self, mac: &str, now: f64) {
        self.of(mac).gone = Some(now);
    }

    /// Why they left is known now, and nobody took them.
    pub fn explained(&mut self, mac: &str) {
        self.of(mac).gone = None;
    }

    /// Another device takes turns with this one, as an iPhone does.
    pub fn shared(&mut self, mac: &str) {
        self.of(mac).rival = false;
    }

    /// Whether who uses them now would lose them if this computer joined.
    pub fn has_rival(&self, mac: &str) -> bool {
        self.0.get(mac).is_some_and(|s| s.rival)
    }

    pub fn is_here(&self, mac: &str) -> bool {
        self.0.get(mac).is_some_and(|s| s.since.is_some())
    }

    pub fn is_worn(&self, mac: &str) -> bool {
        self.0.get(mac).is_some_and(|s| s.worn == Some(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "AA:BB:CC:DD:EE:03";

    /// Connected, and then not.
    fn after(expected: bool) -> Returning {
        let mut r = Returning::default();
        r.arrived(MAC, -1000.0);
        r.left(MAC, expected, -100.0);
        r
    }

    #[test]
    fn coming_back_with_them_on_counts_until_it_works() {
        let mut r = after(true);
        // From the door, where it's too far to try.
        assert!(r.heard(MAC, true, false, 0.0));
        assert!(r.heard(MAC, true, false, 3.0));
        r.tried(MAC, 3.0);
        r.arrived(MAC, 4.0);
        assert!(!r.heard(MAC, true, false, 100.0));
    }

    #[test]
    fn sent_away_they_have_to_come_off_first() {
        let mut r = after(false);
        assert!(!r.heard(MAC, true, false, 0.0));
        assert!(!r.heard(MAC, true, false, 500.0), "not even after a while");
        assert!(!r.heard(MAC, false, false, 501.0));
        assert!(r.heard(MAC, true, false, 502.0));
    }

    #[test]
    fn tries_again_less_and_less() {
        let mut r = after(true);
        let mut tries = Vec::new();
        for s in 0..2000 {
            if r.heard(MAC, true, false, f64::from(s)) {
                r.tried(MAC, f64::from(s));
                tries.push(s);
            }
        }
        assert_eq!(tries, [0, 21, 62, 143, 304]);
        assert!(r.heard(MAC, true, false, 2100.0), "they went away and came back");
        r.tried(MAC, 2100.0);
        assert!(!r.heard(MAC, false, false, 2101.0));
        assert!(!r.heard(MAC, true, false, 2102.0), "too soon, whatever happens");
        assert!(r.heard(MAC, true, false, 2121.0));
    }

    #[test]
    fn already_on_when_podstudio_starts() {
        assert!(Returning::default().heard(MAC, true, false, 0.0));
    }

    /// Connected here with a try, and taken by another device `stay` seconds later.
    fn taken(r: &mut Returning, at: f64, stay: f64) {
        r.tried(MAC, at);
        r.arrived(MAC, at);
        r.vanished(MAC, at + stay);
        r.left(MAC, true, at + stay);
    }

    #[test]
    fn another_computer_keeps_what_it_took() {
        let mut r = Returning::default();
        taken(&mut r, 0.0, 300.0);
        assert!(!r.heard(MAC, true, false, 301.0), "it's still taking them");
        assert!(!r.has_rival(MAC));
        r.heard(MAC, true, true, 302.0);
        assert!(r.has_rival(MAC));
        r.heard(MAC, false, true, 400.0);
        assert!(r.has_rival(MAC), "taking them off doesn't change whose they are");
        r.shared(MAC);
        assert!(!r.has_rival(MAC), "now it's an iPhone");
    }

    #[test]
    fn leaving_isnt_always_someone_elses_doing() {
        let mut r = Returning::default();
        taken(&mut r, 0.0, 300.0);
        r.heard(MAC, false, false, 302.0);
        r.heard(MAC, true, true, 310.0);
        assert!(!r.has_rival(MAC), "back from the case, with the phone");

        taken(&mut r, 1000.0, 300.0);
        r.explained(MAC);
        r.heard(MAC, true, true, 1302.0);
        assert!(!r.has_rival(MAC), "out of reach");

        taken(&mut r, 2000.0, 300.0);
        r.heard(MAC, true, true, 2400.0);
        assert!(!r.has_rival(MAC), "much later");

        taken(&mut r, 3000.0, 300.0);
        assert!(!r.heard(MAC, true, false, 3305.0));
        assert!(r.heard(MAC, true, false, 3311.0), "nobody has them");
    }

    #[test]
    fn short_stays_dont_start_it_all_over() {
        let mut r = Returning::default();
        let mut joined = Vec::new();
        for s in 0..2000 {
            let now = f64::from(s);
            if r.heard(MAC, true, false, now) {
                joined.push(s);
                taken(&mut r, now, 5.0);
            }
        }
        assert_eq!(joined.len(), TRIES as usize, "{joined:?}");
    }

    #[test]
    fn a_clock_set_back_doesnt_stop_it() {
        let mut r = after(true);
        r.tried(MAC, 1000.0);
        assert!(r.heard(MAC, true, false, 10.0));
    }

    #[test]
    fn understands_why_they_left() {
        assert_eq!(Left::from_reason("org.bluez.Reason.Timeout"), Left::Lost);
        assert_eq!(Left::from_reason("org.bluez.Reason.Suspend"), Left::Lost);
        assert_eq!(Left::from_reason("org.bluez.Reason.Local"), Left::Dismissed);
        assert_eq!(Left::from_reason("org.bluez.Reason.Remote"), Left::Gone);
        assert_eq!(Left::from_reason(""), Left::Gone);
    }
}
