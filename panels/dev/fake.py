#!/usr/bin/env python3
"""Stands in for PodStudio, to work on the panels without headphones: on the session bus and,
for the `podstudio` command, on its socket.

    fake.py [ready|low|max|beats|away|none]

Never next to the real one: use another session, as in `dbus-run-session`, with a
XDG_RUNTIME_DIR of its own.
"""
import json
import os
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

NAME = "io.github.aleixbertranandreu.PodStudio"
PATH = "/io/github/aleixbertranandreu/PodStudio"
IFACE = "io.github.aleixbertranandreu.PodStudio1"
XML = """<node><interface name="io.github.aleixbertranandreu.PodStudio1">
<property name="State" type="s" access="read"/>
<method name="Act"><arg type="s" direction="in"/></method>
<method name="Switch"><arg type="s" direction="in"/><arg type="b" direction="in"/></method>
<method name="SetStrength"><arg type="u" direction="in"/></method>
<method name="ToggleWindow"/><method name="ShowPanel"/><method name="HidePanel"/>
</interface></node>"""

MODES = {"off": "Off", "transparency": "Transparency", "adaptive": "Adaptive", "anc": "Cancellation"}
LABELS = {
    "open": "Open PodStudio",
    "connect": "Connect",
    "connecting": "Connecting…",
    "disconnect": "Disconnect",
    "noise": "Noise control",
}

# The longest words any language has, to see that they fit.
LONG = {
    "Off": "Desactivado", "Transparency": "Transparència", "Adaptive": "Adaptativo",
    "Cancellation": "Cancel·lació", "Open PodStudio": "Obrir PodStudio", "Connect": "Conectar",
    "Disconnect": "Desconectar", "Left": "Izquierdo", "Right": "Derecho", "Case": "Estuche",
    "Conversation awareness": "Detección de conversación",
    "Personalized volume": "Volumen personalizado", "Spatial Audio": "Audio espacial", "Less noise": "Menos ruido",
    "More noise": "Menys soroll", "My AirPods": "AirPods Pro de Maria del Carme i Joan-Antoni",
}


def longer(value):
    if isinstance(value, dict):
        return {key: longer(v) for key, v in value.items()}
    if isinstance(value, list):
        return [longer(v) for v in value]
    return LONG.get(value, value) if isinstance(value, str) else value


PICTURES = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "devices")


def battery(id, label, level, charging=False, old=False, family="airpods_pro"):
    return {"id": id, "label": label, "level": level, "charging": charging,
            "low": level <= 20 and not charging, "old": old,
            "picture": None if "plain" in sys.argv[2:] else f"{PICTURES}/{family}-{id}.png"}


