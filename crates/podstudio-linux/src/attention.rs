//! How closely to listen for the headphones' broadcasts. Asking around all the time finds
//! out at once, but wears the battery and gets in the way of Wi-Fi and other Bluetooth
//! devices. So the adapter listens by itself, and only when the user's own headphones show
//! up does PodStudio pay full attention for a while.

use podstudio_core::BleProximityEvent;

/// After something happens (the case opens, an earbud goes in) more tends to follow.
const CLOSELY_SECS: f64 = 12.0;
/// Without a word for this long, they're gone: broadcasts stop when the case closes.
const GONE_SECS: f64 = 30.0;
/// In turns: seconds listening out of every so many.
const TURN: (u64, u64) = (6, 9);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    /// Nothing to hear.
    Off,
    /// Only what the adapter picks up by itself.
    Idle,
    /// Ask around too.
    Closely,
}

#[derive(Debug, Default)]
pub struct Attention {
    heard: Option<f64>,
    moved: Option<f64>,
    /// Lid, ears, in use, charging: what a person changes.
    last: Option<[bool; 7]>,
    in_use: bool,
}

impl Attention {
    /// The user's own headphones said something. True if it calls for listening closely.
    pub fn heard(&mut self, ev: &BleProximityEvent, now: f64) -> bool {
        let state = [
            ev.lid_open,
            ev.left_in_ear,
            ev.right_in_ear,
            ev.in_use,
            ev.left.charging,
            ev.right.charging,
            ev.case_bat.charging,
        ];
        let back = !self.heard.is_some_and(|t| now - t < GONE_SECS);
        let moved = back || self.last != Some(state);
        self.heard = Some(now);
        self.last = Some(state);
        self.in_use = ev.in_use;
        if moved {
            self.moved = Some(now);
        }
        moved
    }

    /// `alone`: whether the adapter can listen by itself. If not, asking around in turns is
    /// the only way to hear anything.
    pub fn listen(&self, alone: bool, now: f64) -> Listen {
        let within = |t: Option<f64>, secs| t.is_some_and(|t| now - t < secs);
        if within(self.moved, CLOSELY_SECS) {
            return Listen::Closely;
        }
        // Near and free: they may be put on any moment. In use by a phone, there's no hurry.
        let near = within(self.heard, GONE_SECS) && !self.in_use;
        let (on, every) = TURN;
        if (near || !alone) && now as u64 % every < on {
            Listen::Closely
        } else {
            Listen::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(lid_open: bool, worn: bool, in_use: bool) -> BleProximityEvent {
        BleProximityEvent {
            lid_open,
            left_in_ear: worn,
            in_use,
            ..Default::default()
        }
    }

    /// Seconds spent listening closely out of 90, from `now` on.
    fn busy(a: &Attention, alone: bool, now: f64) -> usize {
        (0..90).filter(|s| a.listen(alone, now + *s as f64) == Listen::Closely).count()
    }

    #[test]
    fn sleeps_until_they_show_up() {
        let mut a = Attention::default();
        assert_eq!(busy(&a, true, 0.0), 0);
        assert!(a.heard(&event(true, false, false), 100.0));
        assert_eq!(a.listen(true, 100.0), Listen::Closely);
        // The case closes and nothing else is heard.
        assert_eq!(busy(&a, true, 100.0 + GONE_SECS), 0);
    }

    #[test]
    fn pays_attention_again_when_something_changes() {
        let mut a = Attention::default();
        a.heard(&event(true, false, false), 0.0);
        for t in 1..=20 {
            assert!(!a.heard(&event(true, false, false), t as f64), "nothing new");
        }
        assert!(a.heard(&event(true, true, false), 21.0));
        assert!((21..33).all(|t| a.listen(true, t as f64) == Listen::Closely));
    }

    #[test]
    fn takes_turns_while_they_are_near_and_free() {
        let mut a = Attention::default();
        let mut closely = 0;
        for t in 0..900 {
            a.heard(&event(false, false, false), t as f64);
            closely += usize::from(t >= 90 && a.listen(true, t as f64) == Listen::Closely);
        }
        assert_eq!(closely, 810 * 6 / 9);
    }

    #[test]
    fn leaves_them_alone_while_a_phone_uses_them() {
        let mut a = Attention::default();
        for t in 0..60 {
            a.heard(&event(false, true, true), t as f64);
        }
        assert_eq!(busy(&a, true, 60.0), 0);
    }

    #[test]
    fn takes_turns_if_the_adapter_cannot_listen_by_itself() {
        assert_eq!(busy(&Attention::default(), false, 0.0), 60);
    }
}
