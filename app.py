#!/usr/bin/env python3
"""PodStudio — Minimal macOS Control Center-style AirPods popover for Linux."""

from __future__ import annotations

import argparse
import array
import json
import math
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path
from typing import Optional

APP_DIR = Path(__file__).resolve().parent
if str(APP_DIR) not in sys.path:
    sys.path.insert(0, str(APP_DIR))

from aap import (
    AAPState,
    LISTENING_MODE_NAMES,
    MIC_AUTO,
    MIC_LEFT,
    MIC_RIGHT,
    MODE_ADAPTIVE,
    MODE_ANC,
    MODE_BIT,
    MODE_OFF,
    MODE_TRANSPARENCY,
)
import system as sysmod
from system import send_ipc

MODE_OPTIONS = [
    (MODE_OFF, "Off"),
    (MODE_ANC, "ANC"),
    (MODE_TRANSPARENCY, "Transparency"),
    (MODE_ADAPTIVE, "Adaptive"),
]


def _read_live_state() -> Optional[dict]:
    try:
        if sysmod.STATE_FILE.exists():
            data = json.loads(sysmod.STATE_FILE.read_text())
            if time.time() - float(data.get("timestamp", 0)) < 15.0:
                return data
    except Exception:
        pass
    return None


def _fmt_ago(ts: float) -> str:
    if not ts:
        return ""
    mins = int(max(0, time.time() - ts) // 60)
    if mins < 1:
        return "just now"
    if mins < 60:
        return f"{mins}m ago"
    hrs = mins // 60
    return f"{hrs}h ago"


def _read_running_pid() -> Optional[int]:
    try:
        pid = int(sysmod.POPOVER_PID_FILE.read_text().strip())
        os.kill(pid, 0)
        return pid
    except Exception:
        try:
            sysmod.POPOVER_PID_FILE.unlink(missing_ok=True)
        except Exception:
            pass
        return None


def cli_toggle() -> int:
    pid = _read_running_pid()
    if pid is not None:
        try:
            os.kill(pid, signal.SIGTERM)
            return 0
        except OSError:
            pass
    subprocess.Popen(
        [str(APP_DIR / "run.sh")],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        stdin=subprocess.DEVNULL,
        start_new_session=True,
    )
    return 0


def cli_quick_connect(target_mac: Optional[str]) -> int:
    live = _read_live_state()
    if live and live.get("device"):
        dev = sysmod.BTDevice.from_dict(live["device"])
        action = "disconnect" if dev.connected else "connect"
        resp = send_ipc({"action": action, "mac": target_mac or dev.mac}, timeout=16.0)
        if resp is not None:
            sysmod.notify(
                dev.display_name,
                "Disconnected" if action == "disconnect" else ("Connected" if resp.get("ok") else resp.get("error", "Failed")),
            )
            return 0 if resp.get("ok") else 1

    dev = sysmod.pick_device(sysmod.list_paired_devices(), target_mac)
    if dev is None:
        sysmod.notify("PodStudio", "No paired AirPods found.")
        return 1
    if dev.connected:
        sysmod.disconnect_device(dev.mac)
        sysmod.notify(dev.display_name, "Disconnected")
    else:
        ok, msg = sysmod.connect_device(dev.mac)
        if ok:
            au = sysmod.get_audio_status(dev.mac)
            if au.sink_name:
                sysmod.set_default_sink(au.sink_name)
            sysmod.notify(dev.display_name, f"Connected · {au.codec_label}")
        else:
            sysmod.notify(dev.display_name, msg)
    return 0


def cli_cycle_mode() -> int:
    resp = send_ipc({"action": "cycle_mode"}, timeout=3.0)
    return 0 if (resp and resp.get("ok")) else 1


def cli_status(target_mac: Optional[str]) -> int:
    live = _read_live_state()
    if live and live.get("device"):
        dev = sysmod.BTDevice.from_dict(live["device"])
        au = sysmod.AudioStatus.from_dict(live.get("audio", {}))
        aap = AAPState.from_dict(live.get("aap", {}))
        cfg = live.get("config", {})
    else:
        dev = sysmod.pick_device(sysmod.list_paired_devices(), target_mac)
        if dev is None:
            print(json.dumps({"text": "󰋋", "tooltip": "No paired AirPods", "class": "disconnected"}))
            return 0
        au = sysmod.get_audio_status(dev.mac) if dev.connected else sysmod.AudioStatus()
        aap = AAPState()
        cfg = sysmod.load_config()

    if dev.connected:
        min_bat = aap.min_bud_battery
        text = f"󰋋 {min_bat}%" if min_bat is not None else f"󰋋 {au.codec_label}"
        lines = [f"{dev.display_name} ({dev.model_label})"]
        if aap.aap_connected:
            bp = []
            if aap.left.available:
                bp.append(f"L {aap.left.level}%{'⚡' if aap.left.charging else ''}")
            if aap.right.available:
                bp.append(f"R {aap.right.level}%{'⚡' if aap.right.charging else ''}")
            if aap.case.available:
                bp.append(f"Case {aap.case.level}%{'⚡' if aap.case.charging else ''}")
            else:
                cached = cfg.get("case_battery_cache", {}).get(dev.mac)
                if cached and "level" in cached:
                    bp.append(f"Case ~{cached['level']}%")
            if bp:
                lines.append(" · ".join(bp))
            if aap.listening_mode in LISTENING_MODE_NAMES:
                lines.append(f"Mode: {LISTENING_MODE_NAMES[aap.listening_mode]}")
        mic_lbl = "AirPods Mic" if au.in_mic_profile else "Laptop Mic"
        lines.append(f"{au.codec_label} · {au.volume_pct}% · {mic_lbl}")
        lines.append("L-Click: panel · M-Click: ANC · R-Click: disconnect")
        payload = {"text": text, "tooltip": "\n".join(lines), "class": "connected"}
    else:
        payload = {
            "text": "󰋋",
            "tooltip": f"{dev.display_name} (disconnected)\nL-Click: panel · R-Click: connect",
            "class": "disconnected",
        }
    print(json.dumps(payload, ensure_ascii=False))
    return 0


def run_gui(initial_mac: Optional[str] = None) -> int:
    sysmod.RUNTIME_DIR.mkdir(parents=True, exist_ok=True)
    old_pid = _read_running_pid()
    if old_pid is not None and old_pid != os.getpid():
        try:
            os.kill(old_pid, signal.SIGTERM)
        except OSError:
            pass
    try:
        sysmod.POPOVER_PID_FILE.write_text(str(os.getpid()))
    except OSError:
        pass

    import gi

    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gdk, GLib, Gtk, Pango

    use_layer_shell = False
    try:
        gi.require_version("Gtk4LayerShell", "1.0")
        from gi.repository import Gtk4LayerShell

        use_layer_shell = Gtk4LayerShell.is_supported()
    except Exception:
        use_layer_shell = False

    from widgets import AirPodsHeroStrip, BatteryCapsule, MicLevelBar, ModeGlyph

    class MacPodsPopover(Adw.ApplicationWindow):
        def __init__(self, app: Adw.Application) -> None:
            super().__init__(application=app, title="PodStudio")
            self.add_css_class("mac-popover")
            self.set_resizable(False)
            self.set_default_size(340, -1)

            if use_layer_shell:
                Gtk4LayerShell.init_for_window(self)
                Gtk4LayerShell.set_namespace(self, "podstudio")
                Gtk4LayerShell.set_layer(self, Gtk4LayerShell.Layer.OVERLAY)
                Gtk4LayerShell.set_anchor(self, Gtk4LayerShell.Edge.TOP, True)
                Gtk4LayerShell.set_anchor(self, Gtk4LayerShell.Edge.RIGHT, True)
                Gtk4LayerShell.set_margin(self, Gtk4LayerShell.Edge.TOP, 8)
                Gtk4LayerShell.set_margin(self, Gtk4LayerShell.Edge.RIGHT, 10)
                Gtk4LayerShell.set_keyboard_mode(self, Gtk4LayerShell.KeyboardMode.ON_DEMAND)

            self._cfg = sysmod.load_config()
            self._devices: list[sysmod.BTDevice] = []
            self._selected_mac: Optional[str] = initial_mac.upper() if initial_mac else None
            self._audio = sysmod.AudioStatus()
            self._aap = AAPState()
            self._packet_log: list[str] = []
            self._updating_ui = False
            self._busy = False
            self._backend = "rust"
            self._show_diag = False
            self._daemon_available = False
            self._vol_timer: Optional[int] = None
            self._mic_timer: Optional[int] = None
            self._anc_timer: Optional[int] = None
            self._chime_timer: Optional[int] = None

            # Live mic level meter state
            self._meter_proc: Optional[subprocess.Popen] = None
            self._meter_stop = threading.Event()
            self._meter_source: str = ""
            self._meter_level: float = 0.0
            self._testing_mic = False

            key_ctrl = Gtk.EventControllerKey()
            key_ctrl.connect("key-pressed", self._on_key_pressed)
            self.add_controller(key_ctrl)

            self._build_ui()
            self._refresh_from_daemon()
            self._poll_timer = GLib.timeout_add(1500, self._poll_tick)

        def _on_key_pressed(self, _ctrl, keyval: int, _keycode: int, _state) -> bool:
            if keyval == Gdk.KEY_Escape:
                if self._stack.get_visible_child_name() == "settings":
                    self._stack.set_visible_child_name("main")
                    return True
                self._quit_clean()
                return True
            return False

        def _make_sep(self) -> Gtk.Separator:
            s = Gtk.Separator(orientation=Gtk.Orientation.HORIZONTAL)
            s.add_css_class("mac-sep")
            return s

        def _build_ui(self) -> None:
            clamp = Adw.Clamp()
            clamp.set_maximum_size(348)
            clamp.set_tightening_threshold(348)
            surface = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
            surface.add_css_class("popover-surface")
            surface.set_size_request(332, -1)
            clamp.set_child(surface)
            self.set_content(clamp)

            self._stack = Gtk.Stack()
            self._stack.set_transition_type(Gtk.StackTransitionType.SLIDE_LEFT_RIGHT)
            self._stack.set_transition_duration(180)
            self._stack.set_hhomogeneous(True)
            self._stack.set_vhomogeneous(False)
            surface.append(self._stack)

            self._stack.add_named(self._build_main_view(), "main")
            self._stack.add_named(self._build_settings_view(), "settings")
            self._stack.set_visible_child_name("main")

        def _build_main_view(self) -> Gtk.Box:
            root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)

            # 1. Clean header + animated AirPods Pro showcase + battery strip
            hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)

            tcol = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
            tcol.set_hexpand(True)
            tcol.set_valign(Gtk.Align.CENTER)

            nrow = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=3)
            self._title_lbl = Gtk.Label(label="AirPods")
            self._title_lbl.add_css_class("mac-title")
            self._title_lbl.set_xalign(0)
            self._title_lbl.set_ellipsize(Pango.EllipsizeMode.END)
            nrow.append(self._title_lbl)

            self._switcher_btn = Gtk.MenuButton()
            self._switcher_btn.set_icon_name("pan-down-symbolic")
            self._switcher_btn.add_css_class("mac-switcher")
            self._switcher_btn.set_tooltip_text("Switch device")
            self._switcher_pop = Gtk.Popover()
            self._switcher_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2)
            for m in ("top", "bottom", "start", "end"):
                getattr(self._switcher_box, f"set_margin_{m}")(4)
            self._switcher_pop.set_child(self._switcher_box)
            self._switcher_btn.set_popover(self._switcher_pop)
            self._switcher_btn.set_visible(False)
            nrow.append(self._switcher_btn)
            tcol.append(nrow)

            self._sub_lbl = Gtk.Label(label="Checking…")
            self._sub_lbl.add_css_class("mac-subtitle")
            self._sub_lbl.set_xalign(0)
            tcol.append(self._sub_lbl)
            hdr.append(tcol)

            self._action_btn = Gtk.Button(label="Connect")
            self._action_btn.add_css_class("mac-action-btn")
            self._action_btn.add_css_class("primary")
            self._action_btn.set_valign(Gtk.Align.CENTER)
            self._action_btn.connect("clicked", self._on_connect_clicked)
            hdr.append(self._action_btn)
            root.append(hdr)

            # Animated porcelain AirPods Pro + Case visual
            self._hero = AirPodsHeroStrip()
            root.append(self._hero)

            # Inline battery strip (L · Case · R — centered under each piece!)
            bat_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            bat_row.set_homogeneous(True)
            bat_row.set_margin_top(0)
            self._cap_left, self._val_left, box_l = self._make_bat_item("L")
            self._cap_case, self._val_case, box_c = self._make_bat_item("Case")
            self._cap_right, self._val_right, box_r = self._make_bat_item("R")
            self._case_box = box_c
            bat_row.append(box_l)
            bat_row.append(box_c)
            bat_row.append(box_r)
            root.append(bat_row)

            self._notice_lbl = Gtk.Label(label="")
            self._notice_lbl.add_css_class("mac-notice")
            self._notice_lbl.set_wrap(True)
            self._notice_lbl.set_max_width_chars(38)
            self._notice_lbl.set_xalign(0)
            self._notice_lbl.set_visible(False)
            root.append(self._notice_lbl)

            # 2. Noise Control module
            nc_mod = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)
            nc_mod.add_css_class("mac-module")
            nc_hdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            nt = Gtk.Label(label="Noise Control")
            nt.add_css_class("mac-section")
            nt.set_hexpand(True)
            nt.set_xalign(0)
            self._nc_val = Gtk.Label(label="—")
            self._nc_val.add_css_class("mac-section-value")
            nc_hdr.append(nt)
            nc_hdr.append(self._nc_val)
            nc_mod.append(nc_hdr)

            tiles = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
            tiles.set_homogeneous(True)
            self._mode_buttons: dict[int, Gtk.Button] = {}
            self._mode_glyphs: dict[int, ModeGlyph] = {}
            self._mode_labels: dict[int, Gtk.Label] = {}
            for mode_id, label in MODE_OPTIONS:
                col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
                col.set_halign(Gtk.Align.CENTER)
                btn = Gtk.Button()
                btn.add_css_class("mac-mode-circle")
                btn.set_halign(Gtk.Align.CENTER)
                glyph = ModeGlyph(mode_id, 20)
                btn.set_child(glyph)
                btn.connect("clicked", self._on_mode_clicked, mode_id)
                lbl = Gtk.Label(label=label)
                lbl.add_css_class("mac-mode-label")
                col.append(btn)
                col.append(lbl)
                tiles.append(col)
                self._mode_buttons[mode_id] = btn
                self._mode_glyphs[mode_id] = glyph
                self._mode_labels[mode_id] = lbl
            nc_mod.append(tiles)

            self._adapt_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
            ah = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            al = Gtk.Label(label="Adaptive Level")
            al.add_css_class("mac-subtitle")
            al.set_hexpand(True)
            al.set_xalign(0)
            self._adapt_val = Gtk.Label(label="50%")
            self._adapt_val.add_css_class("mac-subtitle")
            ah.append(al)
            ah.append(self._adapt_val)
            self._adapt_box.append(ah)
            self._adapt_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
            self._adapt_scale.add_css_class("mac-thin")
            self._adapt_scale.set_draw_value(False)
            self._adapt_scale.connect("value-changed", self._on_adaptive_changed)
            self._adapt_box.append(self._adapt_scale)
            self._adapt_box.set_visible(False)
            nc_mod.append(self._adapt_box)
            root.append(nc_mod)

            # 3. Sound module (white capsule slider)
            snd_mod = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=7)
            snd_mod.add_css_class("mac-module")
            vh = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            vt = Gtk.Label(label="Sound")
            vt.add_css_class("mac-section")
            vt.set_hexpand(True)
            vt.set_xalign(0)
            self._vol_val = Gtk.Label(label="—")
            self._vol_val.add_css_class("mac-section-value")
            vh.append(vt)
            vh.append(self._vol_val)
            snd_mod.append(vh)

            vol_overlay = Gtk.Overlay()
            self._vol_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
            self._vol_scale.add_css_class("mac-volume")
            self._vol_scale.set_draw_value(False)
            self._vol_scale.set_hexpand(True)
            self._vol_scale.connect("value-changed", self._on_volume_changed)
            vol_overlay.set_child(self._vol_scale)

            self._vol_icon = Gtk.Image.new_from_icon_name("audio-volume-medium-symbolic")
            self._vol_icon.set_pixel_size(13)
            self._vol_icon.set_halign(Gtk.Align.START)
            self._vol_icon.set_valign(Gtk.Align.CENTER)
            self._vol_icon.set_margin_start(8)
            self._vol_icon.set_can_target(False)
            self._vol_icon.add_css_class("vol-overlay-icon")
            vol_overlay.add_overlay(self._vol_icon)
            snd_mod.append(vol_overlay)

            self._default_btn = Gtk.Button(label="Use as Audio Output")
            self._default_btn.add_css_class("mac-action-btn")
            self._default_btn.connect("clicked", lambda _: self._send_async({"action": "set_default_sink"}))
            self._default_btn.set_visible(False)
            snd_mod.append(self._default_btn)
            root.append(snd_mod)

            # 4. Microphone + Live Test module
            mic_mod = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
            mic_mod.add_css_class("mac-module")

            mic_top = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            ml = Gtk.Label(label="Microphone")
            ml.add_css_class("mac-section")
            ml.set_hexpand(True)
            ml.set_xalign(0)
            mic_top.append(ml)

            mseg = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=2)
            mseg.add_css_class("mac-seg")
            self._mic_laptop_btn = Gtk.Button(label="Laptop")
            self._mic_laptop_btn.add_css_class("mac-seg-btn")
            self._mic_laptop_btn.connect("clicked", lambda _: self._on_mic_target("laptop"))
            self._mic_pods_btn = Gtk.Button(label="AirPods")
            self._mic_pods_btn.add_css_class("mac-seg-btn")
            self._mic_pods_btn.connect("clicked", lambda _: self._on_mic_target("airpods"))
            mseg.append(self._mic_laptop_btn)
            mseg.append(self._mic_pods_btn)
            mic_top.append(mseg)

            self._mic_mute_btn = Gtk.Button(icon_name="audio-input-microphone-symbolic")
            self._mic_mute_btn.add_css_class("mac-icon-circle")
            self._mic_mute_btn.set_tooltip_text("Mute / unmute microphone")
            self._mic_mute_btn.connect("clicked", self._on_mic_mute)
            mic_top.append(self._mic_mute_btn)
            mic_mod.append(mic_top)

            # Live input level meter + Test 3s button
            meter_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            self._mic_meter = MicLevelBar()
            self._mic_meter.set_valign(Gtk.Align.CENTER)
            meter_row.append(self._mic_meter)

            self._mic_test_btn = Gtk.Button(label="Test 3s")
            self._mic_test_btn.add_css_class("mac-action-btn")
            self._mic_test_btn.set_tooltip_text("Pause media, record 3 seconds, play back, then resume")
            self._mic_test_btn.connect("clicked", self._on_mic_test_clicked)
            meter_row.append(self._mic_test_btn)
            mic_mod.append(meter_row)

            self._mic_hint = Gtk.Label(label="Some apps (e.g. Spotify) may need reopen after A2DP↔HFP switch.")
            self._mic_hint.add_css_class("mac-subtitle")
            self._mic_hint.set_wrap(True)
            self._mic_hint.set_max_width_chars(38)
            self._mic_hint.set_xalign(0)
            self._mic_hint.set_visible(False)
            mic_mod.append(self._mic_hint)
            root.append(mic_mod)

            # 5. Clean minimal footer row
            ftr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            ftr.set_margin_top(1)
            self._footer_info = Gtk.Label(label="AirPods")
            self._footer_info.add_css_class("mac-subtitle")
            self._footer_info.set_hexpand(True)
            self._footer_info.set_xalign(0)
            ftr.append(self._footer_info)

            gear_btn = Gtk.Button(label="Settings ›")
            gear_btn.add_css_class("mac-nav-btn")
            gear_btn.connect("clicked", lambda _: self._stack.set_visible_child_name("settings"))
            ftr.append(gear_btn)
            root.append(ftr)

            return root

        def _build_settings_view(self) -> Gtk.Box:
            root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)

            # Sub-view header
            shdr = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=6)
            back_btn = Gtk.Button(label="‹ Back")
            back_btn.add_css_class("mac-nav-btn")
            back_btn.connect("clicked", lambda _: self._stack.set_visible_child_name("main"))
            shdr.append(back_btn)
            stitle = Gtk.Label(label="Settings")
            stitle.add_css_class("mac-title")
            stitle.set_hexpand(True)
            stitle.set_halign(Gtk.Align.CENTER)
            shdr.append(stitle)
            spacer = Gtk.Box()
            spacer.set_size_request(52, 1)
            shdr.append(spacer)
            root.append(shdr)

            # Audio group
            aud_grp = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            aud_grp.add_css_class("mac-module")

            codec_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            codec_row.add_css_class("mac-row")
            cl = Gtk.Label(label="Codec")
            cl.add_css_class("mac-row-label")
            cl.set_hexpand(True)
            cl.set_xalign(0)
            codec_row.append(cl)
            seg = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=2)
            seg.add_css_class("mac-seg")
            self._seg_aac = Gtk.Button(label="AAC")
            self._seg_aac.add_css_class("mac-seg-btn")
            self._seg_aac.connect("clicked", lambda _: self._on_codec_clicked("a2dp-sink"))
            self._seg_sbcxq = Gtk.Button(label="SBC-XQ")
            self._seg_sbcxq.add_css_class("mac-seg-btn")
            self._seg_sbcxq.connect("clicked", lambda _: self._on_codec_clicked("a2dp-sink-sbc_xq"))
            seg.append(self._seg_aac)
            seg.append(self._seg_sbcxq)
            codec_row.append(seg)
            aud_grp.append(codec_row)

            self._sw_antihfp, _ = self._make_switch_row(aud_grp, "Keep Stereo (Anti-HFP)", True, self._on_antihfp_toggled)

            mm_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            mm_row.add_css_class("mac-row")
            mml = Gtk.Label(label="Mic Side")
            mml.add_css_class("mac-row-label")
            mml.set_hexpand(True)
            mml.set_xalign(0)
            mm_row.append(mml)
            mm_seg = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=2)
            mm_seg.add_css_class("mac-seg")
            self._mm_btns: dict[int, Gtk.Button] = {}
            for mid, mlabel in ((MIC_AUTO, "Auto"), (MIC_LEFT, "L"), (MIC_RIGHT, "R")):
                b = Gtk.Button(label=mlabel)
                b.add_css_class("mac-seg-btn")
                b.connect("clicked", lambda _, m=mid: self._send_async({"action": "set_mic_mode", "mode": m}))
                mm_seg.append(b)
                self._mm_btns[mid] = b
            mm_row.append(mm_seg)
            aud_grp.append(mm_row)

            mh = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            mt = Gtk.Label(label="Mic Gain")
            mt.add_css_class("mac-subtitle")
            mt.set_hexpand(True)
            mt.set_xalign(0)
            self._mic_vol_val = Gtk.Label(label="—")
            self._mic_vol_val.add_css_class("mac-subtitle")
            mh.append(mt)
            mh.append(self._mic_vol_val)
            aud_grp.append(mh)
            self._mic_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
            self._mic_scale.add_css_class("mac-thin")
            self._mic_scale.set_draw_value(False)
            self._mic_scale.connect("value-changed", self._on_mic_volume_changed)
            aud_grp.append(self._mic_scale)

            ch = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
            ct = Gtk.Label(label="Tone Volume")
            ct.add_css_class("mac-subtitle")
            ct.set_hexpand(True)
            ct.set_xalign(0)
            self._chime_val = Gtk.Label(label="80%")
            self._chime_val.add_css_class("mac-subtitle")
            ch.append(ct)
            ch.append(self._chime_val)
            aud_grp.append(ch)
            self._chime_scale = Gtk.Scale.new_with_range(Gtk.Orientation.HORIZONTAL, 0, 100, 1)
            self._chime_scale.add_css_class("mac-thin")
            self._chime_scale.set_draw_value(False)
            self._chime_scale.connect("value-changed", self._on_chime_changed)
            aud_grp.append(self._chime_scale)
            root.append(aud_grp)

            # Features group
            feat_grp = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
            feat_grp.add_css_class("mac-module")
            self._sw_autopause, _ = self._make_switch_row(feat_grp, "Auto-Pause", True, self._on_autopause_toggled)
            self._sw_conv, self._lbl_conv = self._make_switch_row(feat_grp, "Conversation Awareness", False, self._on_conv_toggled)
            self._sw_adaptvol, self._lbl_adaptvol = self._make_switch_row(feat_grp, "Personalized Volume", False, self._on_adaptvol_toggled)
            self._sw_onebud, self._lbl_onebud = self._make_switch_row(feat_grp, "One-Bud ANC", False, self._on_onebud_toggled)
            self._sw_notif, _ = self._make_switch_row(feat_grp, "Notifications", True, self._on_notif_toggled)

            feat_grp.append(self._make_sep())
            pt = Gtk.Label(label="Press & Hold Cycle")
            pt.add_css_class("mac-subtitle")
            pt.set_xalign(0)
            feat_grp.append(pt)
            chips_row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=4)
            chips_row.set_homogeneous(True)
            self._cycle_btns: dict[int, Gtk.Button] = {}
            for mode_id, label in ((MODE_OFF, "Off"), (MODE_ANC, "ANC"), (MODE_TRANSPARENCY, "Transp."), (MODE_ADAPTIVE, "Adapt.")):
                cb = Gtk.Button(label=label)
                cb.add_css_class("mac-chip-toggle")
                cb.connect("clicked", self._on_cycle_chip_clicked, mode_id)
                chips_row.append(cb)
                self._cycle_btns[mode_id] = cb
            feat_grp.append(chips_row)
            root.append(feat_grp)

            # Info group + collapsible AAP log
            info_grp = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
            info_grp.add_css_class("mac-module")
            self._meta_labels: dict[str, Gtk.Label] = {}
            for key, title in (("model", "Model"), ("serial", "Serial"), ("firmware", "Firmware"), ("mac", "Address"), ("backend", "Daemon")):
                r = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL)
                k = Gtk.Label(label=title)
                k.add_css_class("mac-meta-key")
                k.set_hexpand(True)
                k.set_xalign(0)
                v = Gtk.Label(label="—")
                v.add_css_class("mac-meta-val")
                v.set_ellipsize(Pango.EllipsizeMode.END)
                v.set_max_width_chars(22)
                r.append(k)
                r.append(v)
                info_grp.append(r)
                self._meta_labels[key] = v

            self._diag_btn = Gtk.Button(label="AAP Log ›")
            self._diag_btn.add_css_class("mac-nav-btn")
            self._diag_btn.set_halign(Gtk.Align.START)
            self._diag_btn.connect("clicked", self._on_toggle_diag)
            info_grp.append(self._diag_btn)

            self._diag_scroll = Gtk.ScrolledWindow()
            self._diag_scroll.set_min_content_height(72)
            self._diag_scroll.set_max_content_height(90)
            self._log_buf = Gtk.TextBuffer()
            tv = Gtk.TextView(buffer=self._log_buf)
            tv.set_editable(False)
            tv.set_cursor_visible(False)
            tv.set_wrap_mode(Gtk.WrapMode.WORD_CHAR)
            tv.add_css_class("mac-log")
            self._diag_scroll.set_child(tv)
            self._diag_scroll.set_visible(False)
            info_grp.append(self._diag_scroll)
            root.append(info_grp)

            return root

        def _make_bat_item(self, label: str) -> tuple[BatteryCapsule, Gtk.Label, Gtk.Box]:
            box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=5)
            box.set_halign(Gtk.Align.CENTER)
            key = Gtk.Label(label=label)
            key.add_css_class("mac-bat-key")
            cap = BatteryCapsule(24, 12)
            cap.set_valign(Gtk.Align.CENTER)
            val = Gtk.Label(label="—")
            val.add_css_class("mac-bat-val")
            box.append(key)
            box.append(cap)
            box.append(val)
            return cap, val, box

        def _make_switch_row(self, parent: Gtk.Box, title: str, default: bool, cb) -> tuple[Gtk.Switch, Gtk.Label]:
            row = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
            row.add_css_class("mac-row")
            lbl = Gtk.Label(label=title)
            lbl.add_css_class("mac-row-label")
            lbl.set_hexpand(True)
            lbl.set_xalign(0)
            sw = Gtk.Switch()
            sw.add_css_class("mac-switch")
            sw.set_active(default)
            sw.set_valign(Gtk.Align.CENTER)
            sw.connect("notify::active", cb)
            row.append(lbl)
            row.append(sw)
            parent.append(row)
            return sw, lbl

        # ── Live microphone level meter (pw-record -> pure Python RMS) ──
        def _active_mic_source(self) -> str:
            au = self._audio
            return au.source_name if (au.in_mic_profile and au.source_name) else au.default_source

        def _ensure_meter(self, source: str) -> None:
            if not source or self._audio.mic_muted or self._testing_mic:
                self._stop_meter()
                return
            if self._meter_proc is not None and self._meter_source == source and self._meter_proc.poll() is None:
                return
            self._stop_meter()
            self._meter_source = source
            self._meter_stop = threading.Event()
            stop_ev = self._meter_stop

            def reader() -> None:
                proc = None
                try:
                    proc = subprocess.Popen(
                        ["pw-record", "--target", source, "--format=s16", "--rate=16000", "--channels=1", "-"],
                        stdout=subprocess.PIPE,
                        stderr=subprocess.DEVNULL,
                    )
                    self._meter_proc = proc
                    smooth = 0.0
                    chunk_bytes = 3200  # 100ms at 16kHz s16 (low CPU, smooth meter)
                    while not stop_ev.is_set() and proc.stdout is not None:
                        data = proc.stdout.read(chunk_bytes)
                        if not data:
                            break
                        if len(data) % 2:
                            data = data[:-1]
                        samples = array.array("h")
                        samples.frombytes(data)
                        if not samples:
                            continue
                        sq = sum(s * s for s in samples) / len(samples)
                        rms = math.sqrt(sq) / 32768.0
                        # Logarithmic perceptual mapping for clean vocal meter response
                        lvl = min(1.0, math.pow(rms * 5.2, 0.72)) if rms > 0.002 else 0.0
                        smooth = smooth * 0.55 + lvl * 0.45
                        GLib.idle_add(self._update_meter_ui, smooth)
                except Exception:
                    pass
                finally:
                    if proc is not None:
                        try:
                            proc.terminate()
                            proc.wait(timeout=0.4)
                        except Exception:
                            try:
                                proc.kill()
                            except Exception:
                                pass
                    if self._meter_proc is proc:
                        self._meter_proc = None
                    GLib.idle_add(self._update_meter_ui, 0.0)

            threading.Thread(target=reader, daemon=True).start()

        def _stop_meter(self) -> None:
            self._meter_stop.set()
            proc = self._meter_proc
            self._meter_proc = None
            if proc is not None:
                try:
                    proc.terminate()
                except Exception:
                    pass
            self._mic_meter.set_level(0.0, active=False, muted=self._audio.mic_muted)

        def _update_meter_ui(self, level: float) -> bool:
            self._mic_meter.set_level(level, active=True, muted=self._audio.mic_muted)
            return False

        def _on_mic_test_clicked(self, _btn) -> None:
            if self._testing_mic:
                return
            source = self._active_mic_source()
            if not source:
                self._notice_lbl.set_text("No active microphone found")
                self._notice_lbl.set_visible(True)
                return
            self._testing_mic = True
            self._mic_test_btn.set_sensitive(False)
            self._mic_test_btn.add_css_class("recording")
            self._mic_test_btn.set_label("Recording…")

            def worker() -> None:
                tmp_path = ""
                paused_bg: list[str] = []
                rec = None
                try:
                    # Pause any background media (Spotify, browser, etc.) during recording & playback
                    paused_bg = sysmod.get_playing_players()
                    if paused_bg:
                        sysmod.pause_players(paused_bg)
                        time.sleep(0.18)

                    fd, tmp_path = tempfile.mkstemp(prefix="podstudio-test-", suffix=".wav")
                    os.close(fd)
                    # Record raw PCM s16 16kHz mono to both feed live meter AND write WAV cleanly
                    import wave
                    rec = subprocess.Popen(
                        ["pw-record", "--target", source, "--format=s16", "--rate=16000", "--channels=1", "-"],
                        stdout=subprocess.PIPE,
                        stderr=subprocess.DEVNULL,
                    )
                    frames: list[bytes] = []
                    smooth = 0.0
                    deadline = time.time() + 3.0
                    while time.time() < deadline and rec.stdout is not None:
                        chunk = rec.stdout.read(3200)
                        if not chunk:
                            break
                        if len(chunk) % 2:
                            chunk = chunk[:-1]
                        frames.append(chunk)
                        samples = array.array("h")
                        samples.frombytes(chunk)
                        if samples:
                            sq = sum(s * s for s in samples) / len(samples)
                            rms = math.sqrt(sq) / 32768.0
                            lvl = min(1.0, math.pow(rms * 5.2, 0.72)) if rms > 0.002 else 0.0
                            smooth = smooth * 0.5 + lvl * 0.5
                            GLib.idle_add(self._update_meter_ui, smooth)
                    rec.terminate()
                    rec.wait(timeout=1.5)
                    rec = None
                    GLib.idle_add(self._update_meter_ui, 0.0)

                    with wave.open(tmp_path, "wb") as wf:
                        wf.setnchannels(1)
                        wf.setsampwidth(2)
                        wf.setframerate(16000)
                        wf.writeframes(b"".join(frames))

                    def set_playing() -> bool:
                        self._mic_test_btn.remove_css_class("recording")
                        self._mic_test_btn.add_css_class("playing")
                        self._mic_test_btn.set_label("Playing…")
                        return False

                    GLib.idle_add(set_playing)
                    play_cmd = ["pw-play"]
                    if self._audio.sink_name:
                        play_cmd += ["--target", self._audio.sink_name]
                    play_cmd.append(tmp_path)
                    subprocess.run(play_cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=6.0)
                except Exception as exc:
                    GLib.idle_add(lambda e=str(exc): (self._notice_lbl.set_text(f"Mic test error: {e}"), self._notice_lbl.set_visible(True), False)[-1])
                finally:
                    if rec is not None:
                        try:
                            rec.terminate()
                        except Exception:
                            pass
                    if tmp_path:
                        try:
                            os.unlink(tmp_path)
                        except OSError:
                            pass
                    if paused_bg:
                        time.sleep(0.15)
                        sysmod.resume_players(paused_bg)

                    def finish() -> bool:
                        self._testing_mic = False
                        self._mic_test_btn.remove_css_class("recording")
                        self._mic_test_btn.remove_css_class("playing")
                        self._mic_test_btn.set_label("Test 3s")
                        self._mic_test_btn.set_sensitive(True)
                        self._mic_meter.set_level(0.0, active=False, muted=self._audio.mic_muted)
                        return False

                    GLib.idle_add(finish)

            threading.Thread(target=worker, daemon=True).start()

        # ── Daemon sync ──
        def _send_async(self, cmd: dict, on_done=None) -> None:
            def worker() -> None:
                resp = send_ipc(cmd, timeout=14.0)
                if resp and resp.get("state"):
                    GLib.idle_add(self._apply_snapshot, resp["state"])
                if on_done:
                    GLib.idle_add(on_done, resp)
            threading.Thread(target=worker, daemon=True).start()

        def _refresh_from_daemon(self) -> None:
            def worker() -> None:
                resp = send_ipc({"action": "get_state"}, timeout=1.5)
                if resp and resp.get("state"):
                    self._daemon_available = True
                    GLib.idle_add(self._apply_snapshot, resp["state"])
                else:
                    self._daemon_available = False
                    devs = sysmod.list_paired_devices()
                    dev = sysmod.pick_device(devs, self._selected_mac)
                    au = sysmod.get_audio_status(dev.mac) if (dev and dev.connected) else sysmod.AudioStatus(
                        autoswitch_headset=sysmod.get_autoswitch_headset()
                    )
                    snap = {
                        "config": sysmod.load_config(),
                        "devices": [d.to_dict() for d in devs],
                        "active_mac": dev.mac if dev else "",
                        "device": dev.to_dict() if dev else None,
                        "audio": au.to_dict(),
                        "aap": {},
                        "packet_log": [],
                    }
                    GLib.idle_add(self._apply_snapshot, snap)
            threading.Thread(target=worker, daemon=True).start()

        def _poll_tick(self) -> bool:
            self._refresh_from_daemon()
            return True

        def _rebuild_switcher_menu(self) -> None:
            while child := self._switcher_box.get_first_child():
                self._switcher_box.remove(child)
            apple_devs = [d for d in self._devices if d.is_apple] or self._devices
            self._switcher_btn.set_visible(len(apple_devs) > 1)
            for d in apple_devs:
                b = Gtk.Button(label=f"{'●  ' if d.connected else ''}{d.display_name}")
                b.add_css_class("mac-seg-btn")
                if d.mac == self._selected_mac:
                    b.add_css_class("active")
                b.connect("clicked", self._on_switch_device, d.mac)
                self._switcher_box.append(b)

        def _on_switch_device(self, _btn, mac: str) -> None:
            self._switcher_pop.popdown()
            self._selected_mac = mac
            self._send_async({"action": "select_device", "mac": mac})

        def _apply_snapshot(self, snap: dict) -> bool:
            self._cfg = snap.get("config", self._cfg)
            self._devices = [sysmod.BTDevice.from_dict(d) for d in snap.get("devices", [])]
            self._selected_mac = snap.get("active_mac") or self._selected_mac
            self._audio = sysmod.AudioStatus.from_dict(snap.get("audio", {}))
            self._aap = AAPState.from_dict(snap.get("aap", {}))
            self._backend = str(snap.get("backend", "direct"))
            self._packet_log = snap.get("packet_log", [])
            self._rebuild_switcher_menu()
            self._render()
            return False

        def _current_device(self) -> Optional[sysmod.BTDevice]:
            return sysmod.pick_device(self._devices, self._selected_mac)

        def _render(self) -> None:
            dev = self._current_device()
            st = self._aap
            au = self._audio
            connected = bool(dev and dev.connected)
            can_aap = connected and st.aap_connected

            if dev is None:
                self._title_lbl.set_text("No AirPods")
                self._sub_lbl.set_text("Pair in Bluetooth settings")
                self._hero.update_state(False, "pro")
                self._action_btn.set_sensitive(False)
                self._stop_meter()
                return

            self._title_lbl.set_text(dev.display_name)
            self._hero.update_state(
                connected=connected,
                kind=dev.model_kind,
                mode=st.listening_mode,
                left_chg=st.left.charging,
                right_chg=st.right.charging,
                case_chg=st.case.charging,
                case_live=st.case.available,
                in_ear_count=st.in_ear_count,
            )

            if self._busy:
                self._sub_lbl.set_text("Working…")
            elif connected:
                parts = []
                if st.ear_data_received:
                    n = st.in_ear_count
                    if n == 2:
                        parts.append("In Ear")
                    elif n == 1:
                        parts.append("1 In Ear")
                    elif st.both_in_case:
                        parts.append("In Case")
                    else:
                        parts.append("Connected")
                else:
                    parts.append("Connected")
                parts.append(au.codec_label)
                self._sub_lbl.set_text(" · ".join(parts))
            else:
                self._sub_lbl.set_text("Not Connected")

            self._action_btn.set_sensitive(not self._busy)
            self._action_btn.remove_css_class("primary")
            if self._busy:
                self._action_btn.set_label("…")
            elif connected:
                self._action_btn.set_label("Disconnect")
            else:
                self._action_btn.set_label("Connect")
                self._action_btn.add_css_class("primary")

            if connected and not st.aap_connected and st.last_error:
                self._notice_lbl.set_text(f"AAP retrying: {st.last_error}")
                self._notice_lbl.set_visible(True)
            elif st.conversation_detect and st.speaking_detected:
                self._notice_lbl.set_text("Conversation detected — volume lowered")
                self._notice_lbl.set_visible(True)
            else:
                self._notice_lbl.set_visible(False)

            # Batteries (with cached case fallback when lid is closed!)
            self._cap_left.set_value(st.left.level if st.left.available else None, st.left.charging, connected)
            self._val_left.set_text(f"{st.left.level}%" if (connected and st.left.available) else "—")
            self._cap_right.set_value(st.right.level if st.right.available else None, st.right.charging, connected)
            self._val_right.set_text(f"{st.right.level}%" if (connected and st.right.available) else "—")

            self._val_case.remove_css_class("cached")
            if connected and st.case.available:
                self._cap_case.set_value(st.case.level, st.case.charging, True, cached=False)
                self._val_case.set_text(f"{st.case.level}%")
                self._case_box.set_tooltip_text("Charging case battery (live)")
            else:
                cached = self._cfg.get("case_battery_cache", {}).get(dev.mac)
                if cached and cached.get("level") is not None:
                    lvl = int(cached["level"])
                    self._cap_case.set_value(lvl, False, True, cached=True)
                    self._val_case.set_text(f"{lvl}%")
                    self._val_case.add_css_class("cached")
                    self._case_box.set_tooltip_text(f"Last seen {_fmt_ago(float(cached.get('ts', 0)))} (open lid to refresh)")
                else:
                    self._cap_case.set_value(None, False, False, cached=False)
                    self._val_case.set_text("—")
                    self._case_box.set_tooltip_text("Open the case lid briefly to read battery")

            # Noise Control
            self._nc_val.set_text(LISTENING_MODE_NAMES.get(st.listening_mode, "—") if can_aap else "Offline")
            for mode_id, _lbl_txt in MODE_OPTIONS:
                btn = self._mode_buttons[mode_id]
                glyph = self._mode_glyphs[mode_id]
                lbl = self._mode_labels[mode_id]
                active = can_aap and st.listening_mode == mode_id
                btn.set_sensitive(can_aap)
                btn.remove_css_class("active")
                lbl.remove_css_class("active")
                lbl.remove_css_class("dim")
                if active:
                    btn.add_css_class("active")
                    lbl.add_css_class("active")
                elif not can_aap:
                    lbl.add_css_class("dim")
                glyph.set_state(active, can_aap)

            self._adapt_box.set_visible(can_aap and st.listening_mode == MODE_ADAPTIVE)

            # Live controls guarded by _updating_ui
            self._updating_ui = True
            self._adapt_scale.set_value(st.auto_anc_strength)
            self._adapt_val.set_text(f"{st.auto_anc_strength}%")

            has_sink = connected and bool(au.sink_name)
            self._vol_scale.set_sensitive(has_sink)
            self._vol_icon.remove_css_class("dim")
            if has_sink:
                self._vol_scale.set_value(min(100, au.volume_pct))
                self._vol_val.set_text("Muted" if au.muted else f"{au.volume_pct}%")
                if au.volume_pct < 18 or au.muted:
                    self._vol_icon.add_css_class("dim")
                self._vol_icon.set_from_icon_name(
                    "audio-volume-muted-symbolic" if au.muted else "audio-volume-medium-symbolic"
                )
            else:
                self._vol_scale.set_value(0)
                self._vol_val.set_text("—")
                self._vol_icon.add_css_class("dim")

            # Microphone section
            self._mic_laptop_btn.set_sensitive(connected)
            self._mic_pods_btn.set_sensitive(connected)
            self._mic_laptop_btn.remove_css_class("active")
            self._mic_pods_btn.remove_css_class("active")
            if connected:
                (self._mic_pods_btn if au.in_mic_profile else self._mic_laptop_btn).add_css_class("active")
            self._mic_mute_btn.remove_css_class("muted")
            self._mic_mute_btn.set_icon_name(
                "microphone-sensitivity-muted-symbolic" if au.mic_muted else "audio-input-microphone-symbolic"
            )
            if au.mic_muted:
                self._mic_mute_btn.add_css_class("muted")
            self._mic_scale.set_value(min(100, au.mic_volume_pct))
            self._mic_vol_val.set_text("Muted" if au.mic_muted else f"{au.mic_volume_pct}%")
            self._mic_hint.set_visible(connected and au.in_mic_profile)

            # Start/keep live meter active ONLY during active recording test (zero idle HFP/CPU impact)
            if not self._testing_mic:
                self._stop_meter()

            # Settings tab controls
            self._seg_aac.set_sensitive(connected and bool(au.card_name))
            self._seg_sbcxq.set_sensitive(connected and bool(au.card_name))
            self._seg_aac.remove_css_class("active")
            self._seg_sbcxq.remove_css_class("active")
            if connected and au.codec_label == "AAC":
                self._seg_aac.add_css_class("active")
            elif connected and au.codec_label == "SBC-XQ":
                self._seg_sbcxq.add_css_class("active")

            for mid, b in self._mm_btns.items():
                b.set_sensitive(can_aap)
                if can_aap and st.mic_mode == mid:
                    b.add_css_class("active")
                else:
                    b.remove_css_class("active")

            self._chime_scale.set_sensitive(can_aap)
            self._chime_scale.set_value(st.chime_volume)
            self._chime_val.set_text(f"{st.chime_volume}%")

            self._sw_antihfp.set_active(not au.autoswitch_headset)
            self._sw_autopause.set_active(bool(self._cfg.get("auto_pause", True)))
            self._sw_notif.set_active(bool(self._cfg.get("notifications", True)))
            for sw, lbl in (
                (self._sw_conv, self._lbl_conv),
                (self._sw_adaptvol, self._lbl_adaptvol),
                (self._sw_onebud, self._lbl_onebud),
            ):
                sw.set_sensitive(can_aap)
                lbl.remove_css_class("dim")
                if not can_aap:
                    lbl.add_css_class("dim")
            if st.conversation_detect is not None:
                self._sw_conv.set_active(st.conversation_detect)
            if st.adaptive_volume is not None:
                self._sw_adaptvol.set_active(st.adaptive_volume)
            if st.one_bud_anc is not None:
                self._sw_onebud.set_active(st.one_bud_anc)

            for mid, cb in self._cycle_btns.items():
                cb.set_sensitive(can_aap)
                if can_aap and (st.listening_mode_configs & MODE_BIT[mid]):
                    cb.add_css_class("active")
                else:
                    cb.remove_css_class("active")
            self._updating_ui = False

            self._default_btn.set_visible(connected and bool(au.sink_name) and not au.is_default_sink)

            # Metadata
            self._meta_labels["model"].set_text(st.model_number or dev.model_label)
            self._meta_labels["serial"].set_text(st.serial or "—")
            self._meta_labels["firmware"].set_text(st.firmware or "—")
            self._meta_labels["mac"].set_text(dev.mac)
            self._meta_labels["backend"].set_text(
                "Rust (AAP L2CAP)" if self._backend == "rust" else self._backend.title()
            )
            self._log_buf.set_text("\n".join(self._packet_log[-22:]) if self._packet_log else "Waiting for AAP packets…")

            f_parts = [dev.model_label]
            if st.model_number:
                f_parts.append(st.model_number)
            elif not connected:
                f_parts.append("Standby")
            self._footer_info.set_text(" · ".join(f_parts))

        # ── Actions ──
        def _on_connect_clicked(self, _btn) -> None:
            dev = self._current_device()
            if not dev or self._busy:
                return
            self._busy = True
            self._render()
            action = "disconnect" if dev.connected else "connect"

            def done(resp) -> bool:
                self._busy = False
                if resp and not resp.get("ok") and resp.get("error"):
                    self._notice_lbl.set_text(str(resp["error"]))
                    self._notice_lbl.set_visible(True)
                self._refresh_from_daemon()
                return False

            if self._daemon_available:
                self._send_async({"action": action, "mac": dev.mac}, on_done=done)
            else:
                def worker():
                    if action == "disconnect":
                        sysmod.disconnect_device(dev.mac)
                        GLib.idle_add(done, {"ok": True})
                    else:
                        ok, msg = sysmod.connect_device(dev.mac)
                        if ok:
                            au = sysmod.get_audio_status(dev.mac)
                            if au.sink_name:
                                sysmod.set_default_sink(au.sink_name)
                        GLib.idle_add(done, {"ok": ok, "error": msg})
                threading.Thread(target=worker, daemon=True).start()

        def _on_mode_clicked(self, _btn, mode_id: int) -> None:
            self._send_async({"action": "set_mode", "mode": mode_id})

        def _on_adaptive_changed(self, scale: Gtk.Scale) -> None:
            if self._updating_ui:
                return
            val = int(scale.get_value())
            self._adapt_val.set_text(f"{val}%")
            if self._anc_timer is not None:
                GLib.source_remove(self._anc_timer)
            self._anc_timer = GLib.timeout_add(90, self._flush_adaptive, val)

        def _flush_adaptive(self, val: int) -> bool:
            self._anc_timer = None
            self._send_async({"action": "set_adaptive_strength", "value": val})
            return False

        def _on_chime_changed(self, scale: Gtk.Scale) -> None:
            if self._updating_ui:
                return
            val = int(scale.get_value())
            self._chime_val.set_text(f"{val}%")
            if self._chime_timer is not None:
                GLib.source_remove(self._chime_timer)
            self._chime_timer = GLib.timeout_add(90, self._flush_chime, val)

        def _flush_chime(self, val: int) -> bool:
            self._chime_timer = None
            self._send_async({"action": "set_chime_volume", "value": val})
            return False

        def _on_volume_changed(self, scale: Gtk.Scale) -> None:
            if self._updating_ui or not self._audio.sink_name:
                return
            val = int(scale.get_value())
            self._vol_val.set_text(f"{val}%")
            if val < 18:
                self._vol_icon.add_css_class("dim")
            else:
                self._vol_icon.remove_css_class("dim")
            if self._vol_timer is not None:
                GLib.source_remove(self._vol_timer)
            self._vol_timer = GLib.timeout_add(45, self._flush_volume, val)

        def _flush_volume(self, val: int) -> bool:
            self._vol_timer = None
            self._send_async({"action": "set_volume", "value": val})
            return False

        def _on_mic_volume_changed(self, scale: Gtk.Scale) -> None:
            if self._updating_ui:
                return
            val = int(scale.get_value())
            self._mic_vol_val.set_text(f"{val}%")
            if self._mic_timer is not None:
                GLib.source_remove(self._mic_timer)
            self._mic_timer = GLib.timeout_add(55, self._flush_mic_volume, val)

        def _flush_mic_volume(self, val: int) -> bool:
            self._mic_timer = None
            self._send_async({"action": "set_mic_volume", "value": val})
            return False

        def _on_mic_target(self, target: str) -> None:
            if self._busy:
                return
            self._busy = True
            self._render()

            def done(resp) -> bool:
                self._busy = False
                if resp and not resp.get("ok") and resp.get("message"):
                    self._notice_lbl.set_text(resp["message"])
                    self._notice_lbl.set_visible(True)
                self._refresh_from_daemon()
                return False

            self._send_async({"action": "set_mic_target", "target": target}, on_done=done)

        def _on_mic_mute(self, _btn) -> None:
            self._send_async({"action": "toggle_mic_mute"})

        def _on_codec_clicked(self, profile: str) -> None:
            self._send_async({"action": "set_codec", "profile": profile})

        def _on_antihfp_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_antihfp", "enabled": sw.get_active()})

        def _on_autopause_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_auto_pause", "enabled": sw.get_active()})

        def _on_notif_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_notifications", "enabled": sw.get_active()})

        def _on_conv_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_conversation", "enabled": sw.get_active()})

        def _on_adaptvol_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_adaptive_volume", "enabled": sw.get_active()})

        def _on_onebud_toggled(self, sw: Gtk.Switch, _pspec) -> None:
            if self._updating_ui:
                return
            self._send_async({"action": "set_one_bud_anc", "enabled": sw.get_active()})

        def _on_cycle_chip_clicked(self, _btn, mode_id: int) -> None:
            if self._updating_ui:
                return
            new_mask = self._aap.listening_mode_configs ^ MODE_BIT[mode_id]
            if new_mask == 0:
                return
            self._send_async({"action": "set_mode_configs", "mask": new_mask})

        def _on_toggle_diag(self, _btn) -> None:
            self._show_diag = not self._show_diag
            self._diag_scroll.set_visible(self._show_diag)
            self._diag_btn.set_label("AAP Log ⌄" if self._show_diag else "AAP Log ›")

        def _quit_clean(self) -> None:
            self._stop_meter()
            try:
                if sysmod.POPOVER_PID_FILE.exists() and sysmod.POPOVER_PID_FILE.read_text().strip() == str(os.getpid()):
                    sysmod.POPOVER_PID_FILE.unlink(missing_ok=True)
            except OSError:
                pass
            app = self.get_application()
            if app is not None:
                app.quit()

        def do_close_request(self) -> bool:
            self._quit_clean()
            return False

    class PodStudioApp(Adw.Application):
        def __init__(self) -> None:
            super().__init__(application_id="io.github.podstudio")
            self._win: Optional[MacPodsPopover] = None

        def do_startup(self) -> None:
            Adw.Application.do_startup(self)
            Adw.StyleManager.get_default().set_color_scheme(Adw.ColorScheme.FORCE_DARK)
            css = Gtk.CssProvider()
            css_path = APP_DIR / "style.css"
            if css_path.exists():
                css.load_from_path(str(css_path))
                display = Gdk.Display.get_default()
                if display is not None:
                    Gtk.StyleContext.add_provider_for_display(
                        display, css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
                    )

        def do_activate(self) -> None:
            if self._win is None:
                self._win = MacPodsPopover(self)
            self._win.present()

    def _sig_exit(_s, _f) -> None:
        try:
            if sysmod.POPOVER_PID_FILE.exists() and sysmod.POPOVER_PID_FILE.read_text().strip() == str(os.getpid()):
                sysmod.POPOVER_PID_FILE.unlink(missing_ok=True)
        except OSError:
            pass
        os._exit(0)

    signal.signal(signal.SIGTERM, _sig_exit)
    app = PodStudioApp()
    try:
        return app.run(None)
    finally:
        try:
            if sysmod.POPOVER_PID_FILE.exists() and sysmod.POPOVER_PID_FILE.read_text().strip() == str(os.getpid()):
                sysmod.POPOVER_PID_FILE.unlink(missing_ok=True)
        except OSError:
            pass


def main() -> int:
    parser = argparse.ArgumentParser(description="PodStudio — AirPods Control Center for Linux")
    parser.add_argument("--status", action="store_true", help="Output Waybar JSON status")
    parser.add_argument("--toggle", action="store_true", help="Toggle popover open/closed")
    parser.add_argument("--quick-connect", action="store_true", help="Connect/disconnect active AirPods")
    parser.add_argument("--cycle-mode", action="store_true", help="Cycle Noise Control mode via daemon")
    parser.add_argument("--device", default=None, help="Preferred Bluetooth MAC address")
    args = parser.parse_args()
    if args.status:
        return cli_status(args.device)
    if args.toggle:
        return cli_toggle()
    if args.quick_connect:
        return cli_quick_connect(args.device)
    if args.cycle_mode:
        return cli_cycle_mode()
    return run_gui(args.device)


if __name__ == "__main__":
    raise SystemExit(main())
