use super::*;
use podstudio_core::state::{EAR_IN_EAR, EAR_OUT_OF_EAR};
use podstudio_core::{CodecOption, FormFactor, MODE_ANC, MODE_TRANSPARENCY};
use std::os::fd::{AsRawFd, OwnedFd};

const MAC: &str = "AA:BB:CC:DD:EE:03";

fn device(mac: &str, connected: bool) -> BTDevice {
    let mut dev = BTDevice {
        mac: mac.into(),
        name: "Test".into(),
        connected,
        paired: true,
        product_id: "0x2027".into(),
        vendor_id: "004c".into(),
        ..Default::default()
    };
    dev.hydrate_capabilities();
    dev
}

/// A service without BlueZ, IPC or timers, in throwaway directories.
fn service(connected: bool) -> (tokio::runtime::Runtime, Arc<LinuxPodStudioService>) {
    static ENV: std::sync::Once = std::sync::Once::new();
    ENV.call_once(|| {
        let dir = std::env::temp_dir().join(format!("podstudio-test-{}", std::process::id()));
        std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
        std::env::set_var("XDG_RUNTIME_DIR", dir.join("run"));
    });
    let rt = tokio::runtime::Runtime::new().unwrap();
    let cfg = AppConfig {
        notifications: false,
        ..Default::default()
    };
    let svc = LinuxPodStudioService::build(cfg, rt.handle().clone());
    {
        let mut s = svc.shared.lock().unwrap();
        s.devices = vec![device(MAC, connected)];
        // Tests share the directory: don't pick up what another one saved.
        s.keys.clear();
    }
    (rt, svc)
}

/// Fails instead of hanging if `f` deadlocks.
fn within_5s<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("deadlock: no answer within 5 s")
}

fn link(svc: &LinuxPodStudioService) -> OwnedFd {
    svc.aap.lock().unwrap().start_over_socketpair(MAC)
}

fn broadcast(model: &str, case: u8) -> BleProximityEvent {
    BleProximityEvent {
        address: "5A:11:22:33:44:55".into(),
        product_id: 0x2027,
        model_name: model.into(),
        asset_key: "airpods_pro".into(),
        form_factor: FormFactor::InEarPro,
        rssi: -45,
        left: BatteryInfo::from_ble_nibble(9, false),
        right: BatteryInfo::from_ble_nibble(9, false),
        case_bat: BatteryInfo::from_ble_nibble(case, false),
        lid_open: true,
        lid_counter: 1,
        timestamp: 100.0,
        ..Default::default()
    }
}

#[test]
fn joins_shared_headphones_only_with_room() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    s.cfg.connect_on_wear = true;
    let joins = |s: &mut SharedState, hosts: u8, in_call: bool| {
        s.returning = Returning::default();
        let ev = BleProximityEvent { left_in_ear: true, in_use: hosts > 0, hosts, in_call, rssi: -60, ..Default::default() };
        s.should_connect(MAC, &ev)
    };
    assert!(joins(&mut s, 0, false));
    assert!(!joins(&mut s, 1, false), "it would take them from the phone");
    s.apple = true;
    assert!(joins(&mut s, 1, false));
    assert!(!joins(&mut s, 1, true), "in a call");
    assert!(!joins(&mut s, 2, false), "it would push one out");
    s.playing = true;
    assert!(!joins(&mut s, 1, false), "the phone would go quiet");
    s.playing = false;
    s.sent_away = true;
    assert!(!joins(&mut s, 1, false), "the user disconnected them");
}

#[test]
fn waits_for_sound_only_right_after_connecting() {
    let none = AudioStatus::default();
    let calls = AudioStatus { card_name: "bluez_card.AA".into(), ..Default::default() };
    let mut stereo = calls.clone();
    stereo.codecs.push(CodecOption { profile: "a2dp-sink".into(), label: "AAC".into() });
    assert!(waits_for_sound(&none, 0.5) && waits_for_sound(&calls, 9.0));
    assert!(!waits_for_sound(&none, 11.0), "they may never get it");
    assert!(!waits_for_sound(&stereo, 0.0));
    assert!(!waits_for_sound(&none, -5.0), "the clock went back");
}

