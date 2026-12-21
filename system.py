"""BlueZ, PipeWire (output + microphone), MPRIS, and user config helpers."""

from __future__ import annotations

import dataclasses
import json
import os
import re
import socket
import subprocess
from pathlib import Path
from typing import Optional


def send_ipc(cmd: dict, timeout: float = 2.0) -> Optional[dict]:
    """Send a JSON command to the running PodStudio Rust daemon via Unix socket."""
    if not SOCK_FILE.exists():
        return None
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(timeout)
            s.connect(str(SOCK_FILE))
            s.sendall((json.dumps(cmd) + "\n").encode("utf-8"))
            buf = b""
            while True:
                chunk = s.recv(65536)
                if not chunk:
                    break
                buf += chunk
                if b"\n" in buf:
                    break
            return json.loads(buf.decode("utf-8").strip()) if buf.strip() else None
    except Exception:
        return None

APPLE_MODELS = {
    "0x2002": "AirPods (1st Gen)",
    "0x200f": "AirPods (2nd Gen)",
    "0x2013": "AirPods (3rd Gen)",
    "0x2019": "AirPods 4",
    "0x201b": "AirPods 4 (ANC)",
    "0x200e": "AirPods Pro (1st Gen)",
    "0x2014": "AirPods Pro 2 (Lightning)",
    "0x2024": "AirPods Pro 2 (USB-C)",
    "0x2027": "AirPods Pro 3",
    "0x200a": "AirPods Max",
    "0x201f": "AirPods Max (USB-C)",
}

CONFIG_PATH = Path.home() / ".config/podstudio/config.json"
RUNTIME_DIR = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "podstudio"
STATE_FILE = RUNTIME_DIR / "state.json"
SOCK_FILE = RUNTIME_DIR / "cmd.sock"
POPOVER_PID_FILE = RUNTIME_DIR / "popover.pid"


def load_config() -> dict:
    defaults = {
        "preferred_mac": "",
        "auto_pause": True,
        "auto_popup": True,
        "notifications": True,
        "theme": "dark",
        "low_battery_warn": 20,
    }
    try:
        if CONFIG_PATH.exists():
            data = json.loads(CONFIG_PATH.read_text())
            if isinstance(data, dict):
                defaults.update(data)
    except Exception:
        pass
    return defaults


def save_config(cfg: dict) -> None:
    try:
        CONFIG_PATH.parent.mkdir(parents=True, exist_ok=True)
        CONFIG_PATH.write_text(json.dumps(cfg, indent=2))
    except OSError:
        pass


@dataclasses.dataclass
class BTDevice:
    mac: str
    name: str
    connected: bool = False
    paired: bool = False
    trusted: bool = False
    product_id: str = ""
    vendor_id: str = ""

    @property
    def is_apple(self) -> bool:
        return self.vendor_id.lower() in ("004c", "0x004c") or "airpods" in self.name.lower() or "beats" in self.name.lower()

    @property
    def model_kind(self) -> str:
        pid = self.product_id.lower()
        if pid in ("0x200a", "0x201f") or "max" in self.name.lower():
            return "max"
        if pid in ("0x200e", "0x2014", "0x2024", "0x2027") or "pro" in self.name.lower():
            return "pro"
        return "buds"

    @property
    def model_label(self) -> str:
        pid = self.product_id.lower()
        if pid in APPLE_MODELS:
            return APPLE_MODELS[pid]
        if "pro" in self.name.lower():
            return "AirPods Pro"
        if "max" in self.name.lower():
            return "AirPods Max"
        if "airpods" in self.name.lower():
            return "AirPods"
        return "Bluetooth Audio"

    @property
    def display_name(self) -> str:
        return self.name.replace(" - Find My", "").strip() or self.mac

    def to_dict(self) -> dict:
        return dataclasses.asdict(self)

    @staticmethod
    def from_dict(d: dict) -> "BTDevice":
        return BTDevice(
            mac=str(d.get("mac", "")),
            name=str(d.get("name", "")),
            connected=bool(d.get("connected", False)),
            paired=bool(d.get("paired", False)),
            trusted=bool(d.get("trusted", False)),
            product_id=str(d.get("product_id", "")),
            vendor_id=str(d.get("vendor_id", "")),
        )


