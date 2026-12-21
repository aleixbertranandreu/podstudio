"""Apple Accessory Protocol (AAP / AACP) client over Bluetooth L2CAP PSM 0x1001.

Pure Python implementation using AF_BLUETOOTH / BTPROTO_L2CAP with zero external
dependencies. Protocol definitions referenced from the open-source LibrePods
documentation (https://github.com/librepods-org/librepods).
"""

from __future__ import annotations

import dataclasses
import socket
import threading
import time
from collections import deque
from typing import Callable, Optional

AAP_PSM = 0x1001

# Framing & initialization packets
HEADER = bytes([0x04, 0x00, 0x04, 0x00])
PKT_HANDSHAKE = bytes([
    0x00, 0x00, 0x04, 0x00, 0x01, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
])
PKT_SET_FEATURES = bytes([
    0x04, 0x00, 0x04, 0x00, 0x4D, 0x00, 0xFF, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
])
PKT_REQUEST_NOTIFICATIONS = bytes([
    0x04, 0x00, 0x04, 0x00, 0x0F, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
])

# Incoming/outgoing opcodes (little-endian uint16 after HEADER)
OP_BATTERY = 0x0004
OP_EAR_DETECTION = 0x0006
OP_CONTROL = 0x0009
OP_METADATA = 0x001D
OP_CONVERSATION_ALERT = 0x004B

# Control command identifiers (OP_CONTROL)
CMD_MIC_MODE = 0x01               # 0=Auto, 1=Right, 2=Left
CMD_OWNS_CONNECTION = 0x06        # 0=No, 1=Yes
CMD_LISTENING_MODE = 0x0D         # 1=Off, 2=ANC, 3=Transparency, 4=Adaptive
CMD_LISTENING_MODE_CONFIGS = 0x1A # Bitmask: 1=Off, 2=ANC, 4=Transparency, 8=Adaptive
CMD_ONE_BUD_ANC = 0x1B            # 1=On, 2=Off
CMD_CHIME_VOLUME = 0x1F           # 0..100
CMD_ADAPTIVE_VOLUME = 0x26        # 1=On, 2=Off
CMD_CONVERSATION_DETECT = 0x28    # 1=On, 2=Off
CMD_AUTO_ANC_STRENGTH = 0x2E      # 0..100

# Listening modes
MODE_OFF = 0x01
MODE_ANC = 0x02
MODE_TRANSPARENCY = 0x03
MODE_ADAPTIVE = 0x04

LISTENING_MODE_NAMES = {
    MODE_OFF: "Off",
    MODE_ANC: "Noise Cancellation",
    MODE_TRANSPARENCY: "Transparency",
    MODE_ADAPTIVE: "Adaptive",
}

LISTENING_MODE_SHORT = {
    MODE_OFF: "Off",
    MODE_ANC: "ANC",
    MODE_TRANSPARENCY: "Transparency",
    MODE_ADAPTIVE: "Adaptive",
}

# Listening mode bitmask bits (CMD_LISTENING_MODE_CONFIGS)
MODE_BIT = {
    MODE_OFF: 0x01,
    MODE_ANC: 0x02,
    MODE_TRANSPARENCY: 0x04,
    MODE_ADAPTIVE: 0x08,
}

# Mic modes (CMD_MIC_MODE)
MIC_AUTO = 0x00
MIC_RIGHT = 0x01
MIC_LEFT = 0x02

MIC_MODE_NAMES = {
    MIC_AUTO: "Auto",
    MIC_LEFT: "Left",
    MIC_RIGHT: "Right",
}

# Battery component IDs & statuses
BAT_SINGLE = 0x01
BAT_RIGHT = 0x02
BAT_LEFT = 0x04
BAT_CASE = 0x08

BAT_STATUS_UNKNOWN = 0x00
BAT_STATUS_CHARGING = 0x01
BAT_STATUS_DISCHARGING = 0x02
BAT_STATUS_DISCONNECTED = 0x04

# Ear detection values
EAR_IN_EAR = 0x00
EAR_OUT_OF_EAR = 0x01
EAR_IN_CASE = 0x02

EAR_LABELS = {
    EAR_IN_EAR: "In Ear",
    EAR_OUT_OF_EAR: "Out of Ear",
    EAR_IN_CASE: "In Case",
}