#[test]
fn playing_brings_them_only_if_worn_and_shared() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    let near = |hosts, ts| BleProximityEvent { address: MAC.into(), hosts, timestamp: ts, ..Default::default() };
    // Anyone can send one that only looks like theirs.
    s.ble_proximity = Some(near(1, now_ts()));
    s.returning.heard(MAC, true, true, now_ts());
    s.apple = true;
    assert_eq!(s.wanted_here(), None);
    s.apple = false;
    s.last_genuine = Some(near(1, now_ts()));
    assert_eq!(s.wanted_here(), None, "not shared");
    s.apple = true;
    assert_eq!(s.wanted_here().as_deref(), Some(MAC));
    s.last_genuine = Some(near(2, now_ts()));
    assert_eq!(s.wanted_here(), None);
    s.last_genuine = Some(near(1, now_ts() - 3600.0));
    assert_eq!(s.wanted_here(), None, "heard long ago");
    s.last_genuine = Some(near(1, now_ts()));
    s.returning.heard(MAC, false, true, now_ts());
    assert_eq!(s.wanted_here(), None, "not worn");
}

#[test]
fn other_programs_never_get_the_heart_rate() {
    let (rt, svc) = service(true);
    svc.shared.lock().unwrap().aap_state.heart.bpm = Some(72);
    assert_eq!(svc.snapshot().aap.heart.bpm, Some(72));
    for cmd in [r#"{"action":"get_state"}"#, r#"{"action":"show_popup"}"#] {
        let out = rt.block_on(svc.answer(cmd));
        assert_eq!(out["ok"], true, "{out}");
        assert!(out["state"]["aap"]["heart"]["bpm"].is_null());
    }
    let out = rt.block_on(svc.answer(r#"{"action":"set_heart_rate","enabled":true}"#));
    assert_eq!(out["ok"], false);
    let mut disk = json!(svc.snapshot());
    hide_heart(&mut disk);
    let disk: StateSnapshot = serde_json::from_value(disk).unwrap();
    assert_eq!(disk.aap.heart, Default::default());
    // A command and an app of different versions understand each other.
    let mut older = json!(svc.snapshot());
    for (part, new) in [("aap", "heart"), ("aap", "sharing"), ("features", "sharing")] {
        older[part].as_object_mut().unwrap().remove(new).unwrap();
    }
    assert!(serde_json::from_value::<StateSnapshot>(older).is_ok());
}

#[test]
fn changing_mode_does_not_deadlock() {
    let (rt, svc) = service(true);
    let _peer = link(&svc);
    let handle = rt.handle().clone();
    let state = within_5s(move || {
        for mode in [MODE_TRANSPARENCY, MODE_ANC] {
            let r = handle.block_on(svc.execute(DaemonCommand::SetMode { mode }));
            assert_eq!(r["ok"], true);
        }
        svc.snapshot()
    });
    assert_eq!(state.aap.listening_mode, Some(MODE_ANC));
    assert!(!state.packet_log.is_empty());
}

#[test]
fn stopping_a_live_link_does_not_deadlock() {
    let (_rt, svc) = service(true);
    for _ in 0..20 {
        let _peer = link(&svc);
        std::thread::sleep(Duration::from_millis(5));
        let s = svc.clone();
        within_5s(move || s.aap.lock().unwrap().stop());
    }
    assert!(!svc.snapshot().aap.aap_connected);
}

#[test]
fn switching_headphones_keeps_each_ones_battery() {
    const OTHER: &str = "AA:BB:CC:00:00:02";
    let (_rt, svc) = service(true);
    svc.shared.lock().unwrap().devices.push(device(OTHER, false));
    svc.shared.lock().unwrap().active_mac = MAC.into();
    let peer = link(&svc);
    // Left 94, right 95, case 66.
    let pkt = [
        4u8, 0, 4, 0, 4, 0, 3, 4, 1, 94, 2, 1, 2, 1, 95, 2, 1, 8, 1, 66, 2, 1,
    ];
    let sent = unsafe { libc::send(peer.as_raw_fd(), pkt.as_ptr().cast(), pkt.len(), 0) };
    assert_eq!(sent, pkt.len() as isize);
    let s = svc.clone();
    within_5s(move || {
        while s.snapshot().aap.case.level != Some(66) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });

    let s = svc.clone();
    within_5s(move || s.switch_to(OTHER));
    let aap = svc.snapshot().aap;
    assert_eq!([aap.left, aap.right, aap.case].map(|b| b.level), [None; 3]);
    assert!(!svc.shared.lock().unwrap().cfg.case_battery_cache.contains_key(OTHER));

    let s = svc.clone();
    within_5s(move || s.switch_to(MAC));
    let aap = svc.snapshot().aap;
    assert_eq!(
        [aap.left, aap.right, aap.case].map(|b| (b.level, b.cached)),
        [(Some(94), true), (Some(95), true), (Some(66), true)]
    );
}

#[test]
fn link_lost_while_changing_settings() {
    let (rt, svc) = service(true);
    let peer = link(&svc);
    let handle = rt.handle().clone();
    within_5s(move || {
        drop(peer);
        for i in 0..200 {
            let enabled = i % 2 == 0;
            handle.block_on(svc.execute(DaemonCommand::SetConversation { enabled }));
        }
    });
}

#[test]
fn failures_carry_a_reason() {
    let (rt, svc) = service(true);
    let r = rt.block_on(svc.execute(DaemonCommand::SetMode { mode: MODE_ANC }));
    assert_eq!(r["ok"], false);
    assert_eq!(r["code"], "not_ready");
    assert!(r["error"].is_string());
}

#[test]
fn opening_the_case_while_connected_shows_the_popup_once() {
    let (_rt, svc) = service(true);
    let mut rx = svc.events.subscribe();
    let mut popups = move || {
        let mut n = 0;
        while let Ok(ev) = rx.try_recv() {
            if let PodStudioEvent::OpenLidPopup(ev) = ev {
                assert!(ev.connected);
                n += 1;
            }
        }
        n
    };
    let closed = AAPState::default();
    let open = AAPState {
        case: BatteryInfo::from_ble_nibble(6, false),
        ..Default::default()
    };

    svc.on_aap_state(open.clone());
    assert_eq!(popups(), 1);
    // More reports with the lid still open, and a quick close and open.
    svc.on_aap_state(open.clone());
    svc.on_aap_state(closed.clone());
    svc.on_aap_state(open.clone());
    assert_eq!(popups(), 0);

    // Right after connecting from the app there's no need for it.
    svc.on_aap_state(closed);
    {
        let mut s = svc.shared.lock().unwrap();
        s.lid_detector.last_trigger_ts = 0.0;
        s.popup_quiet_until = now_ts() + 20.0;
    }
    svc.on_aap_state(open);
    assert_eq!(popups(), 0);
}

#[test]
fn connecting_by_themselves_shows_the_popup() {
    let (_rt, svc) = service(true);
    let mut rx = svc.events.subscribe();
    let (none, case) = (BatteryInfo::default(), BatteryInfo::from_percent(40, false));
    svc.shared.lock().unwrap().take_battery(MAC, [&none, &none, &case], [true; 3]);
    svc.shared.lock().unwrap().popup_due_until = now_ts() + 20.0;
    // They were away before: later reports mustn't bring it back.
    svc.shared.lock().unwrap().seen_disconnected = true;

    // Linked, but no levels yet.
    svc.on_aap_state(AAPState::default());
    let buds = AAPState {
        left: BatteryInfo::from_ble_nibble(9, false),
        ..Default::default()
    };
    svc.on_aap_state(buds.clone());
    svc.on_aap_state(buds);
    let mut shown = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let PodStudioEvent::OpenLidPopup(ev) = ev {
            shown.push(ev);
        }
    }
    assert_eq!(shown.len(), 1);
    assert!(shown[0].connected);
    assert_eq!(shown[0].case_bat.level, Some(40));
}

#[test]
fn music_comes_back_after_the_microphone_unless_an_earbud_is_out() {
    let (_rt, svc) = service(true);
    let ears = |secondary_ear, mic_in_use| AAPState {
        aap_connected: true,
        ear_data_received: true,
        primary_ear: EAR_IN_EAR,
        secondary_ear,
        mic_in_use,
        ..Default::default()
    };
    let mut s = svc.shared.lock().unwrap();
    s.in_ear_on_mic = 2;
    s.mic_paused = vec!["music".into()];

    s.aap_state = ears(EAR_IN_EAR, true);
    assert!(s.take_mic_paused().is_empty());
    s.aap_state = ears(EAR_IN_EAR, false);
    assert_eq!(s.take_mic_paused(), ["music"]);

    s.mic_paused = vec!["music".into()];
    s.aap_state = ears(EAR_OUT_OF_EAR, false);
    assert!(s.take_mic_paused().is_empty());
    assert_eq!(s.paused_players, ["music"]);
}

#[test]
fn microphone_choice_holds_while_the_system_changes() {
    let (_rt, svc) = service(true);
    svc.shared.lock().unwrap().audio.volume_pct = 60;
    svc.shared.lock().unwrap().pending_mic = Some(true);
    // Half-way: the old output is gone and there's no volume to read.
    svc.shared.lock().unwrap().set_audio(AudioStatus::default());
    svc.on_aap_state(AAPState::default());
    let audio = svc.snapshot().audio;
    assert!(audio.mic_on_headphones);
    assert_eq!(audio.volume_pct, 60);
}

#[test]
fn strangers_headphones_are_ignored() {
    let (_rt, svc) = service(false);
    let mut events = svc.subscribe();
    svc.on_ble_proximity(broadcast("AirPods Max", 3));
    assert!(events.try_recv().is_err());
    assert_eq!(svc.snapshot().aap.case.level, None);
}

#[test]
fn own_case_opens_the_popup_and_updates_battery() {
    let (_rt, svc) = service(false);
    let mut events = svc.subscribe();
    svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
    let Ok(PodStudioEvent::OpenLidPopup(ev)) = events.try_recv() else {
        panic!("expected the pop-up");
    };
    assert_eq!(ev.address, MAC, "must connect to the paired address");
    let case = svc.snapshot().aap.case;
    assert_eq!((case.level, case.cached), (Some(80), true));
}

#[test]
fn notices_headphones_connected_without_stereo() {
    let mut audio = AudioStatus::default();
    assert!(lacks_output(&audio) && !lacks_stereo(&audio), "no card at all");
    audio.card_name = "bluez_card.X".into();
    assert!(!lacks_output(&audio));
    audio.active_profile = "headset-head-unit".into();
    assert!(lacks_stereo(&audio));
    // Using the headphone microphone on purpose is fine.
    audio.codecs.push(podstudio_core::state::CodecOption {
        profile: "a2dp-sink".into(),
        label: "AAC".into(),
    });
    assert!(!lacks_stereo(&audio));
}

#[test]
fn repeated_broadcasts_do_not_rewrite_config() {
    let (_rt, svc) = service(false);
    svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
    let mut events = svc.subscribe();
    for _ in 0..50 {
        svc.on_ble_proximity(broadcast("AirPods Pro 3", 8));
    }
    assert!(events.try_recv().is_err(), "nothing changed, nothing to publish");
}

/// A broadcast from the headphones whose keys we have, or from someone else's.
fn sealed_broadcast(mine: bool, case: u8) -> BleProximityEvent {
    use podstudio_core::proximity::testing;
    BleProximityEvent {
        address: if mine { testing::ADDRESS } else { "5A:11:22:33:44:55" }.into(),
        sealed: Some(testing::seal(87, 64, case)),
        main_is_left: true,
        ..broadcast("AirPods Pro 3", case / 10)
    }
}

fn with_keys(svc: &LinuxPodStudioService) {
    // Not through `on_keys`: tests run at once and would all write the same file.
    svc.shared.lock().unwrap().keys.insert(MAC.into(), podstudio_core::proximity::testing::keys());
}

#[test]
fn keys_give_exact_levels_and_rule_out_strangers() {
    let (_rt, svc) = service(false);
    with_keys(&svc);
    svc.on_ble_proximity(sealed_broadcast(false, 35));
    assert_eq!(svc.snapshot().aap.case.level, None, "same model, someone else's");

    svc.on_ble_proximity(sealed_broadcast(true, 74));
    let aap = svc.snapshot().aap;
    let levels = [aap.left, aap.right, aap.case].map(|b| b.level);
    assert_eq!(levels, [Some(87), Some(64), Some(74)]);
}

/// The case at 11%, charged since, opened again: the old level must not stay.
#[test]
fn an_old_case_level_is_replaced_and_dated() {
    let (_rt, svc) = service(false);
    svc.shared.lock().unwrap().last_battery.insert(
        MAC.into(),
        [Reading::default(), Reading::default(), Reading {
            info: BatteryInfo::from_percent(11, false),
            ts: 1000.0,
        }],
    );
    let case = svc.snapshot().aap.case;
    assert_eq!((case.level, case.cached, case.seen_ts), (Some(11), true, Some(1000.0)));

    // Rough, but it agrees: the exact level stays, seen just now.
    svc.on_ble_proximity(broadcast("AirPods Pro 3", 1));
    let case = svc.snapshot().aap.case;
    assert_eq!(case.level, Some(11));
    assert!(case.seen_ts.unwrap() > 1000.0);

    svc.on_ble_proximity(broadcast("AirPods Pro 3", 9));
    assert_eq!(svc.snapshot().aap.case.level, Some(90));
}

/// What a broadcast from the ears leads to.
fn worn(s: &mut SharedState, rssi: i16, hosts: u8, plays: bool) -> bool {
    let ev = BleProximityEvent {
        left_in_ear: true, in_use: hosts > 0, hosts, plays, rssi, ..Default::default()
    };
    s.should_connect(MAC, &ev)
}

#[test]
fn connects_when_put_on_with_nothing_else_using_them() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    s.on_left(MAC, Some(Left::Gone));
    assert!(!worn(&mut s, -60, 0, false), "another device took them");
    assert!(!s.should_connect(MAC, &BleProximityEvent { rssi: -60, ..Default::default() }));
    assert!(!worn(&mut s, -60, 1, false), "a phone has them");
    s.cfg.connect_on_wear = false;
    assert!(!worn(&mut s, -60, 0, false));
    s.cfg.connect_on_wear = true;
    assert!(worn(&mut s, -60, 0, false));
    assert!(!worn(&mut s, -60, 0, false), "already trying");
}

