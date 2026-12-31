import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import * as QuickSettings from 'resource:///org/gnome/shell/ui/quickSettings.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {Client} from './client.js';
import {Contents, DIM, row} from './contents.js';

const isHere = panel => ['connecting', 'ready'].includes(panel?.status);

/** In the top bar while the headphones are connected. */
const Indicator = GObject.registerClass(
class PodStudioIndicator extends PanelMenu.Button {
    _init(client, icon) {
        super._init(0.5, 'PodStudio');
        this._client = client;
        this._gicon = icon;
        this.menu.box.add_style_class_name('podstudio-menu');

        const box = new St.BoxLayout({style_class: 'panel-status-indicators-box'});
        this._icon = new St.Icon({style_class: 'system-status-icon'});
        this._level = new St.Label({y_align: Clutter.ActorAlign.CENTER, style_class: 'podstudio-bar-level'});
        box.add_child(this._icon);
        box.add_child(this._level);
        this.add_child(box);

        const x_align = Clutter.ActorAlign.CENTER;
        this._title = new St.Label({style_class: 'podstudio-title', x_align});
        this._detail = new St.Label({style_class: 'podstudio-small', opacity: DIM, x_align});
        const [header, lines] = row(true);
        lines.add_style_class_name('podstudio-header');
        lines.add_child(this._title);
        lines.add_child(this._detail);
        this.menu.addMenuItem(header);

        this._contents = new Contents(client, icon);
        this.menu.addMenuItem(this._contents.section);
        const [actions, buttons] = row();
        buttons.add_style_class_name('podstudio-actions');
        buttons.layout_manager.homogeneous = true;
        const button = onClick => {
            const b = new St.Button({style_class: 'button', can_focus: true, x_expand: true});
            b.connect('clicked', () => {
                this.menu.close();
                onClick();
            });
            buttons.add_child(b);
            return b;
        };
        this._disconnect = button(() => client.act('disconnect'));
        this._open = button(() => client.toggleWindow());
        this.menu.addMenuItem(actions);
        this.connect('destroy', () => this._contents.stop());
        this.hide();
    }

    // Middle click changes the mode, without opening anything.
    vfunc_event(event) {
        if (event.type() === Clutter.EventType.BUTTON_PRESS &&
            event.get_button() === Clutter.BUTTON_MIDDLE) {
            this._client.act('cycle');
            return Clutter.EVENT_STOP;
        }
        return super.vfunc_event(event);
    }

    update(panel) {
        this.visible = isHere(panel);
        if (!this.visible) {
            this.menu.close();
            return;
        }
        this._icon.gicon = this._gicon(panel.shape);
        this._level.text = panel.level === null ? '' : `${panel.level}%`;
        this._level.visible = panel.level !== null;
        if (panel.low)
            this._level.add_style_class_name('podstudio-low');
        else
            this._level.remove_style_class_name('podstudio-low');
        this.accessible_name = [panel.name, this._level.text].filter(Boolean).join(', ');
        this._title.text = panel.name;
        this._detail.text = panel.detail;
        this._contents.update(panel);
        this._disconnect.label = panel.labels.disconnect;
        this._open.label = panel.labels.open;
    }
});

/** In Quick Settings always, to connect them from there. */
const Toggle = GObject.registerClass(
class PodStudioToggle extends QuickSettings.QuickMenuToggle {
    _init(client, icon) {
        super._init({title: 'PodStudio', gicon: icon('buds')});
        this._client = client;
        this._gicon = icon;
        this._contents = new Contents(client, icon);
        this.menu.addMenuItem(this._contents.section);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this._open = this.menu.addAction('', () => client.toggleWindow());
        this.connect('clicked', () => this._onClick());
        this.connect('destroy', () => this._contents.stop());
    }

    async _onClick() {
        const panel = this._panel;
        if (!panel) {
            start();
        } else if (panel.status === 'none') {
            this._client.toggleWindow();
        } else if (!this._busy) {
            this._busy = true;
            if (!isHere(panel))
                this.subtitle = panel.labels.connecting;
            await this._client.act(isHere(panel) ? 'disconnect' : 'connect');
            this._busy = false;
            // Unless the extension was turned off meanwhile.
            if (this._panel)
                this.update(this._panel);
        }
    }

    forget() {
        this._panel = null;
    }

    update(panel) {
        this._panel = panel;
        this.checked = isHere(panel);
        this.menuEnabled = !!panel && panel.status !== 'none';
        if (!panel) {
            this.title = 'PodStudio';
            this.subtitle = null;
            return;
        }
        this.gicon = this._gicon(panel.shape);
        this.title = panel.name;
        if (!this._busy || this.checked)
            this.subtitle = panel.level === null ? panel.detail : `${panel.level}% · ${panel.detail}`;
        this.menu.setHeader(this.gicon, panel.name, panel.detail);
        this._contents.update(panel);
        this._open.label.text = panel.labels.open;
    }
});

/** PodStudio, without its window. */
function start() {
    try {
        const launcher = Gio.SubprocessLauncher.new(Gio.SubprocessFlags.NONE);
        launcher.set_cwd(GLib.get_home_dir());
        launcher.spawnv(['podstudio-desktop', '--hidden']);
    } catch (e) {
        Main.notifyError('PodStudio', e.message);
    }
}

export default class PodStudioExtension extends Extension {
    enable() {
        const icons = {};
        const icon = name => (icons[name] ??= Gio.icon_new_for_string(
            `${this.path}/icons/podstudio-${name}-symbolic.svg`));

        this._client = new Client(
            panel => {
                this._indicator?.update(panel);
                this._toggle?.update(panel);
            },
            message => Main.notifyError('PodStudio', message));

        this._indicator = new Indicator(this._client, icon);
        Main.panel.addToStatusArea(this.uuid, this._indicator);

        this._toggle = new Toggle(this._client, icon);
        // The shell takes them away on its own when it ends.
        this._indicator.connect('destroy', () => (this._indicator = null));
        this._toggle.connect('destroy', () => (this._toggle = null));
        this._quick = new QuickSettings.SystemIndicator();
        this._quick.quickSettingsItems.push(this._toggle);
        Main.panel.statusArea.quickSettings.addExternalIndicator(this._quick);
    }

    disable() {
        this._client.destroy();
        this._client = null;
        this._toggle?.forget();
        this._quick.quickSettingsItems.forEach(item => item.destroy());
        this._quick.destroy();
        this._quick = null;
        this._indicator?.destroy();
    }
}