@dataclasses.dataclass
class BatteryInfo:
    level: Optional[int] = None
    status: int = BAT_STATUS_UNKNOWN

    @property
    def charging(self) -> bool:
        return self.status == BAT_STATUS_CHARGING

    @property
    def available(self) -> bool:
        return self.level is not None and 0 <= self.level <= 100 and self.status != BAT_STATUS_DISCONNECTED

    def to_dict(self) -> dict:
        return {"level": self.level, "status": self.status, "charging": self.charging, "available": self.available}

    @staticmethod
    def from_dict(d: dict) -> "BatteryInfo":
        return BatteryInfo(level=d.get("level"), status=int(d.get("status", BAT_STATUS_UNKNOWN)))


@dataclasses.dataclass
class AAPState:
    aap_connected: bool = False
    last_error: str = ""
    left: BatteryInfo = dataclasses.field(default_factory=BatteryInfo)
    right: BatteryInfo = dataclasses.field(default_factory=BatteryInfo)
    case: BatteryInfo = dataclasses.field(default_factory=BatteryInfo)
    primary_ear: int = EAR_OUT_OF_EAR
    secondary_ear: int = EAR_OUT_OF_EAR
    ear_data_received: bool = False
    listening_mode: Optional[int] = None
    listening_mode_configs: int = 0x0E  # ANC + Transparency + Adaptive default
    auto_anc_strength: int = 50
    chime_volume: int = 100
    conversation_detect: Optional[bool] = None
    adaptive_volume: Optional[bool] = None
    one_bud_anc: Optional[bool] = None
    mic_mode: Optional[int] = None
    speaking_detected: bool = False
    metadata_strings: list[str] = dataclasses.field(default_factory=list)
    firmware: str = ""
    model_number: str = ""
    serial: str = ""
    device_name: str = ""
    last_update_ts: float = 0.0

    @property
    def any_in_ear(self) -> bool:
        if not self.ear_data_received:
            return False
        return self.primary_ear == EAR_IN_EAR or self.secondary_ear == EAR_IN_EAR

    @property
    def in_ear_count(self) -> int:
        if not self.ear_data_received:
            return 0
        return sum(1 for e in (self.primary_ear, self.secondary_ear) if e == EAR_IN_EAR)

    @property
    def both_in_case(self) -> bool:
        return self.ear_data_received and self.primary_ear == EAR_IN_CASE and self.secondary_ear == EAR_IN_CASE

    @property
    def min_bud_battery(self) -> Optional[int]:
        levels = [b.level for b in (self.left, self.right) if b.available and b.level is not None]
        return min(levels) if levels else None

    def snapshot(self) -> "AAPState":
        return dataclasses.replace(
            self,
            left=dataclasses.replace(self.left),
            right=dataclasses.replace(self.right),
            case=dataclasses.replace(self.case),
            metadata_strings=list(self.metadata_strings),
        )

    def to_dict(self) -> dict:
        return {
            "aap_connected": self.aap_connected,
            "last_error": self.last_error,
            "left": self.left.to_dict(),
            "right": self.right.to_dict(),
            "case": self.case.to_dict(),
            "primary_ear": self.primary_ear,
            "secondary_ear": self.secondary_ear,
            "ear_data_received": self.ear_data_received,
            "listening_mode": self.listening_mode,
            "listening_mode_configs": self.listening_mode_configs,
            "auto_anc_strength": self.auto_anc_strength,
            "chime_volume": self.chime_volume,
            "conversation_detect": self.conversation_detect,
            "adaptive_volume": self.adaptive_volume,
            "one_bud_anc": self.one_bud_anc,
            "mic_mode": self.mic_mode,
            "speaking_detected": self.speaking_detected,
            "firmware": self.firmware,
            "model_number": self.model_number,
            "serial": self.serial,
            "device_name": self.device_name,
            "last_update_ts": self.last_update_ts,
        }

    @staticmethod
    def from_dict(d: dict) -> "AAPState":
        if not d:
            return AAPState()
        return AAPState(
            aap_connected=bool(d.get("aap_connected", False)),
            last_error=str(d.get("last_error", "")),
            left=BatteryInfo.from_dict(d.get("left", {})),
            right=BatteryInfo.from_dict(d.get("right", {})),
            case=BatteryInfo.from_dict(d.get("case", {})),
            primary_ear=int(d.get("primary_ear", EAR_OUT_OF_EAR)),
            secondary_ear=int(d.get("secondary_ear", EAR_OUT_OF_EAR)),
            ear_data_received=bool(d.get("ear_data_received", False)),
            listening_mode=d.get("listening_mode"),
            listening_mode_configs=int(d.get("listening_mode_configs", 0x0E)),
            auto_anc_strength=int(d.get("auto_anc_strength", 50)),
            chime_volume=int(d.get("chime_volume", 100)),
            conversation_detect=d.get("conversation_detect"),
            adaptive_volume=d.get("adaptive_volume"),
            one_bud_anc=d.get("one_bud_anc"),
            mic_mode=d.get("mic_mode"),
            speaking_detected=bool(d.get("speaking_detected", False)),
            firmware=str(d.get("firmware", "")),
            model_number=str(d.get("model_number", "")),
            serial=str(d.get("serial", "")),
            device_name=str(d.get("device_name", "")),
            last_update_ts=float(d.get("last_update_ts", 0.0)),
        )


