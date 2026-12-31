// What's inside both menus: batteries, modes and switches.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Slider} from 'resource:///org/gnome/shell/ui/slider.js';

/** For what matters less, over any theme. */
export const DIM = 180;

/** A row that isn't a button itself. */
export function row(vertical = false) {
    const item = new PopupMenu.PopupBaseMenuItem({
        activate: false, hover: false, can_focus: false, style_class: 'podstudio-row',
    });
    const box = new St.BoxLayout({x_expand: true, style_class: 'podstudio-box'});
    box.layout_manager.orientation = vertical
        ? Clutter.Orientation.VERTICAL : Clutter.Orientation.HORIZONTAL;
    item.add_child(box);
    return [item, box];
}

/** Painted, to take the colour of the theme's text. */
const Level = GObject.registerClass(
class PodStudioLevel extends St.DrawingArea {
    _init() {
        super._init({style_class: 'podstudio-level'});
        this._part = 0;
    }

    set(level) {
        this._part = level / 100;
        this.queue_repaint();
    }

    vfunc_repaint() {
        const cr = this.get_context();
        const [width, height] = this.get_surface_size();
        const color = this.get_theme_node().get_foreground_color();
        const r = height / 2;
        if (this.text_direction === Clutter.TextDirection.RTL) {
            cr.translate(width, 0);
            cr.scale(-1, 1);
        }
        for (const [part, alpha] of [[1, 0.2], [this._part, 1]]) {
            const end = Math.max(width * part, height);
            cr.newSubPath();
            cr.arc(end - r, r, r, -Math.PI / 2, Math.PI / 2);
            cr.arc(r, r, r, Math.PI / 2, Math.PI * 1.5);
            cr.closePath();
            cr.setSourceRGBA(color.red / 255, color.green / 255, color.blue / 255, color.alpha / 255 * alpha);
            cr.fill();
        }
        cr.$dispose();
    }
});

/** The part itself and its battery, one under the other. */
const Battery = GObject.registerClass(
class PodStudioBattery extends St.BoxLayout {
    _init(charging, alone) {
        super._init({style_class: 'podstudio-battery', x_expand: true});
        this.layout_manager.orientation = Clutter.Orientation.VERTICAL;
        const x_align = Clutter.ActorAlign.CENTER;
        this._picture = new St.Icon({
            style_class: alone ? 'podstudio-picture podstudio-alone' : 'podstudio-picture', x_align,
        });
        this._label = new St.Label({style_class: 'podstudio-small', opacity: DIM, x_align});
        this._value = new St.Label({style_class: 'podstudio-value', y_align: Clutter.ActorAlign.CENTER});
        this._charging = new St.Icon({gicon: charging, style_class: 'podstudio-charging'});
        const line = new St.BoxLayout({x_align});
        line.add_child(this._value);
        line.add_child(this._charging);
        this._level = new Level();
        this._level.x_align = x_align;
        for (const child of [this._picture, line, this._level, this._label])
            this.add_child(child);
    }

    update(battery) {
        this._label.text = battery.label;
        this._value.text = `${battery.old ? '~' : ''}${battery.level}%`;
        this._charging.visible = battery.charging;
        if (this._path !== battery.picture) {
            this._path = battery.picture;
            this._picture.gicon = battery.picture ? Gio.icon_new_for_string(battery.picture) : null;
        }
        this._picture.visible = !!battery.picture;
        this.opacity = battery.old ? 160 : 255;
        for (const actor of [this._value, this._level]) {
            if (battery.low)
                actor.add_style_class_name('podstudio-low');
            else
                actor.remove_style_class_name('podstudio-low');
        }
        this._level.set(battery.level);
    }
});

