// PodStudio on the session bus. See docs/panels.md.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const NAME = 'io.github.aleixbertranandreu.PodStudio';
const PATH = '/io/github/aleixbertranandreu/PodStudio';
const IFACE = 'io.github.aleixbertranandreu.PodStudio1';
const XML = `<node><interface name="${IFACE}">
  <property name="State" type="s" access="read"/>
</interface></node>`;

export class Client {
    /** `onChange` gets what to show, or null while PodStudio isn't running. */
    constructor(onChange, onError) {
        this._onChange = onChange;
        this._onError = onError;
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
        this._proxy.init_async(GLib.PRIORITY_DEFAULT, this._cancellable)
            .then(() => this._changed())
            .catch(e => {
                if (!e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                    logError(e, 'PodStudio');
            });
    }

    destroy() {
        this._cancellable.cancel();
        this._signals.forEach(id => this._proxy.disconnect(id));
        if (this._owner)
            this._send('HidePanel');
        this._proxy = null;
    }

    _changed() {
        const owner = this._proxy.g_name_owner;
        if (owner && owner !== this._owner)
            this._send('ShowPanel');
        this._owner = owner;

        let panel = null;
        const state = owner && this._proxy.get_cached_property('State')?.unpack();
        if (state) {
            try {
                panel = JSON.parse(state);
            } catch (e) {
                logError(e, 'PodStudio');
            }
        }
        this._onChange(panel);
    }

    // No reply matters here.
    _send(method) {
        Gio.DBus.session.call(NAME, PATH, IFACE, method, null, null,
            Gio.DBusCallFlags.NO_AUTO_START, -1, null, null);
    }

    // Resolves in any case, once it's done.
    _call(method, args = null) {
        return new Promise(resolve => {
            // Connecting may take a while.
            this._proxy.call(method, args, Gio.DBusCallFlags.NO_AUTO_START, 40000, this._cancellable, (proxy, result) => {
                try {
                    proxy.call_finish(result);
                } catch (e) {
                    if (!e.matches(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED)) {
                        Gio.DBusError.strip_remote_error(e);
                        this._onError(e.message);
                    }
                }
                resolve();
            });
        });
    }

    act(name) {
        return this._call('Act', new GLib.Variant('(s)', [name]));
    }

    switch(id, on) {
        return this._call('Switch', new GLib.Variant('(sb)', [id, on]));
    }

    setStrength(value) {
        return this._call('SetStrength', new GLib.Variant('(u)', [value]));
    }

    toggleWindow() {
        return this._call('ToggleWindow');
    }
}
