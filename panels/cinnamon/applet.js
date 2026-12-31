// PodStudio for Cinnamon. What it shows comes from the session bus: see docs/panels.md.

const Applet = imports.ui.applet;
const Clutter = imports.gi.Clutter;
const Gio = imports.gi.Gio;
const GLib = imports.gi.GLib;
const Main = imports.ui.main;
const Mainloop = imports.mainloop;
const PopupMenu = imports.ui.popupMenu;
const St = imports.gi.St;
const Util = imports.misc.util;

const NAME = 'io.github.aleixbertranandreu.PodStudio';
const PATH = '/io/github/aleixbertranandreu/PodStudio';
const IFACE = 'io.github.aleixbertranandreu.PodStudio1';
const XML = `<node><interface name="${IFACE}">
  <property name="State" type="s" access="read"/>
</interface></node>`;

const WORDS = {
    es: ['PodStudio no está abierto', 'Abrir PodStudio'],
    ca: ['PodStudio no està obert', 'Obre PodStudio'],
}[(GLib.get_language_names()[0] || '').slice(0, 2)] || ["PodStudio isn't running", 'Open PodStudio'];

/** For what matters less, over any theme. */
const DIM = 180;

const isHere = panel => !!panel && ['connecting', 'ready'].includes(panel.status);

/** A row that isn't a button itself. */
function row(menu, params = {}) {
    const item = new PopupMenu.PopupBaseMenuItem({activate: false, hover: false, focusOnHover: false});
    const box = new St.BoxLayout({style_class: 'podstudio-box', ...params});
    item.addActor(box, {expand: true, span: -1});
    menu.addMenuItem(item);
    return box;
}

/** Columns of the same width. */
function columns(menu, actors, spacing, style_class = '') {
    const box = new St.Widget({
        style_class, layout_manager: new Clutter.BoxLayout({homogeneous: true, spacing}), x_expand: true,
    });
    for (const actor of actors) {
        actor.x_expand = true;
        box.add_child(actor);
    }
    row(menu).add(box, {expand: true, x_fill: true});
}

function small(text) {
    return new St.Label({text, style_class: 'podstudio-small'});
}

class Battery {
    constructor(icon, alone) {
        this.actor = new St.BoxLayout({vertical: true, style_class: 'podstudio-battery'});
        this._size = alone ? 96 : 64;
        this._picture = new St.Bin();
        this._label = small('');
        this._label.opacity = DIM;
        this._value = new St.Label({style_class: 'podstudio-value'});
        this._charging = new St.Icon({gicon: icon, icon_type: St.IconType.SYMBOLIC, icon_size: 12});
        const line = new St.BoxLayout();
        line.add_actor(this._value);
        line.add(this._charging, {y_fill: false, y_align: St.Align.MIDDLE});
        // Painted, to take the colour of the theme's text.
        this._level = new St.DrawingArea({style_class: 'podstudio-level'});
        this._level.connect('repaint', area => this._paint(area));
        this._part = 0;
        for (const child of [this._picture, line, this._level, this._label])
            this.actor.add(child, {x_fill: false, x_align: St.Align.MIDDLE});
    }

    update({label, level, charging, low, old, picture}) {
        if (picture !== this._path) {
            this._path = picture;
            this._picture.set_child(picture ? new St.Icon({
                gicon: Gio.icon_new_for_string(picture), icon_type: St.IconType.FULLCOLOR, icon_size: this._size,
            }) : null);
        }
        this._picture.visible = !!picture;
        this._label.text = label;
        this._value.text = `${old ? '~' : ''}${level}%`;
        this._charging.visible = charging;
        this.actor.opacity = old ? 160 : 255;
        for (const actor of [this._value, this._level])
            mark(actor, low);
        this._part = level / 100;
        this._level.queue_repaint();
    }

