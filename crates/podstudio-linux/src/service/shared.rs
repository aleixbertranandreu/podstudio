//! What the service knows, and what it makes of it.

use super::*;

/// Weakest signal (dBm) to connect when they're put on. The head gets in the way, so it's
/// lower than for a case on the desk, but still about the same room.
pub(super) const WEAR_MIN_RSSI: i16 = -80;

pub(super) struct SharedState {
    pub(super) cfg: AppConfig,
    pub(super) devices: Vec<BTDevice>,
    pub(super) active_mac: String,
    pub(super) audio: AudioStatus,
    pub(super) aap_state: AAPState,
    pub(super) ble_proximity: Option<BleProximityEvent>,
    pub(super) lid_detector: OpenLidDetector,
    pub(super) prev_in_ear_count: Option<u8>,
    pub(super) paused_players: Vec<String>,
    /// Paused because an app is using the microphone, and how many were in the ears then.
    pub(super) mic_paused: Vec<String>,
    pub(super) in_ear_on_mic: u8,
    pub(super) prev_connected: bool,
    /// When the headphones in use connected.
    pub(super) connected_at: f64,
    pub(super) warned_low_bat: bool,
    pub(super) warned_low_case: bool,
    /// Last battery seen per device: left, right, case. The case is remembered between runs.
    pub(super) last_battery: HashMap<String, [Reading; 3]>,
    /// The headphones' own keys, to know which broadcasts are theirs and read exact levels.
    pub(super) keys: Keyring,
    /// Whether broadcasts can be heard, and if not, whether that can be fixed from here.
    pub(super) low_energy: bool,
    pub(super) can_enable_low_energy: bool,
    pub(super) returning: Returning,
    /// Why each device disconnected, until it's dealt with.
    pub(super) left: HashMap<String, Left>,
    /// The headphones that were here when the computer went to sleep, and until when a
    /// disconnection is due to that.
    pub(super) slept_with: Option<String>,
    pub(super) sleep_until: f64,
    pub(super) attention: Attention,
    /// This computer says it's made by Apple, so the headphones can be shared.
    pub(super) apple: bool,
    pub(super) can_change_settings: bool,
    /// Disconnected from the app: they stay away until they're wanted here.
    pub(super) sent_away: bool,
    /// Since they connected, another device took turns with this one.
    pub(super) in_turns: bool,
    /// The last broadcast that was surely theirs, with their paired address.
    pub(super) last_genuine: Option<BleProximityEvent>,
    /// Something plays on this computer, wherever it sounds.
    pub(super) playing: bool,
    /// The last players that sounded on them, and when they did.
    pub(super) sounded: (Vec<String>, f64),
    /// What went quiet because they went out of reach, and when.
    pub(super) interrupted: Option<(Vec<String>, f64)>,
    /// Last stereo profile per card, to return to after using the microphone.
    pub(super) last_a2dp: HashMap<String, String>,
    /// The computer microphone in use before switching to the headphones'.
    pub(super) last_mic: Option<String>,
    /// Microphone being switched to. The audio reported stays as it was until it's done,
    /// so nothing flickers through the steps in between.
    pub(super) pending_mic: Option<bool>,
    /// Same, for the stereo codec.
    pub(super) pending_codec: Option<String>,
    /// The user connected from the app: they're looking at it, no pop-up needed.
    pub(super) popup_quiet_until: f64,
    /// The headphones just connected by themselves, so the case was opened: show the
    /// pop-up as soon as they report their battery, until this time.
    pub(super) popup_due_until: f64,
    pub(super) seen_disconnected: bool,
}

/// The system takes about this long to pause what sounded on headphones that disappear.
pub(super) const SETTLES: f64 = 4.0;

/// Coming back later than this, the music is no longer what the user was at.
pub(super) const BRIEF_ABSENCE: f64 = 300.0;

/// A connection that lasts this long is no longer at the edge of their reach.
pub(super) const HOLDS: f64 = 30.0;

impl SharedState {
    /// Keeps the case level for next time. Writes to disk only when it moves, or now and
    /// then to keep its time.
    pub(super) fn remember_case(&mut self, mac: &str, level: u8) {
        let now = now_ts();
        let known = self.cfg.case_battery_cache.get(mac);
        if known.is_some_and(|c| c.level == level && now - c.ts < 600.0) {
            return;
        }
        let cached = CachedBattery { level, ts: now };
        self.cfg.case_battery_cache.insert(mac.to_string(), cached);
        config::save_config(&self.cfg);
    }

