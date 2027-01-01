//! What happens to the headphones, and what to do about it.

use super::*;

/// Browsers cancel the echo of what they play, and take part of the voice with it.
pub(super) async fn pause_for_mic(shared: Arc<Mutex<SharedState>>) {
    let playing = mpris::get_playing_players().await;
    {
        let mut s = shared.lock().unwrap();
        if !s.aap_state.mic_in_use {
            return;
        }
        for player in &playing {
            if !s.mic_paused.contains(player) {
                s.mic_paused.push(player.clone());
            }
        }
    }
    mpris::pause_players(&playing).await;
}

/// Waits for whatever is playing now, such as the voice message just recorded.
pub(super) async fn resume_after_mic(shared: Arc<Mutex<SharedState>>) {
    for _ in 0..600 {
        let playing = mpris::get_playing_players().await;
        let players = {
            let mut s = shared.lock().unwrap();
            // Somebody already started these again: they're no longer ours.
            s.mic_paused.retain(|p| !playing.contains(p));
            if s.aap_state.mic_in_use || s.mic_paused.is_empty() {
                return;
            }
            if playing.is_empty() { s.take_mic_paused() } else { Vec::new() }
        };
        if playing.is_empty() {
            mpris::resume_players(&players).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    shared.lock().unwrap().mic_paused.clear();
}

pub(super) fn notify_low_case(rt: &tokio::runtime::Handle, dev: &BTDevice, level: u8) {
    let name = dev.display_name();
    rt.spawn(async move {
        mpris::notify(&name, &Lang::system().low_case(level)).await;
    });
}

pub(super) fn opened_case(dev: &BTDevice, st: &AAPState, now: f64) -> BleProximityEvent {
    BleProximityEvent {
        address: dev.mac.clone(),
        product_id: u16::from_str_radix(dev.product_id.trim_start_matches("0x"), 16).unwrap_or(0),
        model_name: dev.model_name.clone(),
        asset_key: dev.asset_key.clone(),
        form_factor: dev.form_factor,
        rssi: 0,
        left: st.left.clone(),
        right: st.right.clone(),
        case_bat: st.case.clone(),
        lid_open: true,
        connected: true,
        timestamp: now,
        ..Default::default()
    }
}

/// Right after connecting, AirPods sometimes refuse the stereo channel and BlueZ
/// doesn't try again. That leaves them with call quality sound, or with no sound
/// output at all. Ask for it again.
pub(super) async fn restore_stereo(mac: String, last_a2dp: Option<String>, audio_lock: Arc<tokio::sync::Mutex<()>>) {
    for (attempt, wait) in [2, 4, 6, 10].into_iter().enumerate() {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        let _busy = audio_lock.lock().await;
        // The output normally takes a few seconds to show up: give it time the first round.
        let missing = |audio: &AudioStatus| lacks_stereo(audio) || (attempt > 0 && lacks_output(audio));
        if !missing(&audio_status(&mac).await) {
            continue;
        }
        // Asking for a channel connects the headphones: don't undo a disconnection.
        if !bluez::list_paired_devices().await.iter().any(|d| d.mac == mac && d.connected) {
            return;
        }
        if bluez::connect_stereo(&mac).await.is_err() {
            continue;
        }
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let audio = audio_status(&mac).await;
            if !lacks_stereo(&audio) && !lacks_output(&audio) {
                let _ = keep_playing(tokio::task::spawn_blocking(move || {
                    audio::use_computer_mic(&mac, last_a2dp.as_deref(), None)
                }))
                .await;
                return;
            }
        }
    }
}

pub(super) async fn audio_status(mac: &str) -> AudioStatus {
    let mac = mac.to_string();
    tokio::task::spawn_blocking(move || audio::get_audio_status(&mac))
        .await
        .unwrap_or_default()
}

/// Connected, but the system has no sound card for them.
pub(super) fn lacks_output(audio: &AudioStatus) -> bool {
    audio.card_name.is_empty()
}

/// Connected for calls only: there's a card, but no stereo codec to choose.
pub(super) fn lacks_stereo(audio: &AudioStatus) -> bool {
    !audio.card_name.is_empty() && audio.codecs.is_empty()
}

/// AirPods Pro 3 were seen to hang up after half a minute on computers that look like Apple's when
/// they're spoken to before their sound is up. Some never get sound here, so not for long.
pub(super) fn waits_for_sound(audio: &AudioStatus, connected_for: f64) -> bool {
    (lacks_output(audio) || lacks_stereo(audio)) && (0.0..10.0).contains(&connected_for)
}

impl LinuxPodStudioService {
    pub(super) fn how_to_listen(&self, alone: bool) -> Listen {
        let s = self.shared.lock().unwrap();
        let wanted = s.low_energy
            && (s.cfg.ble_open_lid_popup || s.cfg.connect_on_wear)
            && !self.connecting.load(Ordering::Relaxed)
            && !s.devices.is_empty()
            && !s.devices.iter().any(|d| d.connected);
        if wanted {
            s.attention.listen(alone, now_ts())
        } else {
            Listen::Off
        }
    }

    pub(super) fn on_keys(&self, mac: &str, new: ProximityKeys) {
        let mut s = self.shared.lock().unwrap();
        if s.keys.get(mac) != Some(&new) {
            s.keys.insert(mac.to_string(), new);
            keys::save(&s.keys);
        }
    }

    /// Handles a nearby broadcast. Only this user's own headphones count: everyone's
    /// broadcast the same way.
    pub(super) fn on_ble_proximity(self: &Arc<Self>, mut ev: BleProximityEvent) {
        let (popup, changed, connect, low_case) = {
            let mut s = self.shared.lock().unwrap();
            let Some((dev, proven)) = s.broadcast_owner(&ev) else { return };
            let exact = s.keys.get(&dev.mac).map_or([false; 3], |k| ev.unlock(k));

            let mut changed = false;
            let mut connect = false;
            let mut low_case = None;
            // While connected, the headphones report exact levels themselves.
            if !dev.connected {
                // Someone else's of the same model, across the room, aren't worth it.
                if (proven || ev.rssi >= WEAR_MIN_RSSI) && s.attention.heard(&ev, now_ts()) {
                    self.look_closely.notify_one();
                }
                changed = s.take_battery(&dev.mac, [&ev.left, &ev.right, &ev.case_bat], exact);
                // Broadcasts aren't signed: someone nearby could repeat a recorded one with other
                // ear flags. At most it connects the user's own headphones, when they're near
                // and idle, so a known address and a block that opens are enough.
                let genuine = proven && (exact[0] || exact[1]);
                connect = genuine && s.should_connect(&dev.mac, &ev);
                if genuine {
                    let address = dev.mac.clone();
                    s.last_genuine = Some(BleProximityEvent { address, ..ev.clone() });
                }
                // Show the best there is of each part, not only what this broadcast says.
                let known = &s.last_battery[&dev.mac];
                for (reading, shown) in
                    known.iter().zip([&mut ev.left, &mut ev.right, &mut ev.case_bat])
                {
                    if shown.available {
                        *shown = reading.info.clone();
                    } else if let Some(last) = reading.as_cached() {
                        *shown = last;
                    }
                }
                low_case = s.low_case(&ev.case_bat);
            }

            // The broadcast address is random: connecting needs the paired one.
            ev.address = dev.mac.clone();
            let opened = s.lid_detector.observe(&ev);
            s.ble_proximity = Some(ev.clone());
            (
                opened && s.cfg.ble_open_lid_popup && !dev.connected,
                changed,
                connect,
                low_case.map(|level| (dev, level)),
            )
        };

        if let Some((dev, level)) = low_case {
            notify_low_case(&self.rt_handle, &dev, level);
        }
        if connect {
            let (me, mac) = (self.clone(), ev.address.clone());
            self.rt_handle.spawn(async move {
                // They may be connecting by themselves too: whoever gets there first.
                me.execute(DaemonCommand::Connect { mac: Some(mac) }).await;
            });
        }

        if popup {
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }
        if changed {
            self.publish_state();
        }
    }

    pub(super) fn on_aap_state(&self, st: AAPState) {
        let mut to_pause = false;
        let mut before_pause = 0u8;
        let mut to_resume: Vec<String> = Vec::new();
        let mut notify_low: Option<(String, u8)> = None;
        let mut popup = None;
        let mut mic_started = false;
        let mut mic_ended = false;
        let lost;

        {
            let mut s = self.shared.lock().unwrap();
            let active_dev = Self::pick_device(&s.devices, &s.active_mac).cloned();

            if let Some(dev) = &active_dev {
                s.take_battery(&dev.mac, [&st.left, &st.right, &st.case], [true; 3]);
                if let Some(level) = s.low_case(&st.case) {
                    notify_low_case(&self.rt_handle, dev, level);
                }
            }

            // Another device started playing on them: it's its turn. Like between Apple devices,
            // this one waits for the user to press play again.
            lost = st.sharing.lost > s.aap_state.sharing.lost;
            if st.sharing.in_turns && !s.in_turns {
                s.in_turns = true;
                if let Some(dev) = &active_dev {
                    s.returning.shared(&dev.mac);
                }
            }
            if lost {
                s.paused_players.clear();
                s.mic_paused.clear();
            }
            let prev_count = s.prev_in_ear_count;
            if s.cfg.auto_pause && st.ear_data_received {
                let now_count = st.in_ear_count();
                if let Some(prev) = prev_count {
                    if now_count < prev {
                        to_pause = true;
                        before_pause = prev;
                    } else if now_count > prev && !s.paused_players.is_empty() {
                        let players = std::mem::take(&mut s.paused_players);
                        if st.mic_in_use {
                            // Not over a recording: when it ends.
                            s.mic_paused.extend(players);
                        } else {
                            to_resume = players;
                        }
                    }
                }
                s.prev_in_ear_count = Some(now_count);
            }

            if st.mic_in_use && !s.aap_state.mic_in_use {
                mic_started = s.cfg.pause_on_mic;
                s.in_ear_on_mic = st.in_ear_count();
            } else if !st.mic_in_use && s.aap_state.mic_in_use {
                if !st.aap_connected {
                    // They're gone: it would play on the speakers.
                    s.mic_paused.clear();
                }
                mic_ended = !s.mic_paused.is_empty();
            }

            let threshold = s.cfg.low_battery_warn;
            if s.cfg.notifications {
                if let Some(min_b) = st.min_bud_battery() {
                    if min_b <= threshold
                        && !s.warned_low_bat
                        && !(st.left.charging && st.right.charging)
                    {
                        s.warned_low_bat = true;
                        let name = active_dev
                            .as_ref()
                            .map(|d| d.display_name())
                            .unwrap_or_else(|| "AirPods".into());
                        notify_low = Some((name, min_b));
                    } else if min_b > threshold.saturating_add(5) {
                        s.warned_low_bat = false;
                    }
                }
            }

            let now = now_ts();
            let reported = st.left.available || st.right.available;
            let due = reported && now < s.popup_due_until;
            // The case reports its battery only while it's open.
            let opened = st.case.available && !s.aap_state.case.available;
            if let Some(dev) = active_dev.filter(|_| due || opened) {
                s.popup_due_until = 0.0;
                let recent = !s.lid_detector.trigger(now);
                if s.cfg.ble_open_lid_popup && now >= s.popup_quiet_until && (due || !recent) {
                    popup = Some((dev, now));
                }
            }

            if st.sharing != s.aap_state.sharing {
                let _ = self.turn_changed.send(());
            }
            s.aap_state = st;
        }
        if let Some((dev, now)) = popup {
            // The snapshot knows the last level of whatever isn't reporting now.
            let ev = opened_case(&dev, &self.snapshot().aap, now);
            let _ = self.events.send(PodStudioEvent::OpenLidPopup(ev));
        }

        if lost {
            self.rt_handle.spawn(async {
                mpris::pause_players(&mpris::get_playing_players().await).await;
            });
        }
        if mic_started || mic_ended {
            self.playing_changed.notify_one();
        }
        if mic_started {
            self.rt_handle.spawn(pause_for_mic(self.shared.clone()));
        }
        if mic_ended {
            self.rt_handle.spawn(resume_after_mic(self.shared.clone()));
        }
        if to_pause {
            let shared = self.shared.clone();
            self.rt_handle.spawn(async move {
                let playing = mpris::get_playing_players().await;
                if !playing.is_empty() {
                    mpris::pause_players(&playing).await;
                    // Put back in while we were pausing: carry on right away.
                    let back = {
                        let mut s = shared.lock().unwrap();
                        let back = s.prev_in_ear_count.is_some_and(|now| now >= before_pause);
                        if !back {
                            s.paused_players = playing.clone();
                        }
                        back
                    };
                    if back {
                        mpris::resume_players(&playing).await;
                    }
                }
            });
        }
        if !to_resume.is_empty() {
            self.rt_handle.spawn(async move {
                mpris::resume_players(&to_resume).await;
            });
        }
        if let Some((name, min_b)) = notify_low {
            self.rt_handle.spawn(async move {
                mpris::notify(&name, &Lang::system().low_battery(min_b)).await;
            });
        }

        self.publish_state();
    }

    pub async fn refresh(&self) {
        let devs = bluez::list_paired_devices().await;
        let low_energy = bluez::has_low_energy().await;
        let apple = bluez::looks_apple().await;
        let dev_opt = {
            let mut s = self.shared.lock().unwrap();
            s.low_energy = low_energy;
            s.apple = apple;
            s.can_change_settings = bluez::can_change_settings();
            s.can_enable_low_energy = !low_energy && bluez::can_enable_low_energy();
            s.devices = devs;
            Self::pick_device(&s.devices, &s.active_mac).cloned()
        };

        let active = dev_opt.as_ref().map(|d| d.mac.clone());
        if let Some(dev) = dev_opt {
            if dev.connected {
                let mac_clone = dev.mac.clone();
                let au = tokio::task::spawn_blocking(move || audio::get_audio_status(&mac_clone))
                    .await
                    .unwrap_or_default();
                let (newly, want_notify, last_a2dp) = {
                    let mut s = self.shared.lock().unwrap();
                    let newly = !s.prev_connected;
                    s.prev_connected = true;
                    s.sent_away = false;
                    s.returning.arrived(&dev.mac, now_ts());
                    s.left.remove(&dev.mac);
                    if newly {
                        s.in_turns = false;
                        s.warned_low_bat = false;
                        let now = now_ts();
                        s.connected_at = now;
                        // Already connected when we started: nobody opened anything.
                        if s.seen_disconnected && now >= s.popup_quiet_until {
                            s.popup_due_until = now + 20.0;
                        }
                    }
                    s.set_audio(au.clone());
                    let last_a2dp = s.last_a2dp.get(&au.card_name).cloned();
                    let popup = s.cfg.ble_open_lid_popup && s.popup_due_until > 0.0;
                    (newly, newly && s.cfg.notifications && !popup, last_a2dp)
                };
                if newly {
                    self.rt_handle.spawn(restore_stereo(
                        dev.mac.clone(),
                        last_a2dp,
                        self.audio_lock.clone(),
                    ));
                }

                self.open_link(&dev, &au);
                self.sync_sound().await;
                self.publish_state();
                if want_notify {
                    let title = dev.display_name();
                    let body = format!("{} · {}", Lang::system().connected(), au.codec_label());
                    self.rt_handle.spawn(async move {
                        mpris::notify(&title, &body).await;
                    });
                }
                return;
            }
        }

        // Disconnected
        let dev_mac = self.aap.lock().unwrap().mac().map(str::to_string).or(active);
        {
            let mut aap = self.aap.lock().unwrap();
            if aap.mac().is_some() {
                aap.stop();
            }
        }
        let autoswitch = tokio::task::spawn_blocking(audio::get_autoswitch_headset)
            .await
            .unwrap_or(false);
        {
            let mut s = self.shared.lock().unwrap();
            if s.prev_connected {
                if let Some(mac) = dev_mac {
                    let why = s.left.remove(&mac);
                    if why == Some(Left::Lost) {
                        s.on_lost_sound(now_ts());
                    }
                    s.on_left(&mac, why);
                }
            }
            s.prev_connected = false;
            s.seen_disconnected = true;
            s.popup_due_until = 0.0;
            s.prev_in_ear_count = None;
            s.paused_players.clear();
            s.mic_paused.clear();
            s.audio = AudioStatus {
                autoswitch_headset: autoswitch,
                ..Default::default()
            };
            s.aap_state = AAPState::default();
        }
        self.sync_sound().await;
        self.publish_state();
    }

    /// Connected, but the system hasn't created the audio output yet.
    pub(super) fn awaits_audio(&self) -> bool {
        let s = self.shared.lock().unwrap();
        s.audio.sink_name.is_empty()
            && Self::pick_device(&s.devices, &s.active_mac).is_some_and(|d| d.connected)
    }

    /// Starts talking to the headphones, unless it's too soon.
    pub(super) fn open_link(&self, dev: &BTDevice, audio: &AudioStatus) {
        // Locked before looking: whoever disconnects says so first and stops the link after.
        let mut aap = self.aap.lock().unwrap();
        {
            let s = self.shared.lock().unwrap();
            // Opening it with headphones that just left would bring them back.
            let here = s.prev_connected
                && Self::pick_device(&s.devices, &s.active_mac)
                    .is_some_and(|d| d.connected && d.mac == dev.mac);
            if !here || (s.apple && waits_for_sound(audio, now_ts() - s.connected_at)) {
                return;
            }
        }
        if aap.mac() != Some(dev.mac.as_str()) {
            let stereo_mic = dev.has_stereo_mic().then(|| dev.display_name());
            aap.start(&dev.mac, dev.capabilities.requires_off_mode_unlock, stereo_mic);
        }
    }

    pub(super) async fn refresh_audio_only(&self) {
        let dev_opt = {
            let s = self.shared.lock().unwrap();
            Self::pick_device(&s.devices, &s.active_mac).cloned()
        };
        let Some(dev) = dev_opt else { return };
        if !dev.connected {
            return;
        }
        let mac = dev.mac.clone();
        let au = tokio::task::spawn_blocking(move || audio::get_audio_status(&mac))
            .await
            .unwrap_or_default();
        let changed = {
            let mut s = self.shared.lock().unwrap();
            let before = s.audio.clone();
            s.set_audio(au.clone());
            s.audio != before
        };
        self.open_link(&dev, &au);
        if changed {
            self.playing_changed.notify_one();
            self.sync_sound().await;
            self.publish_state();
        }
    }
}