@dataclasses.dataclass
class AudioStatus:
    card_name: str = ""
    active_profile: str = ""
    available_profiles: list[str] = dataclasses.field(default_factory=list)
    sink_name: str = ""
    is_default_sink: bool = False
    volume_pct: int = 0
    muted: bool = False
    source_name: str = ""
    default_source: str = ""
    is_default_source: bool = False
    mic_volume_pct: int = 0
    mic_muted: bool = False
    laptop_source_name: str = ""
    autoswitch_headset: bool = False

    @property
    def codec_label(self) -> str:
        p = self.active_profile.lower()
        if p == "a2dp-sink":
            return "AAC"
        if "sbc_xq" in p or "sbc-xq" in p:
            return "SBC-XQ"
        if "sbc" in p:
            return "SBC"
        if "headset-head-unit-cvsd" in p:
            return "HFP·CVSD"
        if "headset-head-unit" in p or "msbc" in p:
            return "HFP·mSBC"
        if "headset" in p or "hfp" in p or "hsp" in p:
            return "HFP"
        if p == "off":
            return "Off"
        return p.upper() if p else "—"

    @property
    def in_mic_profile(self) -> bool:
        p = self.active_profile.lower()
        return "headset" in p or "hfp" in p or "hsp" in p

    @property
    def is_hq(self) -> bool:
        return self.codec_label in ("AAC", "SBC-XQ")

    @property
    def best_hfp_profile(self) -> str:
        for pref in ("headset-head-unit", "headset-head-unit-msbc", "headset-head-unit-cvsd"):
            if pref in self.available_profiles:
                return pref
        return "headset-head-unit"

    def to_dict(self) -> dict:
        return dataclasses.asdict(self)

    @staticmethod
    def from_dict(d: dict) -> "AudioStatus":
        if not d:
            return AudioStatus()
        return AudioStatus(**{k: d[k] for k in AudioStatus.__dataclass_fields__ if k in d})


def _run(cmd: list[str], timeout: float = 5.0) -> str:
    try:
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
        return res.stdout or ""
    except (subprocess.SubprocessError, OSError):
        return ""


def list_paired_devices() -> list[BTDevice]:
    out = _run(["bluetoothctl", "devices", "Paired"])
    if not out.strip():
        out = _run(["bluetoothctl", "devices"])
    devices: list[BTDevice] = []
    for line in out.splitlines():
        m = re.match(r"Device\s+([0-9A-Fa-f:]{17})\s+(.*)", line.strip())
        if not m:
            continue
        mac, name = m.group(1).upper(), m.group(2).strip()
        dev = get_device_info(mac, fallback_name=name)
        if dev is not None:
            devices.append(dev)

    def sort_key(d: BTDevice) -> tuple:
        return (
            0 if d.connected else 1,
            0 if d.is_apple else 1,
            0 if d.model_kind == "pro" else 1,
            d.display_name.lower(),
        )

    devices.sort(key=sort_key)
    return devices


def pick_device(devices: list[BTDevice], target_mac: Optional[str] = None) -> Optional[BTDevice]:
    if not target_mac:
        target_mac = load_config().get("preferred_mac") or None
    if target_mac:
        found = next((d for d in devices if d.mac.lower() == target_mac.lower()), None)
        if found:
            return found
    return (
        next((d for d in devices if d.is_apple and d.connected), None)
        or next((d for d in devices if d.is_apple and d.model_kind == "pro"), None)
        or next((d for d in devices if d.is_apple), None)
        or (devices[0] if devices else None)
    )


def get_device_info(mac: str, fallback_name: str = "") -> Optional[BTDevice]:
    out = _run(["bluetoothctl", "info", mac])
    if not out.strip() or "not available" in out.lower():
        return None
    name = fallback_name
    connected = False
    paired = False
    trusted = False
    vendor_id = ""
    product_id = ""
    for line in out.splitlines():
        s = line.strip()
        if s.startswith("Name:"):
            name = s.split(":", 1)[1].strip()
        elif s.startswith("Connected:"):
            connected = s.split(":", 1)[1].strip().lower() == "yes"
        elif s.startswith("Paired:"):
            paired = s.split(":", 1)[1].strip().lower() == "yes"
        elif s.startswith("Trusted:"):
            trusted = s.split(":", 1)[1].strip().lower() == "yes"
        elif s.startswith("Modalias:"):
            mm = re.search(r"v([0-9A-Fa-f]{4})p([0-9A-Fa-f]{4})", s)
            if mm:
                vendor_id = mm.group(1).lower()
                product_id = f"0x{mm.group(2).lower()}"
    return BTDevice(
        mac=mac.upper(),
        name=name,
        connected=connected,
        paired=paired,
        trusted=trusted,
        product_id=product_id,
        vendor_id=vendor_id,
    )