    /// Takes new levels (left, right, case) of one device. True if there's something to show.
    pub(super) fn take_battery(&mut self, mac: &str, new: [&BatteryInfo; 3], exact: [bool; 3]) -> bool {
        let now = now_ts();
        let known = self.last_battery.entry(mac.to_string()).or_default();
        let mut changed = false;
        for ((reading, new), exact) in known.iter_mut().zip(new).zip(exact) {
            changed |= reading.take(new, exact, now);
        }
        let case = known[2].info.level.filter(|_| new[2].available);
        if let Some(level) = case {
            self.remember_case(mac, level);
        }
        changed
    }

    /// The case level to warn about, once each time it runs low.
    pub(super) fn low_case(&mut self, case: &BatteryInfo) -> Option<u8> {
        let level = case.level.filter(|_| case.available)?;
        let threshold = self.cfg.low_battery_warn;
        if case.charging || level > threshold.saturating_add(5) {
            self.warned_low_case = false;
        } else if level <= threshold && self.cfg.notifications && !self.warned_low_case {
            self.warned_low_case = true;
            return Some(level);
        }
        None
    }

    /// Whose broadcast this is, and whether their keys prove it. Without keys there's only
    /// the model, and anyone can have the same. A paired address isn't proof either: anyone
    /// can send one.
    pub(super) fn broadcast_owner(&self, ev: &BleProximityEvent) -> Option<(BTDevice, bool)> {
        let proven = |d: &&BTDevice| self.keys.get(&d.mac).is_some_and(|k| k.owns(&ev.address));
        if let Some(dev) = self.devices.iter().find(proven) {
            return Some((dev.clone(), true));
        }
        let guess = |d: &&BTDevice| {
            d.mac.eq_ignore_ascii_case(&ev.address)
                || (!self.keys.contains_key(&d.mac) && d.matches_broadcast(ev))
        };
        LinuxPodStudioService::pick_device(&self.devices, &self.active_mac)
            .filter(guess)
            .or_else(|| self.devices.iter().find(guess))
            .map(|d| (d.clone(), false))
    }

    /// Whether to connect them now: they were put on, or are back with their owner, near this
    /// computer and with nothing else using them.
    pub(super) fn should_connect(&mut self, mac: &str, ev: &BleProximityEvent) -> bool {
        let now = now_ts();
        let due = self.returning.heard(mac, ev.is_worn(), ev.in_use, now)
            // Joining while something plays here would take them from the other device, and
            // while it plays there, there's no hurry.
            && (!ev.in_use
                || (self.apple
                    && !self.returning.has_rival(mac)
                    && !self.sent_away
                    && !self.playing
                    && !ev.plays
                    && has_room(ev)))
            && ev.rssi >= WEAR_MIN_RSSI
            && self.cfg.connect_on_wear
            && !self.devices.iter().any(|d| d.connected);
        if due {
            self.returning.tried(mac, now);
        }
        due
    }

    /// They disconnected: whether to bring them back when they're near, or only once they've
    /// been taken off.
    pub(super) fn on_left(&mut self, mac: &str, why: Option<Left>) {
        let now = now_ts();
        let asleep = now < self.sleep_until;
        if why == Some(Left::Dismissed) && !asleep {
            self.sent_away = true;
        }
        // Shared ones sometimes let go of a device when a bud comes out, or when a third one
        // comes along. Otherwise, another device took them.
        let expected = !self.sent_away && (asleep || why == Some(Left::Lost) || self.apple);
        // The change of state may come first, without a reason.
        let on_its_own = why == Some(Left::Gone) || (why.is_none() && self.returning.is_here(mac));
        if on_its_own && !asleep && !self.in_turns {
            self.returning.vanished(mac, now);
        } else if why.is_some() {
            self.returning.explained(mac);
        }
        self.returning.left(mac, expected, now);
    }

    /// The computer is going to sleep, or just woke up.
    pub(super) fn on_sleep(&mut self, asleep: bool) {
        if asleep {
            self.slept_with = self.devices.iter().find(|d| d.connected).map(|d| d.mac.clone());
            self.sleep_until = f64::MAX;
        } else {
            // It may take a while to notice that they're gone.
            self.sleep_until = now_ts() + 30.0;
            if let Some(mac) = self.slept_with.take() {
                if !self.devices.iter().any(|d| d.connected) {
                    self.returning.left(&mac, true, now_ts());
                }
            }
        }
    }

