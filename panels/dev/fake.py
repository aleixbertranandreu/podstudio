#!/usr/bin/env python3
"""Stands in for PodStudio on the session bus, to work on the panels without headphones.

    fake.py [ready|low|max|away|none]

Never next to the real one: they'd ask for the same name.
"""
import json
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

NAME = "io.github.aleixbertranandreu.PodStudio"
PATH = "/io/github/aleixbertranandreu/PodStudio"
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


def battery(id, label, level, charging=False, old=False):
    return {"id": id, "label": label, "level": level, "charging": charging,
            "low": level <= 20 and not charging, "old": old}


class Fake:
    def __init__(self, scene):
        self.scene, self.mode, self.strength = scene, "adaptive", 40
        self.switches = {"conversation": True, "personalized_volume": False}
        self.here = scene not in ("away", "none")

    def panel(self):
        if self.scene == "none":
            return {"version": 1, "status": "none", "name": "PodStudio", "model": "", "shape": "buds",
                    "detail": "No headphones yet", "level": None, "low": False, "batteries": [],
                    "modes": [], "strength": None, "switches": [], "labels": LABELS}
        one = self.scene == "max"
        if one:
            batteries = [battery("headphones", "Battery", 88, True)]
        else:
            right = 12 if self.scene == "low" else 79
            batteries = [battery("left", "Left", 82), battery("right", "Right", right),
                         battery("case", "Case", 60, not self.here, self.here)]
        modes = [{"id": id, "label": label, "active": id == self.mode}
                 for id, label in MODES.items() if self.here and not (one and id == "adaptive")]
        level = min(b["level"] for b in batteries if b["id"] != "case") if self.here else None
        names = {"conversation": "Conversation awareness", "personalized_volume": "Personalized volume"}
        return {
            "version": 1, "status": "ready" if self.here else "away",
            "name": "AirPods Max" if one else "My AirPods", "model": "AirPods Max" if one else "AirPods Pro 3",
            "shape": "headphones" if one else "buds",
            "detail": MODES[self.mode] if self.here else "Not connected",
            "level": level, "low": level is not None and level <= 20, "batteries": batteries, "modes": modes,
            "strength": {"label": "Adaptive level", "less": "Less noise", "more": "More noise",
                         "value": self.strength} if self.here and self.mode == "adaptive" and not one else None,
            "switches": [{"id": id, "label": names[id], "on": on} for id, on in self.switches.items()
                         if self.here and not one],
            "labels": LABELS,
        }

    def call(self, conn, _sender, path, iface, method, args, reply):
        print(method, args.unpack(), flush=True)
        args = args.unpack()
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
        reply.return_value(None)
        change = GLib.Variant("(sa{sv}as)", (iface, {"State": self.state()}, []))
        conn.emit_signal(None, path, "org.freedesktop.DBus.Properties", "PropertiesChanged", change)

    def state(self):
        return GLib.Variant("s", json.dumps(self.panel()))

    def register(self, conn, _name):
        info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
        conn.register_object(PATH, info, self.call, lambda *_: self.state(), None)


fake = Fake(sys.argv[1] if len(sys.argv) > 1 else "ready")
if fake.scene == "max":
    fake.mode = "anc"
Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.DO_NOT_QUEUE, fake.register, None,
                 lambda *_: sys.exit("PodStudio is already running"))
GLib.MainLoop().run()
