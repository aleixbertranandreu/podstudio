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
}

impl Default for Seen {
    /// Nothing known about them: PodStudio just started. If they're on, they're wanted.
    fn default() -> Self {
        Self { worn: None, awaited: true, tries: 0, tried: f64::MIN, heard: f64::MIN }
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
    pub fn heard(&mut self, mac: &str, worn: bool, now: f64) -> bool {
        let seen = self.of(mac);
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
        worn && seen.awaited && seen.tries < TRIES && waited
    }

    /// Connecting now.
    pub fn tried(&mut self, mac: &str, now: f64) {
        let seen = self.of(mac);
        seen.tries += 1;
        seen.tried = now;
    }

    pub fn arrived(&mut self, mac: &str) {
        let seen = self.of(mac);
        seen.awaited = false;
        seen.tries = 0;
    }

    /// They disconnected. If they aren't expected back, they have to come off first.
    pub fn left(&mut self, mac: &str, expected: bool) {
        let seen = self.of(mac);
        seen.worn = None;
        seen.awaited = expected;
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
        r.arrived(MAC);
        r.left(MAC, expected);
        r
    }

    #[test]
    fn coming_back_with_them_on_counts_until_it_works() {
        let mut r = after(true);
        // From the door, where it's too far to try.
        assert!(r.heard(MAC, true, 0.0));
        assert!(r.heard(MAC, true, 3.0));
        r.tried(MAC, 3.0);
        r.arrived(MAC);
        assert!(!r.heard(MAC, true, 100.0));
    }

    #[test]
    fn sent_away_they_have_to_come_off_first() {
        let mut r = after(false);
        assert!(!r.heard(MAC, true, 0.0));
        assert!(!r.heard(MAC, true, 500.0), "not even after a while");
        assert!(!r.heard(MAC, false, 501.0));
        assert!(r.heard(MAC, true, 502.0));
    }

    #[test]
    fn tries_again_less_and_less() {
        let mut r = after(true);
        let mut tries = Vec::new();
        for s in 0..2000 {
            if r.heard(MAC, true, f64::from(s)) {
                r.tried(MAC, f64::from(s));
                tries.push(s);
            }
        }
        assert_eq!(tries, [0, 21, 62, 143, 304]);
        assert!(r.heard(MAC, true, 2100.0), "they went away and came back");
        r.tried(MAC, 2100.0);
        assert!(!r.heard(MAC, false, 2101.0));
        assert!(!r.heard(MAC, true, 2102.0), "too soon, whatever happens");
        assert!(r.heard(MAC, true, 2121.0));
    }

    #[test]
    fn already_on_when_podstudio_starts() {
        assert!(Returning::default().heard(MAC, true, 0.0));
    }

    #[test]
    fn a_clock_set_back_doesnt_stop_it() {
        let mut r = after(true);
        r.tried(MAC, 1000.0);
        assert!(r.heard(MAC, true, 10.0));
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