    /// The headphones to bring here when something starts playing: shared ones, being worn,
    /// that aren't here yet.
    pub(super) fn wanted_here(&mut self) -> Option<String> {
        let ev = self.last_genuine.as_ref()?;
        let mac = ev.address.clone();
        let due = self.apple
            && !self.devices.iter().any(|d| d.connected)
            && self.returning.is_worn(&mac)
            && has_room(ev)
            && now_ts() - ev.timestamp < 600.0;
        due.then(|| {
            self.returning.tried(&mac, now_ts());
            mac
        })
    }

    /// Who plays here now.
    pub(super) fn on_players(&mut self, players: &[String], now: f64) {
        if self.playing && (players.is_empty() || !self.audio.is_default_sink) {
            self.sounded.1 = self.sounded.1.min(now);
        }
        self.playing = !players.is_empty();
        if !self.playing {
            return;
        }
        if self.audio.is_default_sink {
            self.sounded = (players.to_vec(), f64::MAX);
        } else if self.interrupted.as_ref().is_some_and(|(_, at)| now - at > SETTLES) {
            // It went on without them, or the user started something else.
            self.interrupted = None;
        }
    }

    /// They went out of reach: what was sounding on them goes on when they're back.
    pub(super) fn on_lost_sound(&mut self, now: f64) {
        let (players, last) = std::mem::take(&mut self.sounded);
        if self.cfg.auto_pause && now - last < SETTLES {
            self.interrupted = Some((players, now));
        }
    }

    /// Whether they were last heard from far away. Bluetooth joins them again as soon as it
    /// can, which is often still at the edge.
    pub(super) fn is_far(&self, now: f64) -> bool {
        self.ble_proximity.as_ref().is_some_and(|ev| {
            ev.address.eq_ignore_ascii_case(&self.active_mac)
                && ev.rssi < WEAR_MIN_RSSI
                && now - ev.timestamp < HOLDS
        })
    }

    /// What to play again, once they're back on, near, and nobody else has them.
    pub(super) fn take_interrupted(&mut self, now: f64) -> Vec<String> {
        let Some((_, at)) = &self.interrupted else { return Vec::new() };
        let st = &self.aap_state;
        // Another device having them means that the user went on with that one.
        let taken = st.sharing.busy || st.sharing.elsewhere;
        if now - at > BRIEF_ABSENCE || taken || (self.playing && now - at > SETTLES) {
            self.interrupted = None;
            return Vec::new();
        }
        let on = self.audio.is_default_sink && st.ear_data_received && st.in_ear_count() > 0;
        if !on || self.playing || self.is_far(now) {
            return Vec::new();
        }
        self.interrupted.take().map(|(players, _)| players).unwrap_or_default()
    }

    pub(super) fn set_audio(&mut self, audio: AudioStatus) {
        if self.pending_mic.is_some() || self.pending_codec.is_some() {
            return;
        }
        let from_headphones =
            audio.default_source.starts_with("bluez") || audio.default_source == mic::NODE;
        if !audio.default_source.is_empty() && !from_headphones {
            self.last_mic = Some(audio.default_source.clone());
        }
        if audio.active_profile.starts_with("a2dp") {
            self.last_a2dp
                .insert(audio.card_name.clone(), audio.active_profile.clone());
        }
        self.audio = audio;
    }
}

impl SharedState {
    /// What to play again now that the microphone is off.
    pub(super) fn take_mic_paused(&mut self) -> Vec<String> {
        if self.aap_state.mic_in_use {
            return Vec::new();
        }
        let players = std::mem::take(&mut self.mic_paused);
        let st = &self.aap_state;
        if self.cfg.auto_pause && st.ear_data_received && st.in_ear_count() < self.in_ear_on_mic {
            // One came out meanwhile: when it's back in.
            self.paused_players.extend(players);
            return Vec::new();
        }
        players
    }
}

/// One other device has them, and it isn't in a call: this computer can join.
pub(super) fn has_room(ev: &BleProximityEvent) -> bool {
    ev.hosts <= 1 && !ev.in_call
}
