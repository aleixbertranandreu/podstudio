//! What the window, the panels and the `podstudio` command can ask for.

use super::*;

impl LinuxPodStudioService {
    /// The headphones' output, while they play in stereo.
    pub(super) fn stereo_output(&self) -> Option<String> {
        let s = self.shared.lock().unwrap();
        (!s.audio.in_mic_profile()).then(|| s.audio.sink_name.clone())
    }

    /// Runs the equalizer and Spatial Audio on it.
    pub(super) async fn sync_sound(&self) -> bool {
        let sink = self.stereo_output();
        let (eq, spatial) = {
            let s = self.shared.lock().unwrap();
            (s.cfg.eq.clone(), s.cfg.spatial)
        };
        tokio::task::block_in_place(|| self.sound.apply(sink.as_deref(), &eq, spatial))
    }

    /// Changes the settings, saves them and reports the new state.
    pub(super) fn update_config(&self, change: impl FnOnce(&mut AppConfig)) -> Value {
        {
            let mut s = self.shared.lock().unwrap();
            change(&mut s.cfg);
            config::save_config(&s.cfg);
        }
        self.publish_state();
        self.reply(Ok(()))
    }

    pub(super) fn reply(&self, result: Result<(), Failure>) -> Value {
        let mut out = match result {
            Ok(()) => json!({ "ok": true }),
            Err(f) => f.to_json(),
        };
        out["state"] = json!(self.snapshot());
        out
    }

    /// Replies to a command sent to the headphones.
    pub(super) fn sent(&self, ok: bool) -> Value {
        self.reply(ok.then_some(()).ok_or(Failure::NotReady))
    }

    /// The headphones to talk to about the settings that AAP doesn't carry.
    pub(super) fn for_own_settings(&self, dev: Option<BTDevice>) -> Result<BTDevice, Failure> {
        let dev = dev.filter(|d| d.connected).ok_or(Failure::NoDevice)?;
        let s = self.shared.lock().unwrap();
        let ready = s.apple && !lacks_output(&s.audio) && !lacks_stereo(&s.audio);
        ready.then_some(dev).ok_or(Failure::NotReady)
    }

    pub(super) async fn transparency(&self, dev: Option<BTDevice>, new: Option<Transparency>) -> Value {
        let dev = match self.for_own_settings(dev) {
            Ok(dev) => dev,
            Err(failure) => return self.reply(Err(failure)),
        };
        // One at a time: there's a single channel for this.
        let _turn = self.att_lock.lock().await;
        match att::transparency(&dev.mac, new).await {
            Ok(now) => {
                let mut out = self.reply(Ok(()));
                out["transparency"] = json!(now);
                out
            }
            Err(failure) => self.reply(Err(failure)),
        }
    }

    pub(super) async fn loud_sounds(&self, dev: Option<BTDevice>, new: Option<bool>) -> Value {
        let dev = match self.for_own_settings(dev) {
            Ok(dev) => dev,
            Err(failure) => return self.reply(Err(failure)),
        };
        let _turn = self.att_lock.lock().await;
        match att::loud_sounds(&dev.mac, new).await {
            Ok(now) => {
                let mut out = self.reply(Ok(()));
                out["loud_sounds"] = json!(now);
                out
            }
            Err(failure) => self.reply(Err(failure)),
        }
    }

    /// Runs a blocking sound command, then re-reads the sound state.
    pub(super) async fn audio_command(
        &self,
        failure: Failure,
        run: impl FnOnce() -> bool + Send + 'static,
    ) -> Value {
        let _busy = self.audio_lock.lock().await;
        let ok = tokio::task::spawn_blocking(run).await.unwrap_or(false);
        self.refresh_audio_only().await;
        self.reply(ok.then_some(()).ok_or(failure))
    }

    /// Makes other headphones the active ones.
    pub(super) fn switch_to(&self, mac: &str) {
        if self.shared.lock().unwrap().active_mac.eq_ignore_ascii_case(mac) {
            return;
        }
        // Before anything else: what the old ones still report is theirs. Kept locked, so that
        // nobody starts them again meanwhile.
        let mut aap = self.aap.lock().unwrap();
        aap.stop();
        let mut s = self.shared.lock().unwrap();
        s.active_mac = mac.to_string();
        s.cfg.preferred_mac = mac.to_string();
        s.prev_in_ear_count = None;
        s.prev_connected = false;
        s.paused_players.clear();
        s.mic_paused.clear();
        s.aap_state = AAPState::default();
        config::save_config(&s.cfg);
    }