class Fake:
    def __init__(self, scene):
        self.scene, self.mode, self.strength = scene, "adaptive", 40
        self.switches = {"conversation": True, "personalized_volume": False, "spatial": True}
        self.bus, self.watching, self.conns = None, [], []
        self.here = scene not in ("away", "none")

    def panel(self):
        return longer(self.english()) if "long" in sys.argv[2:] else self.english()

    def english(self):
        if self.scene == "none":
            return {"version": 1, "status": "none", "name": "PodStudio", "model": "", "shape": "buds",
                    "detail": "No headphones yet", "level": None, "low": False, "batteries": [],
                    "modes": [], "strength": None, "switches": [], "labels": LABELS}
        one, beats = self.scene == "max", self.scene == "beats"
        if one:
            batteries = [battery("headphones", "Battery", 88, True, family="airpods_max")]
        else:
            right = 12 if self.scene == "low" else 79
            family = "beats_fit" if beats else "airpods_pro"
            batteries = [battery("left", "Left", 82, family=family), battery("right", "Right", right, family=family),
                         battery("case", "Case", 60, not self.here, self.here, family)]
        modes = [{"id": id, "label": label, "active": id == self.mode}
                 for id, label in MODES.items() if self.here and not ((one or beats) and id == "adaptive")]
        level = min(b["level"] for b in batteries if b["id"] != "case") if self.here else None
        names = {"conversation": "Conversation awareness", "personalized_volume": "Personalized volume",
                 "spatial": "Spatial Audio"}
        return {
            "version": 1, "status": "ready" if self.here else "away",
            "name": "AirPods Max" if one else "Beats Fit Pro" if beats else "My AirPods",
            "model": "AirPods Max" if one else "Beats Fit Pro" if beats else "AirPods Pro 3",
            "shape": "headphones" if one else "buds",
            "detail": MODES[self.mode] if self.here else "Not connected",
            "level": level, "low": level is not None and level <= 20, "batteries": batteries, "modes": modes,
            "strength": {"label": "Adaptive level", "less": "Less noise", "more": "More noise",
                         "value": self.strength} if self.here and self.mode == "adaptive" and not one else None,
            "switches": [{"id": id, "label": names[id], "on": on} for id, on in self.switches.items()
                         if self.here and (id == "spatial" or not (one or beats))],
            "labels": LABELS,
        }

    def call(self, _conn, _sender, _path, _iface, method, args, reply):
        self.do(method, *args.unpack())
        reply.return_value(None)

    def do(self, method, *args):
        print(method, args, flush=True)
        if method == "Act":
            if args[0] in MODES:
                self.mode = args[0]
            elif args[0] == "cycle":
                ids = list(MODES)
                self.mode = ids[(ids.index(self.mode) + 1) % len(ids)]
            else:
                self.here = args[0] == "connect"
        elif method == "Switch":
            self.switches[args[0]] = args[1]
        elif method == "SetStrength":
            self.strength = args[0]
        if self.bus:
            change = GLib.Variant("(sa{sv}as)", (IFACE, {"State": self.state()}, []))
            self.bus.emit_signal(None, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", change)
        for out in self.watching:
            self.say(out)

    def say(self, out):
        out.write_all((json.dumps(self.panel()) + "\n").encode(), None)

    def on_command(self, _service, conn, _source):
        """Answers the `podstudio` command, one line at a time."""
        self.conns.append(conn)
        reader = Gio.DataInputStream.new(conn.get_input_stream())
        line = json.loads(reader.read_line_utf8(None)[0])
        out, action = conn.get_output_stream(), line["action"]
        if action == "watch":
            self.watching.append(out)
            self.say(out)
            return True
        modes = {1: "off", 2: "anc", 3: "transparency", 4: "adaptive"}
        match action:
            case "set_mode": self.do("Act", modes[line["mode"]])
            case "cycle_mode": self.do("Act", "cycle")
            case "connect" | "disconnect": self.do("Act", action)
            case "set_conversation": self.do("Switch", "conversation", line["enabled"])
            case "set_adaptive_volume": self.do("Switch", "personalized_volume", line["enabled"])
            case "set_spatial": self.do("Switch", "spatial", line["enabled"])
            case "set_adaptive_strength": self.do("SetStrength", line["value"])
            case "toggle_popover": self.do("ToggleWindow")
        out.write_all(b'{"ok": true}\n', None)
        conn.close(None)
        return True

    def listen(self):
        path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "podstudio", "cmd.sock")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if os.path.exists(path):
            os.remove(path)
        service = Gio.SocketService()
        service.add_address(Gio.UnixSocketAddress.new(path), Gio.SocketType.STREAM,
                            Gio.SocketProtocol.DEFAULT, None)
        service.connect("incoming", self.on_command)
        service.start()
        return service

    def state(self):
        return GLib.Variant("s", json.dumps(self.panel()))

    def register(self, conn, _name):
        self.bus = conn
        # Now it's sure that it isn't next to the real one.
        self.service = self.listen()
        info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
        conn.register_object(PATH, info, self.call, lambda *_: self.state(), None)


fake = Fake(sys.argv[1] if len(sys.argv) > 1 else "ready")
if fake.scene in ("max", "beats"):
    fake.mode = "anc"
Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.DO_NOT_QUEUE, fake.register, None,
                 lambda *_: sys.exit("PodStudio is already running"))
GLib.MainLoop().run()