    _paint(area) {
        const cr = area.get_context();
        const [width, height] = area.get_surface_size();
        const color = area.get_theme_node().get_foreground_color();
        const r = height / 2;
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
}

function mark(actor, low) {
    if (low)
        actor.add_style_class_name('podstudio-low');
    else
        actor.remove_style_class_name('podstudio-low');
}

class PodStudioApplet extends Applet.TextIconApplet {
    constructor(metadata, orientation, height, id) {
        super(orientation, height, id);
        this._path = metadata.path;
        this._icons = {};
        this._panel = null;
        this._shape = null;
        this.setAllowedLayout(Applet.AllowedLayout.BOTH);

        this.menuManager = new PopupMenu.PopupMenuManager(this);
        this.menu = new Applet.AppletPopupMenu(this, orientation);
        this.menu.box.add_style_class_name('podstudio-menu');
        this.menuManager.addMenu(this.menu);

        this._cancellable = new Gio.Cancellable();
        this._proxy = new Gio.DBusProxy({
            g_connection: Gio.DBus.session,
            g_name: NAME,
            g_object_path: PATH,
            g_interface_name: IFACE,
            g_interface_info: Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0],
            g_flags: Gio.DBusProxyFlags.DO_NOT_AUTO_START,
        });
        this._signals = [
            this._proxy.connect('g-properties-changed', () => this._changed()),
            this._proxy.connect('notify::g-name-owner', () => this._changed()),
        ];
        this._proxy.init_async(GLib.PRIORITY_DEFAULT, this._cancellable, (proxy, result) => {
            try {
                proxy.init_finish(result);
                this._changed();
            } catch (e) {
                if (!e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    global.logError(e);
            }
        });
        this._show();
    }

    on_applet_clicked() {
        this.menu.toggle();
    }

    // Changes the mode, without opening anything.
    on_applet_middle_clicked() {
        if (this._panel)
            this._act('cycle');
    }

    on_orientation_changed(orientation) {
        this.menu.destroy();
        this.menu = new Applet.AppletPopupMenu(this, orientation);
        this.menu.box.add_style_class_name('podstudio-menu');
        this.menuManager.addMenu(this.menu);
        this._shape = null;
        this._show();
    }

    on_applet_removed_from_panel() {
        this._stopSending();
        this._cancellable.cancel();
        this._signals.forEach(id => this._proxy.disconnect(id));
        if (this._owner)
            this._send('HidePanel');
    }

    _icon(name) {
        return this._icons[name] = this._icons[name] ||
            Gio.icon_new_for_string(this._iconPath(name));
    }

    _iconPath(name) {
        return `${this._path}/icons/podstudio-${name}-symbolic.svg`;
    }

    _changed() {
        const owner = this._proxy.g_name_owner;
        if (owner && owner !== this._owner)
            this._send('ShowPanel');
        this._owner = owner;
        const state = owner ? this._proxy.get_cached_property('State') : null;
        try {
            this._panel = state ? JSON.parse(state.unpack()) : null;
        } catch (e) {
            global.logError(e);
        }
        this._show();
    }

    // No reply matters here.
    _send(method) {
        Gio.DBus.session.call(NAME, PATH, IFACE, method, null, null,
            Gio.DBusCallFlags.NO_AUTO_START, -1, null, null);
    }