def connect_device(mac: str) -> tuple[bool, str]:
    _run(["bluetoothctl", "trust", mac], timeout=4.0)
    try:
        res = subprocess.run(
            ["bluetoothctl", "connect", mac],
            capture_output=True,
            text=True,
            timeout=15.0,
            check=False,
        )
        out = ((res.stdout or "") + "\n" + (res.stderr or "")).strip()
        ok = res.returncode == 0 and "successful" in out.lower()
        return ok, out
    except subprocess.TimeoutExpired:
        return False, "Connection timed out — open the case or disconnect from iPhone"
    except OSError as exc:
        return False, str(exc)


def disconnect_device(mac: str) -> bool:
    res = subprocess.run(["bluetoothctl", "disconnect", mac], capture_output=True, text=True, timeout=8.0)
    return res.returncode == 0


def _find_laptop_mic(sources_short: str) -> str:
    """Dynamically pick the built-in internal microphone on any Linux laptop."""
    candidates: list[str] = []
    for line in sources_short.splitlines():
        parts = line.split("\t")
        if len(parts) < 2:
            continue
        name = parts[1].strip()
        if ".monitor" in name or "bluez" in name.lower():
            continue
        candidates.append(name)
    for pref in ("Mic1", "internal", "analog-stereo", "Mic"):
        for c in candidates:
            if pref.lower() in c.lower():
                return c
    return candidates[0] if candidates else ""


def get_audio_status(mac: str) -> AudioStatus:
    st = AudioStatus()
    mac_us = mac.upper().replace(":", "_")
    target_card = f"bluez_card.{mac_us}"

    # Cards & profiles
    cards_out = _run(["pactl", "list", "cards"])
    for block in cards_out.split("Card #")[1:]:
        if f"Name: {target_card}" not in block:
            continue
        st.card_name = target_card
        in_profiles = False
        for line in block.splitlines():
            s = line.strip()
            if s == "Profiles:":
                in_profiles = True
                continue
            if s.startswith("Active Profile:"):
                in_profiles = False
                st.active_profile = s.split(":", 1)[1].strip()
                continue
            if s.startswith("Ports:"):
                in_profiles = False
                continue
            if in_profiles and ":" in s and "available: yes" in s:
                prof_id = s.split(":", 1)[0].strip()
                if prof_id != "off":
                    st.available_profiles.append(prof_id)
        break

    # Sinks
    default_sink = _run(["pactl", "get-default-sink"]).strip()
    for line in _run(["pactl", "list", "short", "sinks"]).splitlines():
        parts = line.split("\t")
        if len(parts) >= 2 and mac_us in parts[1].upper():
            st.sink_name = parts[1].strip()
            st.is_default_sink = st.sink_name == default_sink
            break

    if st.sink_name:
        vm = re.search(r"(\d+)%", _run(["pactl", "get-sink-volume", st.sink_name]))
        if vm:
            st.volume_pct = max(0, min(150, int(vm.group(1))))
        st.muted = "yes" in _run(["pactl", "get-sink-mute", st.sink_name]).lower()

    # Sources (microphone!)
    st.default_source = _run(["pactl", "get-default-source"]).strip()
    sources_short = _run(["pactl", "list", "short", "sources"])
    st.laptop_source_name = _find_laptop_mic(sources_short)
    for line in sources_short.splitlines():
        parts = line.split("\t")
        if len(parts) >= 2 and mac_us in parts[1].upper() and ".monitor" not in parts[1]:
            st.source_name = parts[1].strip()
            st.is_default_source = st.source_name == st.default_source
            break

    active_mic = st.source_name if (st.in_mic_profile and st.source_name) else st.default_source
    if active_mic:
        vm = re.search(r"(\d+)%", _run(["pactl", "get-source-volume", active_mic]))
        if vm:
            st.mic_volume_pct = max(0, min(150, int(vm.group(1))))
        st.mic_muted = "yes" in _run(["pactl", "get-source-mute", active_mic]).lower()

    st.autoswitch_headset = get_autoswitch_headset()
    return st


def set_card_profile(card_name: str, profile: str) -> bool:
    if not card_name or not profile:
        return False
    res = subprocess.run(["pactl", "set-card-profile", card_name, profile], capture_output=True, timeout=5.0)
    return res.returncode == 0


def set_default_sink(sink_name: str) -> bool:
    if not sink_name:
        return False
    res = subprocess.run(["pactl", "set-default-sink", sink_name], capture_output=True, timeout=5.0)
    return res.returncode == 0


