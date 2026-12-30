// PodStudio on the session bus. See docs/panels.md.
import QtQuick
import org.kde.plasma.workspace.dbus as DBus

Item {
    id: client

    readonly property string service: "io.github.aleixbertranandreu.PodStudio"
    readonly property string path: "/io/github/aleixbertranandreu/PodStudio"
    readonly property string iface: "io.github.aleixbertranandreu.PodStudio1"

    /// What to show, or null while PodStudio isn't running.
    property var panel: null
    /// Why the last thing asked for didn't work.
    property string error: ""
    /// Asking for something that takes a while.
    property bool busy: false

    readonly property bool running: watcher.registered
    onRunningChanged: {
        panel = null;
        if (running) {
            send("ShowPanel", "", []);
            fetch();
        }
    }
    Component.onDestruction: if (running) send("HidePanel", "", [])

    function send(member, signature, args, done) {
        DBus.SessionBus.asyncCall({
            service: service, path: path, iface: iface, member: member,
            signature: `(${signature})`, arguments: args,
        }, () => done?.(""), reply => done?.(reply.error.message));
    }

    function fetch() {
        DBus.SessionBus.asyncCall({
            service: service, path: path, iface: "org.freedesktop.DBus.Properties", member: "Get",
            signature: "(ss)", arguments: [iface, "State"],
        }, reply => {
            if (running)
                panel = JSON.parse(reply.value);
        }, () => {});
    }

    function ask(member, signature, args) {
        busy = true;
        send(member, signature, args, failure => {
            busy = false;
            error = failure;
        });
    }

    function act(name) { ask("Act", "s", [new DBus.string(name)]); }
    function change(id, on) { ask("Switch", "sb", [new DBus.string(id), new DBus.bool(on)]); }
    function setStrength(value) { ask("SetStrength", "u", [new DBus.uint32(value)]); }
    function toggleWindow() { send("ToggleWindow", "", []); }

    DBus.DBusServiceWatcher {
        id: watcher
        busType: DBus.BusType.Session
        watchedService: client.service
    }

    // From Plasma 6.4 on. Before, there's no way to listen without C++: look now and then.
    Loader {
        id: changes
        source: "Changes.qml"
        onLoaded: item.client = client
    }
    Timer {
        running: client.running && changes.status === Loader.Error
        interval: 3000
        repeat: true
        onTriggered: client.fetch()
    }
}