#[test]
fn walking_back_in_with_them_on_connects_once_near() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    s.on_left(MAC, Some(Left::Lost));
    assert!(!worn(&mut s, -92, 0, false), "at the door");
    assert!(worn(&mut s, -70, 0, false), "at the desk");
}

#[test]
fn walking_back_in_leaves_the_phone_its_music() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    s.apple = true;
    s.on_left(MAC, Some(Left::Lost));
    assert!(!worn(&mut s, -60, 1, true));
    assert!(worn(&mut s, -60, 1, false), "the music stopped");
}

/// They were here for a while, and the next broadcast comes once whoever took them is done.
fn taken(s: &mut SharedState, in_turns: bool, why: Option<Left>) {
    s.apple = true;
    s.returning.arrived(MAC, now_ts() - 600.0);
    s.in_turns = in_turns;
    s.on_left(MAC, why);
}

#[test]
fn a_computer_with_windows_keeps_what_it_took() {
    // Before BlueZ 5.82 there's no reason.
    for why in [Some(Left::Gone), None] {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        taken(&mut s, false, why);
        assert!(!worn(&mut s, -50, 1, false), "{why:?}");
        // Taken off and put on again, they're still its.
        s.should_connect(MAC, &BleProximityEvent { in_use: true, hosts: 1, rssi: -50, ..Default::default() });
        assert!(!worn(&mut s, -50, 1, false), "{why:?}");
        assert!(worn(&mut s, -50, 0, false), "it let go of them");
    }
}