    pub async fn execute(&self, cmd: DaemonCommand) -> Value {
        let (dev_opt, audio_now) = {
            let s = self.shared.lock().unwrap();
            (
                Self::pick_device(&s.devices, &s.active_mac).cloned(),
                s.audio.clone(),
            )
        };

        let aap = || self.aap.lock().unwrap();
        let mic = if audio_now.in_mic_profile() && !audio_now.source_name.is_empty() {
            audio_now.source_name.clone()
        } else {
            audio_now.default_source.clone()
        };
        let sink = audio_now.sink_name.clone();

        match cmd {
            DaemonCommand::GetState => self.reply(Ok(())),
            DaemonCommand::Refresh => {
                // "Try again": restart a control channel that isn't open.
                if !aap().state().aap_connected {
                    aap().stop();
                }
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::SelectDevice { mac } => {
                self.switch_to(&mac.to_ascii_uppercase());
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::Connect { mac } => {
                let Some(target) = mac.or(dev_opt.map(|d| d.mac)) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().popup_quiet_until = now_ts() + 20.0;
                self.connecting.store(true, Ordering::Relaxed);
                let connected = bluez::connect_device(&target).await;
                self.connecting.store(false, Ordering::Relaxed);
                if let Err(failure) = connected {
                    return self.reply(Err(failure));
                }
                // The pop-up may connect headphones other than the selected ones.
                self.switch_to(&target);
                let _ = tokio::task::spawn_blocking(move || {
                    audio::set_default_sink(&audio::get_audio_status(&target).sink_name)
                })
                .await;
                self.refresh().await;
                self.reply(Ok(()))
            }
            DaemonCommand::Disconnect { mac } => {
                self.shared.lock().unwrap().sent_away = true;
                let Some(target) = mac.or(dev_opt.map(|d| d.mac)) else {
                    return self.reply(Err(Failure::NoDevice));
                };
                let result = bluez::disconnect_device(&target).await;
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::SetMode { mode } => {
                let ok = aap().set_listening_mode(mode);
                self.sent(ok)
            }
            DaemonCommand::CycleMode => {
                let mask = dev_opt
                    .as_ref()
                    .and_then(|d| self.shared.lock().unwrap().cfg.press_modes.get(&d.mac).copied())
                    .unwrap_or(podstudio_core::state::USUAL_PRESS_MODES);
                let next = aap().cycle_listening_mode(mask);
                if let (Some(mode), Some(dev)) = (next, dev_opt) {
                    if self.shared.lock().unwrap().cfg.notifications {
                        self.rt_handle.spawn(async move {
                            mpris::notify(&dev.display_name(), Lang::system().mode(mode)).await;
                        });
                    }
                }
                let mut out = self.sent(next.is_some());
                out["mode"] = json!(next);
                out
            }
            DaemonCommand::SetPressModes { mask } => {
                let mask = mask & 0x0F;
                if mask.count_ones() < 2 {
                    return self.reply(Err(Failure::InvalidValue));
                }
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                if !aap().set_press_modes(mask) {
                    return self.sent(false);
                }
                self.update_config(|cfg| {
                    cfg.press_modes.insert(dev.mac, mask);
                })
            }
            DaemonCommand::SetAdaptiveStrength { value } => {
                let ok = aap().set_auto_anc_strength(value);
                self.sent(ok)
            }
            DaemonCommand::SetChimeVolume { value } => {
                let ok = aap().set_chime_volume(value);
                self.sent(ok)
            }
            DaemonCommand::SetConversation { enabled } => {
                let ok = aap().set_conversation_detect(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetAdaptiveVolume { enabled } => {
                let ok = aap().set_adaptive_volume(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetOneBudAnc { enabled } => {
                let ok = aap().set_one_bud_anc(enabled);
                self.sent(ok)
            }
            DaemonCommand::GetLoudSounds => self.loud_sounds(dev_opt, None).await,
            DaemonCommand::SetLoudSounds { enabled } => {
                self.loud_sounds(dev_opt, Some(enabled)).await
            }
            DaemonCommand::SetMicMode { mode } => {
                let ok = aap().set_mic_mode(mode);
                self.sent(ok)
            }
            DaemonCommand::SetCrownDirection { direction } => {
                let ok = aap().set_crown_direction(direction);
                self.sent(ok)
            }
            DaemonCommand::RenameDevice { name } => {
                let ok = aap().rename_device(&name);
                self.sent(ok)
            }
            DaemonCommand::SetHeadTracking { enabled } => {
                let ok = aap().set_head_tracking(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetHeartRate { enabled } => {
                let ok = aap().set_heart_rate(enabled);
                self.sent(ok)
            }
            DaemonCommand::SetSharing { enabled } => {
                if !bluez::can_change_settings() {
                    return self.reply(Err(Failure::Unsupported));
                }
                let result = tokio::task::spawn_blocking(move || bluez::set_apple(enabled))
                    .await
                    .unwrap_or(Err(Failure::SharingFailed));
                if result.is_ok() {
                    // Bluetooth is restarting.
                    for _ in 0..20 {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        if bluez::looks_apple().await == enabled
                            && !bluez::list_paired_devices().await.is_empty()
                        {
                            break;
                        }
                    }
                }
                self.scanner_stale.store(true, Ordering::Relaxed);
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::PairAgain => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().popup_quiet_until = now_ts() + 120.0;
                self.connecting.store(true, Ordering::Relaxed);
                let result = bluez::pair_again(&dev.mac, &dev.product_id).await;
                self.connecting.store(false, Ordering::Relaxed);
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::SetOpenTrack { enabled, target } => {
                if !aap().set_opentrack(enabled, target.as_deref()) {
                    return self.reply(Err(Failure::InvalidValue));
                }
                if let Some(target) = target {
                    return self.update_config(|cfg| cfg.opentrack_target = target);
                }
                self.reply(Ok(()))
            }
            DaemonCommand::GetTransparency => self.transparency(dev_opt, None).await,
            DaemonCommand::SetTransparency { config } => {
                self.transparency(dev_opt, Some(config)).await
            }
            DaemonCommand::SetEq { config: eq } => {
                if eq.enabled && !sound::is_available() {
                    return self.reply(Err(Failure::Unsupported));
                }
                self.update_config(|cfg| cfg.eq = eq);
                let ok = self.sync_sound().await;
                self.reply(ok.then_some(()).ok_or(Failure::EqFailed))
            }
            DaemonCommand::SetSpatial { enabled, follow } => {
                if enabled == Some(true) && !sound::is_available() {
                    return self.reply(Err(Failure::Unsupported));
                }
                self.update_config(|cfg| {
                    cfg.spatial.enabled = enabled.unwrap_or(cfg.spatial.enabled);
                    cfg.spatial.follow = follow.unwrap_or(cfg.spatial.follow);
                });
                let ok = self.sync_sound().await;
                self.reply(ok.then_some(()).ok_or(Failure::SpatialFailed))
            }
            DaemonCommand::SetPauseOnMic { enabled } => {
                self.update_config(|cfg| cfg.pause_on_mic = enabled)
            }
            DaemonCommand::SetAutoPause { enabled } => {
                self.update_config(|cfg| cfg.auto_pause = enabled)
            }
            DaemonCommand::SetNotifications { enabled } => {
                self.update_config(|cfg| cfg.notifications = enabled)
            }
            DaemonCommand::SetCheckUpdates { enabled } => {
                self.update_config(|cfg| cfg.check_updates = enabled)
            }
            DaemonCommand::SetAutoPopup { enabled } => {
                self.update_config(|cfg| cfg.auto_popup = enabled)
            }
            DaemonCommand::SetBleOpenLidPopup { enabled } => {
                self.update_config(|cfg| cfg.ble_open_lid_popup = enabled)
            }
            DaemonCommand::SetConnectOnWear { enabled } => {
                self.update_config(|cfg| cfg.connect_on_wear = enabled)
            }
            DaemonCommand::EnableLowEnergy => {
                if !bluez::can_enable_low_energy() {
                    return self.reply(Err(Failure::Unsupported));
                }
                let result = tokio::task::spawn_blocking(bluez::enable_low_energy)
                    .await
                    .unwrap_or(Err(Failure::LowEnergyFailed));
                if result.is_ok() {
                    self.shared.lock().unwrap().popup_quiet_until = now_ts() + 30.0;
                    self.connecting.store(true, Ordering::Relaxed);
                    // Restarting Bluetooth dropped them: put things back as they were.
                    let back = dev_opt.filter(|d| d.connected).map(|d| d.mac);
                    for _ in 0..20 {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        let ready = match &back {
                            Some(mac) => bluez::connect_device(mac).await.is_ok(),
                            None => !bluez::list_paired_devices().await.is_empty(),
                        };
                        if ready {
                            break;
                        }
                    }
                    self.connecting.store(false, Ordering::Relaxed);
                }
                self.refresh().await;
                self.reply(result)
            }
            DaemonCommand::SetTheme { theme } => {
                if !matches!(theme.as_str(), "light" | "dark" | "auto") {
                    return self.reply(Err(Failure::InvalidValue));
                }
                self.update_config(|cfg| cfg.theme = theme)
            }
            DaemonCommand::SetCodec { profile } => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                self.shared.lock().unwrap().pending_codec = Some(profile.clone());
                self.publish_state();
                let busy = self.audio_lock.clone().lock_owned().await;
                let ok = keep_playing(tokio::task::spawn_blocking(move || {
                    audio::change_codec(&dev.mac, &profile)
                }))
                .await
                .unwrap_or(false);
                settle(busy);
                self.shared.lock().unwrap().pending_codec = None;
                self.refresh_audio_only().await;
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::SetDefaultSink => {
                self.audio_command(Failure::AudioFailed, move || audio::set_default_sink(&sink))
                    .await
            }
            DaemonCommand::SetVolume { value } => {
                let ok = tokio::task::spawn_blocking(move || audio::set_sink_volume(&sink, value))
                    .await
                    .unwrap_or(false);
                if ok {
                    self.shared.lock().unwrap().audio.volume_pct = value.min(100);
                    self.publish_state();
                }
                self.reply(ok.then_some(()).ok_or(Failure::AudioFailed))
            }
            DaemonCommand::ToggleMute => {
                self.audio_command(Failure::AudioFailed, move || audio::toggle_sink_mute(&sink))
                    .await
            }
            DaemonCommand::SetMicTarget { target } => {
                let Some(dev) = dev_opt else {
                    return self.reply(Err(Failure::NoDevice));
                };
                let headphones = target == "airpods";
                let choice = self.mic_choice.fetch_add(1, Ordering::SeqCst) + 1;
                let is_last = || self.mic_choice.load(Ordering::SeqCst) == choice;
                self.shared.lock().unwrap().pending_mic = Some(headphones);
                self.publish_state();

                let busy = self.audio_lock.clone().lock_owned().await;
                // Several quick clicks become one change, or none.
                tokio::time::sleep(Duration::from_millis(150)).await;
                if !is_last() {
                    return self.reply(Ok(()));
                }
                let (a2dp, mic) = {
                    let s = self.shared.lock().unwrap();
                    let a2dp = s.last_a2dp.get(&s.audio.card_name).cloned();
                    (a2dp, s.last_mic.clone())
                };
                let now = audio_status(&dev.mac).await;
                let stereo_mic = now.stereo_mic;
                // In call mode with a better microphone to offer: change to that one.
                let improvable = headphones && stereo_mic && now.in_mic_profile();
                if now.mic_on_headphones == headphones && !improvable {
                    self.shared.lock().unwrap().pending_mic = None;
                    self.refresh_audio_only().await;
                    self.publish_state();
                    return self.reply(Ok(()));
                }
                let result = keep_playing(tokio::task::spawn_blocking(move || {
                    if headphones && stereo_mic {
                        audio::use_stereo_mic(&dev.mac, a2dp.as_deref())
                    } else if headphones {
                        audio::use_headphone_mic(&dev.mac)
                    } else {
                        audio::use_computer_mic(&dev.mac, a2dp.as_deref(), mic.as_deref())
                    }
                }))
                .await
                .unwrap_or(Err(Failure::MicFailed));
                settle(busy);
                if is_last() {
                    self.shared.lock().unwrap().pending_mic = None;
                }
                self.refresh_audio_only().await;
                self.reply(result)
            }
            DaemonCommand::SetMicVolume { value } => {
                self.audio_command(Failure::MicFailed, move || {
                    audio::set_source_volume(&mic, value)
                })
                .await
            }
            DaemonCommand::ToggleMicMute => {
                self.audio_command(Failure::MicFailed, move || audio::toggle_source_mute(&mic))
                    .await
            }
            DaemonCommand::SetAntiHfp { enabled } => {
                self.audio_command(Failure::AudioFailed, move || {
                    audio::set_autoswitch_headset(!enabled)
                })
                .await
            }
            DaemonCommand::SetAutostart { .. }
            | DaemonCommand::SetHotkeys { .. }
            | DaemonCommand::InstallWindowsDriver
            | DaemonCommand::UninstallWindowsDriver
            | DaemonCommand::InstallWindowsApo
            | DaemonCommand::UninstallWindowsApo => self.reply(Err(Failure::Unsupported)),
        }
    }
}

/// Headphones need a moment between two changes of channel. Without it they can stop
/// answering, and the system falls back to call quality.
pub(super) fn settle(busy: tokio::sync::OwnedMutexGuard<()>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(busy);
    });
}

/// Runs a change that rebuilds the headphones' output. Players pause when their output
/// goes away, even for an instant: whatever was playing goes on afterwards.
pub(super) async fn keep_playing<T>(change: impl std::future::Future<Output = T>) -> T {
    let playing = mpris::get_playing_players().await;
    let result = change.await;
    if !playing.is_empty() {
        tokio::spawn(async move {
            // Some players take a moment to notice.
            for wait in [250, 600] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                let still = mpris::get_playing_players().await;
                let stopped: Vec<String> =
                    playing.iter().filter(|p| !still.contains(p)).cloned().collect();
                mpris::resume_players(&stopped).await;
            }
        });
    }
    result
}