def build_control_packet(ident: int, data1: int, data2: int = 0, data3: int = 0, data4: int = 0) -> bytes:
    return HEADER + bytes([0x09, 0x00, ident & 0xFF, data1 & 0xFF, data2 & 0xFF, data3 & 0xFF, data4 & 0xFF])


def parse_metadata_strings(payload: bytes) -> list[str]:
    strings: list[str] = []
    for chunk in payload.split(b"\x00"):
        if len(chunk) < 2:
            continue
        try:
            text = chunk.decode("utf-8", errors="ignore").strip()
        except Exception:
            continue
        cleaned = "".join(ch for ch in text if 32 <= ord(ch) < 127 or ch.isalnum() or ch in " -_'’./()")
        cleaned = cleaned.strip()
        if len(cleaned) >= 2 and any(c.isalnum() for c in cleaned):
            strings.append(cleaned)
    return strings


class AAPClient:
    """Thread-safe AAP client managing an L2CAP PSM 0x1001 session."""

    def __init__(
        self,
        on_state: Callable[[AAPState], None],
        on_packet: Optional[Callable[[str, bytes], None]] = None,
    ) -> None:
        self._on_state = on_state
        self._on_packet = on_packet
        self._lock = threading.Lock()
        self._sock: Optional[socket.socket] = None
        self._stop_event = threading.Event()
        self._thread: Optional[threading.Thread] = None
        self._mac: Optional[str] = None
        self._state = AAPState()
        self.packet_log: deque[str] = deque(maxlen=40)

    @property
    def state(self) -> AAPState:
        with self._lock:
            return self._state.snapshot()

    @property
    def mac(self) -> Optional[str]:
        return self._mac

    def start(self, mac: str) -> None:
        self.stop()
        self._mac = mac.upper()
        self._stop_event = threading.Event()
        with self._lock:
            self._state = AAPState()
        self._thread = threading.Thread(target=self._run_loop, args=(self._mac, self._stop_event), daemon=True)
        self._thread.start()

    def stop(self) -> None:
        self._stop_event.set()
        sock = self._sock
        self._sock = None
        if sock is not None:
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                sock.close()
            except OSError:
                pass
        if self._thread is not None and self._thread.is_alive():
            self._thread.join(timeout=1.0)
        self._thread = None
        with self._lock:
            was = self._state.aap_connected
            self._state.aap_connected = False
        if was:
            self._emit()

    def _emit(self) -> None:
        snap = self.state
        try:
            self._on_state(snap)
        except Exception:
            pass

    def _log_packet(self, direction: str, data: bytes) -> None:
        entry = f"{direction} {data.hex(' ')}"
        self.packet_log.append(entry)
        if self._on_packet is not None:
            try:
                self._on_packet(direction, data)
            except Exception:
                pass

    def send_raw(self, data: bytes) -> bool:
        sock = self._sock
        if sock is None:
            return False
        try:
            sock.send(data)
            self._log_packet("TX", data)
            return True
        except OSError as exc:
            with self._lock:
                self._state.last_error = str(exc)
            return False

    def set_listening_mode(self, mode: int) -> bool:
        if mode not in LISTENING_MODE_NAMES:
            return False
        ok = self.send_raw(build_control_packet(CMD_LISTENING_MODE, mode))
        if ok:
            with self._lock:
                self._state.listening_mode = mode
            self._emit()
        return ok

    def set_listening_mode_configs(self, mask: int) -> bool:
        mask = mask & 0x0F
        if mask == 0:
            return False
        ok = self.send_raw(build_control_packet(CMD_LISTENING_MODE_CONFIGS, mask))
        if ok:
            with self._lock:
                self._state.listening_mode_configs = mask
            self._emit()
        return ok

    def set_auto_anc_strength(self, level: int) -> bool:
        level = max(0, min(100, int(level)))
        ok = self.send_raw(build_control_packet(CMD_AUTO_ANC_STRENGTH, level))
        if ok:
            with self._lock:
                self._state.auto_anc_strength = level
            self._emit()
        return ok

    def set_chime_volume(self, level: int) -> bool:
        level = max(0, min(100, int(level)))
        ok = self.send_raw(build_control_packet(CMD_CHIME_VOLUME, level))
        if ok:
            with self._lock:
                self._state.chime_volume = level
            self._emit()
        return ok

    def set_conversation_detect(self, enabled: bool) -> bool:
        ok = self.send_raw(build_control_packet(CMD_CONVERSATION_DETECT, 0x01 if enabled else 0x02))
        if ok:
            with self._lock:
                self._state.conversation_detect = enabled
            self._emit()
        return ok

    def set_adaptive_volume(self, enabled: bool) -> bool:
        ok = self.send_raw(build_control_packet(CMD_ADAPTIVE_VOLUME, 0x01 if enabled else 0x02))
        if ok:
            with self._lock:
                self._state.adaptive_volume = enabled
            self._emit()
        return ok

    def set_one_bud_anc(self, enabled: bool) -> bool:
        ok = self.send_raw(build_control_packet(CMD_ONE_BUD_ANC, 0x01 if enabled else 0x02))
        if ok:
            with self._lock:
                self._state.one_bud_anc = enabled
            self._emit()
        return ok

    def set_mic_mode(self, mode: int) -> bool:
        if mode not in MIC_MODE_NAMES:
            return False
        ok = self.send_raw(build_control_packet(CMD_MIC_MODE, mode))
        if ok:
            with self._lock:
                self._state.mic_mode = mode
            self._emit()
        return ok

    def set_owns_connection(self, owns: bool) -> bool:
        return self.send_raw(build_control_packet(CMD_OWNS_CONNECTION, 0x01 if owns else 0x00))

    def cycle_listening_mode(self) -> Optional[int]:
        """Cycle through enabled modes in listening_mode_configs bitmask."""
        st = self.state
        if not st.aap_connected:
            return None
        order = [MODE_ANC, MODE_TRANSPARENCY, MODE_ADAPTIVE, MODE_OFF]
        enabled = [m for m in order if st.listening_mode_configs & MODE_BIT[m]] or [MODE_ANC, MODE_TRANSPARENCY]
        if st.listening_mode in enabled:
            idx = (enabled.index(st.listening_mode) + 1) % len(enabled)
            nxt = enabled[idx]
        else:
            nxt = enabled[0]
        if self.set_listening_mode(nxt):
            return nxt
        return None

    def _run_loop(self, mac: str, stop_ev: threading.Event) -> None:
        while not stop_ev.is_set():
            sock: Optional[socket.socket] = None
            try:
                sock = socket.socket(socket.AF_BLUETOOTH, socket.SOCK_SEQPACKET, socket.BTPROTO_L2CAP)
                sock.settimeout(4.0)
                sock.connect((mac, AAP_PSM))
                self._sock = sock
                with self._lock:
                    self._state.aap_connected = True
                    self._state.last_error = ""
                    self._state.last_update_ts = time.time()
                self._emit()

                for pkt, delay in (
                    (PKT_HANDSHAKE, 0.15),
                    (PKT_SET_FEATURES, 0.15),
                    (PKT_REQUEST_NOTIFICATIONS, 0.10),
                ):
                    if stop_ev.is_set():
                        return
                    self.send_raw(pkt)
                    time.sleep(delay)

                sock.settimeout(2.0)
                while not stop_ev.is_set():
                    try:
                        data = sock.recv(2048)
                    except socket.timeout:
                        continue
                    if not data:
                        break
                    self._log_packet("RX", data)
                    self._handle_packet(data)
            except OSError as exc:
                with self._lock:
                    self._state.aap_connected = False
                    self._state.last_error = str(exc)
                self._emit()
            finally:
                if self._sock is sock:
                    self._sock = None
                if sock is not None:
                    try:
                        sock.close()
                    except OSError:
                        pass
                with self._lock:
                    changed = self._state.aap_connected
                    self._state.aap_connected = False
                if changed:
                    self._emit()

            if stop_ev.is_set():
                return
            stop_ev.wait(3.0)

    def _handle_packet(self, data: bytes) -> None:
        if len(data) < 6 or data[:4] != HEADER:
            return
        opcode = data[4] | (data[5] << 8)
        updated = False

        with self._lock:
            self._state.last_update_ts = time.time()

            if opcode == OP_BATTERY and len(data) >= 7:
                count = data[6]
                offset = 7
                for _ in range(count):
                    if offset + 4 > len(data):
                        break
                    comp = data[offset]
                    level = data[offset + 2]
                    status = data[offset + 3]
                    offset += 5
                    # Ignore 0% when disconnected (0x04) — e.g. charging case lid closed
                    if status == BAT_STATUS_DISCONNECTED and level == 0:
                        info = BatteryInfo(level=None, status=BAT_STATUS_DISCONNECTED)
                    else:
                        clean_level = level if 0 <= level <= 100 else None
                        info = BatteryInfo(level=clean_level, status=status)
                    if comp == BAT_LEFT:
                        self._state.left = info
                        updated = True
                    elif comp == BAT_RIGHT:
                        self._state.right = info
                        updated = True
                    elif comp == BAT_CASE:
                        self._state.case = info
                        updated = True
                    elif comp == BAT_SINGLE:
                        self._state.left = info
                        self._state.right = info
                        updated = True

            elif opcode == OP_EAR_DETECTION and len(data) >= 8:
                self._state.primary_ear = data[6]
                self._state.secondary_ear = data[7]
                self._state.ear_data_received = True
                updated = True

            elif opcode == OP_CONTROL and len(data) >= 8:
                ident = data[6]
                val = data[7]
                if ident == CMD_LISTENING_MODE and val in LISTENING_MODE_NAMES:
                    self._state.listening_mode = val
                    updated = True
                elif ident == CMD_LISTENING_MODE_CONFIGS:
                    self._state.listening_mode_configs = val & 0x0F
                    updated = True
                elif ident == CMD_AUTO_ANC_STRENGTH and 0 <= val <= 100:
                    self._state.auto_anc_strength = val
                    updated = True
                elif ident == CMD_CHIME_VOLUME and 0 <= val <= 100:
                    self._state.chime_volume = val
                    updated = True
                elif ident == CMD_CONVERSATION_DETECT and val in (0x01, 0x02):
                    enabled = val == 0x01
                    self._state.conversation_detect = enabled
                    if not enabled:
                        self._state.speaking_detected = False
                    updated = True
                elif ident == CMD_ADAPTIVE_VOLUME and val in (0x01, 0x02):
                    self._state.adaptive_volume = val == 0x01
                    updated = True
                elif ident == CMD_ONE_BUD_ANC and val in (0x01, 0x02):
                    self._state.one_bud_anc = val == 0x01
                    updated = True
                elif ident == CMD_MIC_MODE and val in MIC_MODE_NAMES:
                    self._state.mic_mode = val
                    updated = True

            elif opcode == OP_METADATA and len(data) > 10:
                strings = parse_metadata_strings(data[6:])
                if strings:
                    self._state.metadata_strings = strings
                    for s in strings:
                        if s.startswith("A") and len(s) == 5 and s[1:].isdigit():
                            self._state.model_number = s
                        elif s.count(".") >= 1 and s[0].isdigit() and all(c.isdigit() or c == "." for c in s):
                            # Prefer real AirPods firmware over generic "1.0.0"
                            if s != "1.0.0" and len(s) <= 24:
                                self._state.firmware = s
                            elif not self._state.firmware:
                                self._state.firmware = s
                        elif s.isalnum() and 10 <= len(s) <= 12 and s.isupper():
                            if not self._state.serial:
                                self._state.serial = s
                        elif "AirPods" in s or "Beats" in s:
                            self._state.device_name = s
                    updated = True

            elif opcode == OP_CONVERSATION_ALERT and len(data) >= 10:
                # Format: 04 00 04 00 4B 00 02 00 01 [level]
                # level 0x01/0x02 = started speaking, 0x03 = stopped speaking
                if self._state.conversation_detect is False:
                    self._state.speaking_detected = False
                elif data[6] == 0x02 and data[8] == 0x01:
                    level = data[9]
                    self._state.speaking_detected = level in (0x01, 0x02)
                updated = True

        if updated:
            self._emit()