#[test]
fn the_phone_still_shares_what_it_took() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    taken(&mut s, true, Some(Left::Gone));
    assert!(worn(&mut s, -50, 1, false));
    // After a computer with Windows, as soon as the phone shows up again.
    taken(&mut s, false, Some(Left::Gone));
    assert!(!worn(&mut s, -50, 1, false));
    s.returning.shared(MAC);
    assert!(!s.returning.has_rival(MAC));
}

#[test]
fn out_of_reach_nobody_took_them() {
    for order in [[Some(Left::Lost), None], [None, Some(Left::Lost)]] {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        taken(&mut s, false, order[0]);
        s.on_left(MAC, order[1]);
        assert!(worn(&mut s, -50, 1, false), "{order:?}");
    }
}

/// Music on them, until they go out of reach and the system pauses it.
fn walked_away(s: &mut SharedState, at: f64) {
    s.audio.is_default_sink = true;
    s.on_players(&["spotify".into()], at - 60.0);
    s.on_lost_sound(at);
    s.audio = AudioStatus::default();
    s.on_players(&[], at + 0.5);
}

fn back_on(s: &mut SharedState) {
    s.audio.is_default_sink = true;
    s.aap_state.ear_data_received = true;
    s.aap_state.primary_ear = podstudio_core::state::EAR_IN_EAR;
}