    _call(method, args = null, done = () => {}) {
        // Connecting may take a while.
        this._proxy.call(method, args, Gio.DBusCallFlags.NO_AUTO_START, 40000, this._cancellable, (proxy, result) => {
            try {
                proxy.call_finish(result);
            } catch (e) {
                if (e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    return;
                Gio.DBusError.strip_remote_error(e);
                Main.notifyError('PodStudio', e.message);
            }
            done();
        });
    }

    _act(name, done) {
        this._call('Act', new GLib.Variant('(s)', [name]), done);
    }

    _show() {
        const panel = this._panel;
        const here = isHere(panel);
        this.set_applet_icon_symbolic_path(this._iconPath(panel ? panel.shape : 'buds'));
        this._applet_icon_box.opacity = here ? 255 : 130;
        const level = here && panel.level !== null ? `${panel.level}%` : '';
        const upright = [St.Side.LEFT, St.Side.RIGHT].includes(this._orientation);
        this.set_applet_label(upright ? '' : level);
        this.hide_applet_label(upright || !level);
        mark(this._applet_label, here && panel.low);
        this.set_applet_tooltip(panel
            ? [panel.name, panel.detail, level].filter(Boolean).join(' · ') : WORDS[0]);

        // Made again only when there are other things to show, so nothing jumps under the pointer.
        const ids = list => list.map(e => `${e.id}:${e.label}`);
        const shape = JSON.stringify(panel && [panel.status, ids(panel.batteries), ids(panel.modes),
            ids(panel.switches), !!panel.strength]);
        if (shape !== this._shape) {
            this._shape = shape;
            this._build();
        }
        if (!panel)
            return;
        this._title.text = panel.name;
        this._detail.text = panel.detail;
        panel.batteries.forEach((b, i) => this._batteries[i].update(b));
        panel.modes.forEach((m, i) => (this._modes[i].checked = m.active));
        this._setting = true;
        panel.switches.forEach((s, i) => this._switches[i].setToggleState(s.on));
        if (panel.strength && !this._dragging && !this._sending)
            this._slider.setValue(panel.strength.value / 100);
        this._setting = false;
    }

    _build() {
        const panel = this._panel;
        this._stopSending();
        this._dragging = false;
        this.menu.removeAll();
        if (!panel) {
            row(this.menu).add_actor(new St.Label({text: WORDS[0]}));
            this.menu.addAction(WORDS[1], () => Util.spawn_async(['podstudio-desktop', '--hidden']));
            return;
        }

        const header = row(this.menu, {vertical: true, style_class: 'podstudio-header'});
        this._title = new St.Label({style_class: 'podstudio-title'});
        this._detail = small('');
        this._detail.opacity = DIM;
        for (const line of [this._title, this._detail])
            header.add(line, {x_fill: false, x_align: St.Align.MIDDLE});

        this._batteries = panel.batteries.map(
            (_, i, all) => new Battery(this._icon('charging'), all.length === 1));
        if (this._batteries.length)
            columns(this.menu, this._batteries.map(b => b.actor), 12);

        this._modes = panel.modes.map(mode => {
            const face = new St.BoxLayout({vertical: true, style_class: 'podstudio-mode'});
            face.add(new St.Icon({gicon: this._icon(mode.id), icon_type: St.IconType.SYMBOLIC, icon_size: 20}),
                {x_fill: false, x_align: St.Align.MIDDLE});
            face.add(small(mode.label), {x_fill: false, x_align: St.Align.MIDDLE});
            const button = new St.Button({
                child: face, toggle_mode: false, can_focus: true, style_class: 'podstudio-mode-button',
                accessible_name: mode.label,
            });
            button.connect('clicked', () => this._act(mode.id));
            return button;
        });
        if (this._modes.length)
            columns(this.menu, this._modes, 2, 'podstudio-modes');

        if (panel.strength) {
            const box = row(this.menu);
            this._slider = new PopupMenu.PopupSliderMenuItem(panel.strength.value / 100);
            this._slider.connect('drag-begin', () => (this._dragging = true));
            this._slider.connect('drag-end', () => (this._dragging = false));
            this._slider.connect('value-changed', () => {
                if (!this._setting)
                    this._sendSoon();
            });
            const bar = this._slider._slider;
            this._slider.removeActor(bar);
            box.add(small(panel.strength.less), {y_fill: false, y_align: St.Align.MIDDLE});
            box.add(bar, {expand: true, x_fill: true});
            box.add(small(panel.strength.more), {y_fill: false, y_align: St.Align.MIDDLE});
        }

        this._switches = panel.switches.map(({id, label, on}) => {
            const item = new PopupMenu.PopupSwitchMenuItem(label, on);
            // The menu stays open.
            item.activate = () => item.toggle();
            item.connect('toggled', (_, state) => {
                if (!this._setting)
                    this._call('Switch', new GLib.Variant('(sb)', [id, state]));
            });
            this.menu.addMenuItem(item);
            return item;
        });

        const button = (label, onClick) => {
            const b = new St.Button({label, can_focus: true, style_class: 'podstudio-button'});
            b.connect('clicked', () => {
                this.menu.close();
                onClick();
            });
            return b;
        };
        const buttons = [];
        if (panel.status !== 'none') {
            const here = isHere(panel);
            const {connect, connecting, disconnect} = panel.labels;
            buttons.push(button(here ? disconnect : connect, () => {
                if (here)
                    this._act('disconnect');
                else if (!this._busy) {
                    this._busy = true;
                    this.set_applet_tooltip(connecting);
                    this._act('connect', () => {
                        this._busy = false;
                        this._show();
                    });
                }
            }));
        }
        buttons.push(button(panel.labels.open, () => this._call('ToggleWindow')));
        columns(this.menu, buttons, 8);
    }

    // A few times a second while it moves, and always where it ends.
    _sendSoon() {
        if (this._sending)
            return;
        this._sending = Mainloop.timeout_add(150, () => {
            this._sending = null;
            this._call('SetStrength', new GLib.Variant('(u)', [Math.round(this._slider._value * 100)]));
            return GLib.SOURCE_REMOVE;
        });
    }

    _stopSending() {
        if (this._sending)
            Mainloop.source_remove(this._sending);
        this._sending = null;
    }
}

function main(metadata, orientation, height, id) {
    return new PodStudioApplet(metadata, orientation, height, id);
}
