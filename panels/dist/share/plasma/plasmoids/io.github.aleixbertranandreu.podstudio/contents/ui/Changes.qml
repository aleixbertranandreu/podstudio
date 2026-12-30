import org.kde.plasma.workspace.dbus as DBus

DBus.SignalWatcher {
    property var client
    busType: DBus.BusType.Session
    service: "io.github.aleixbertranandreu.PodStudio"
    path: "/io/github/aleixbertranandreu/PodStudio"
    iface: "org.freedesktop.DBus.Properties"
    function dbusPropertiesChanged(iface, changed, invalidated) {
        client.fetch();
    }
}