#[test]
fn music_cut_by_walking_away_goes_on_when_back() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    walked_away(&mut s, 1000.0);
    assert!(s.take_interrupted(1001.0).is_empty(), "not on the speakers");
    back_on(&mut s);
    assert_eq!(s.take_interrupted(1120.0), ["spotify"]);
    assert!(s.take_interrupted(1121.0).is_empty(), "once");

    walked_away(&mut s, 2000.0);
    back_on(&mut s);
    assert!(s.take_interrupted(2400.0).is_empty(), "too long ago");

    walked_away(&mut s, 3000.0);
    back_on(&mut s);
    s.aap_state.sharing.busy = true;
    assert!(s.take_interrupted(3060.0).is_empty(), "the phone plays on them");
    s.aap_state.sharing.busy = false;
    assert!(s.take_interrupted(3070.0).is_empty(), "and it isn't kept for later");
}

#[test]
fn coming_back_does_not_take_them_from_the_phone() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    walked_away(&mut s, 1000.0);
    back_on(&mut s);
    s.aap_state.sharing.elsewhere = true;
    assert!(s.take_interrupted(1030.0).is_empty(), "used with the phone meanwhile");
    s.aap_state.sharing.elsewhere = false;
    assert!(s.take_interrupted(1031.0).is_empty(), "and it isn't kept for later");
}