/** One of the parts of the modes' control. */
const ModeButton = GObject.registerClass(
class PodStudioMode extends St.Button {
    _init(mode, gicon, onClick) {
        const face = new St.BoxLayout({style_class: 'podstudio-mode'});
        face.layout_manager.orientation = Clutter.Orientation.VERTICAL;
        const x_align = Clutter.ActorAlign.CENTER;
        face.add_child(new St.Icon({gicon, style_class: 'podstudio-mode-icon', x_align}));
        face.add_child(new St.Label({text: mode.label, style_class: 'podstudio-small', x_align}));
        super._init({
            style_class: 'podstudio-mode-button', child: face, can_focus: true, x_expand: true,
            accessible_name: mode.label,
        });
        this.connect('clicked', onClick);
    }

    update(mode) {
        this.checked = mode.active;
    }
});

/** A switch that leaves the menu open. */
const Switch = GObject.registerClass(
class PodStudioSwitch extends PopupMenu.PopupSwitchMenuItem {
    activate() {
        this.toggle();
    }
});

export class Contents {
    constructor(client, icon) {
        this._client = client;
        this._icon = icon;
        this.section = new PopupMenu.PopupMenuSection();
        this._shape = null;
    }

    /** Before the menu it's in goes away. */
    stop() {
        this._stopSending();
    }

    update(panel) {
        // Made again only when there are other things to show, so nothing jumps under the pointer.
        const ids = list => list.map(e => `${e.id}:${e.label}`);
        const shape = JSON.stringify([
            ids(panel.batteries), ids(panel.modes), ids(panel.switches), !!panel.strength,
        ]);
        if (shape !== this._shape) {
            this._shape = shape;
            this._build(panel);
        }
        panel.batteries.forEach((b, i) => this._batteries[i].update(b));
        panel.modes.forEach((m, i) => this._modes[i].update(m));
        // Both tell about any change, also about these.
        this._setting = true;
        panel.switches.forEach((s, i) => this._switches[i].setToggleState(s.on));
        if (panel.strength && !this._dragging && !this._sending)
            this._slider.value = panel.strength.value / 100;
        this._setting = false;
    }

    _build(panel) {
        this._stopSending();
        this._dragging = false;
        this.section.removeAll();

        this._batteries = panel.batteries.map(
            (_, i, all) => new Battery(this._icon('charging'), all.length === 1));
        if (this._batteries.length) {
            const [item, box] = row();
            box.layout_manager.homogeneous = true;
            this._batteries.forEach(b => box.add_child(b));
            this.section.addMenuItem(item);
        }

        this._modes = panel.modes.map(mode => new ModeButton(
            mode, this._icon(mode.id), () => this._client.act(mode.id)));
        if (this._modes.length) {
            const [item, box] = row();
            box.add_style_class_name('podstudio-modes');
            box.layout_manager.homogeneous = true;
            this._modes.forEach(m => box.add_child(m));
            this.section.addMenuItem(item);
        }

        if (panel.strength)
            this._addStrength(panel.strength);

        this._switches = panel.switches.map(({id, label, on}) => {
            const item = new Switch(label, on);
            item.connect('toggled', (_, state) => {
                if (!this._setting)
                    this._client.switch(id, state);
            });
            this.section.addMenuItem(item);
            return item;
        });
    }

    _addStrength({label, less, more, value}) {
        const [item, box] = row();
        this._slider = new Slider(value / 100);
        this._slider.accessible_name = label;
        this._slider.connect('drag-begin', () => (this._dragging = true));
        this._slider.connect('drag-end', () => (this._dragging = false));
        this._slider.connect('notify::value', () => {
            if (!this._setting)
                this._sendSoon();
        });
        const end = text => new St.Label({
            text, style_class: 'podstudio-small', y_align: Clutter.ActorAlign.CENTER,
        });
        box.add_child(end(less));
        box.add_child(this._slider);
        box.add_child(end(more));
        this.section.addMenuItem(item);
    }

    // A few times a second while it moves, and always where it ends.
    _sendSoon() {
        this._sending ??= GLib.timeout_add(GLib.PRIORITY_DEFAULT, 150, () => {
            this._sending = null;
            this._client.setStrength(Math.round(this._slider.value * 100));
            return GLib.SOURCE_REMOVE;
        });
    }

    _stopSending() {
        if (this._sending)
            GLib.source_remove(this._sending);
        this._sending = null;
    }
}