def set_default_source(source_name: str) -> bool:
    if not source_name:
        return False
    res = subprocess.run(["pactl", "set-default-source", source_name], capture_output=True, timeout=5.0)
    return res.returncode == 0


def set_sink_volume(sink_name: str, pct: int) -> bool:
    if not sink_name:
        return False
    pct = max(0, min(100, int(pct)))
    res = subprocess.run(["pactl", "set-sink-volume", sink_name, f"{pct}%"], capture_output=True, timeout=3.0)
    return res.returncode == 0


def set_source_volume(source_name: str, pct: int) -> bool:
    if not source_name:
        return False
    pct = max(0, min(100, int(pct)))
    res = subprocess.run(["pactl", "set-source-volume", source_name, f"{pct}%"], capture_output=True, timeout=3.0)
    return res.returncode == 0


def toggle_sink_mute(sink_name: str) -> bool:
    if not sink_name:
        return False
    return subprocess.run(["pactl", "set-sink-mute", sink_name, "toggle"], capture_output=True, timeout=3.0).returncode == 0


def toggle_source_mute(source_name: str) -> bool:
    if not source_name:
        return False
    return subprocess.run(["pactl", "set-source-mute", source_name, "toggle"], capture_output=True, timeout=3.0).returncode == 0


def get_autoswitch_headset() -> bool:
    return "value: true" in _run(["wpctl", "settings", "bluetooth.autoswitch-to-headset-profile"]).lower()


def set_autoswitch_headset(enabled: bool) -> bool:
    val = "true" if enabled else "false"
    return (
        subprocess.run(
            ["wpctl", "settings", "--save", "bluetooth.autoswitch-to-headset-profile", val],
            capture_output=True,
            timeout=4.0,
        ).returncode
        == 0
    )


def switch_to_airpods_mic(mac: str) -> tuple[bool, str]:
    """Explicitly enable AirPods bidirectional HFP (preferring wideband mSBC) and select AirPods mic."""
    au = get_audio_status(mac)
    if not au.card_name:
        return False, "AirPods audio card not found"
    # WirePlumber 0.5 hides the HFP source unless autoswitch is enabled; flip to allow manual HFP selection
    if not au.available_profiles or not any("headset" in p for p in au.available_profiles):
        set_autoswitch_headset(True)
        # Re-read profiles after WirePlumber updates
        import time
        time.sleep(0.6)
        au = get_audio_status(mac)

    target_profile = au.best_hfp_profile
    ok = set_card_profile(au.card_name, target_profile)
    if not ok:
        return False, f"Could not switch profile to {target_profile} (reconnect AirPods to expose HFP mic)"
    import time
    time.sleep(0.45)
    au2 = get_audio_status(mac)
    if au2.source_name:
        set_default_source(au2.source_name)
    return True, target_profile


def switch_to_laptop_mic(mac: str, preferred_a2dp: str = "a2dp-sink") -> tuple[bool, str]:
    """Restore high-quality AAC stereo on AirPods and route input back to built-in laptop mic."""
    set_autoswitch_headset(False)
    au = get_audio_status(mac)
    if au.card_name:
        set_card_profile(au.card_name, preferred_a2dp)
    if au.laptop_source_name:
        set_default_source(au.laptop_source_name)
    return True, preferred_a2dp


def get_playing_players() -> list[str]:
    """Return list of MPRIS player names currently in Playing state."""
    out = _run(["playerctl", "-l"], timeout=2.0)
    playing: list[str] = []
    for name in out.splitlines():
        name = name.strip()
        if not name:
            continue
        st = _run(["playerctl", "-p", name, "status"], timeout=1.5).strip().lower()
        if st == "playing":
            playing.append(name)
    return playing


def pause_players(players: list[str]) -> None:
    for name in players:
        _run(["playerctl", "-p", name, "pause"], timeout=1.5)


def resume_players(players: list[str]) -> None:
    for name in players:
        _run(["playerctl", "-p", name, "play"], timeout=1.5)


def media_pause() -> None:
    _run(["playerctl", "-a", "pause"], timeout=2.0)


def media_play_if_paused() -> None:
    if _run(["playerctl", "status"], timeout=2.0).strip().lower() == "paused":
        _run(["playerctl", "play"], timeout=2.0)


def notify(title: str, body: str, urgency: str = "normal") -> None:
    subprocess.Popen(
        ["notify-send", "-a", "PodStudio", "-u", urgency, "-i", "audio-headphones-symbolic", title, body],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