#[test]
fn nothing_goes_on_at_the_edge_of_their_reach() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    s.active_mac = MAC.into();
    let heard = |rssi, timestamp| {
        Some(BleProximityEvent { address: MAC.into(), rssi, timestamp, ..Default::default() })
    };
    walked_away(&mut s, 1000.0);
    back_on(&mut s);
    s.ble_proximity = heard(-84, 1003.0);
    assert!(s.take_interrupted(1004.0).is_empty());
    s.ble_proximity = heard(-60, 1015.0);
    assert_eq!(s.take_interrupted(1016.0), ["spotify"], "closer");

    walked_away(&mut s, 2000.0);
    back_on(&mut s);
    s.ble_proximity = heard(-84, 2003.0);
    assert!(s.take_interrupted(2032.0).is_empty());
    assert_eq!(s.take_interrupted(2034.0), ["spotify"], "it holds");
}

#[test]
fn nothing_starts_that_was_not_cut() {
    let (_rt, svc) = service(false);
    let mut s = svc.shared.lock().unwrap();
    // Paused by the user a while before.
    s.audio.is_default_sink = true;
    s.on_players(&["spotify".into()], 900.0);
    s.on_players(&[], 950.0);
    s.on_lost_sound(1000.0);
    back_on(&mut s);
    assert!(s.take_interrupted(1010.0).is_empty());
    // Moved to the speakers before leaving.
    s.on_players(&["spotify".into()], 1100.0);
    s.audio.is_default_sink = false;
    s.on_players(&["spotify".into()], 1200.0);
    s.on_lost_sound(1300.0);
    s.on_players(&[], 1301.0);
    back_on(&mut s);
    assert!(s.take_interrupted(1310.0).is_empty());
    // It went on through the speakers, and the user paused it there.
    walked_away(&mut s, 2000.0);
    s.on_players(&["spotify".into()], 2010.0);
    s.on_players(&[], 2020.0);
    back_on(&mut s);
    assert!(s.take_interrupted(2030.0).is_empty());
}

#[test]
fn disconnected_by_hand_they_stay_away() {
    for (why, apple) in [(Left::Dismissed, true), (Left::Dismissed, false)] {
        let (_rt, svc) = service(false);
        let mut s = svc.shared.lock().unwrap();
        s.apple = apple;
        s.on_left(MAC, Some(why));
        // The change of state comes later, and says nothing about why.
        s.on_left(MAC, None);
        assert!(!worn(&mut s, -50, 0, false));
        assert!(!worn(&mut s, -50, 1, false));
    }
}

#[test]
fn waking_up_brings_them_back() {
    for order in [[true, false], [false, true]] {
        let (_rt, svc) = service(true);
        let mut s = svc.shared.lock().unwrap();
        s.returning.arrived(MAC, now_ts());
        s.on_sleep(true);
        for wakes in order {
            if wakes {
                s.on_sleep(false);
            } else {
                s.devices[0].connected = false;
                s.on_left(MAC, Some(Left::Dismissed));
            }
        }
        assert!(!s.sent_away);
        assert!(worn(&mut s, -60, 0, false), "{order:?}");
    }
}

#[test]
fn a_copied_address_is_not_proof() {
    let (_rt, svc) = service(false);
    with_keys(&svc);
    let copied = BleProximityEvent { address: MAC.into(), ..sealed_broadcast(true, 74) };
    let s = svc.shared.lock().unwrap();
    assert!(!s.broadcast_owner(&copied).unwrap().1);
    assert!(s.broadcast_owner(&sealed_broadcast(true, 74)).unwrap().1);
    assert!(s.broadcast_owner(&sealed_broadcast(false, 74)).is_none());
}

#[test]
fn warns_about_a_low_case_once() {
    let (_rt, svc) = service(true);
    let mut s = svc.shared.lock().unwrap();
    s.cfg.notifications = true;
    let at = |level| BatteryInfo::from_percent(level, false);
    assert_eq!(s.low_case(&at(50)), None);
    assert_eq!(s.low_case(&at(20)), Some(20));
    assert_eq!(s.low_case(&at(12)), None);
    assert_eq!(s.low_case(&BatteryInfo::default()), None);
    assert_eq!(s.low_case(&BatteryInfo::from_percent(15, true)), None);
    assert_eq!(s.low_case(&at(15)), Some(15), "again after charging");
}

#[test]
fn keys_are_stored_for_this_user_only() {
    let (_rt, svc) = service(false);
    svc.on_keys(MAC, podstudio_core::proximity::testing::keys());
    let file = config::config_dir().join("keys.json");
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(keys::load().get(MAC), Some(&podstudio_core::proximity::testing::keys()));
    let shown = serde_json::to_string(&svc.snapshot()).unwrap();
    assert!(!shown.contains("5a5a5a5a"));
}
