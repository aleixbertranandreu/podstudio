import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasmoid

PlasmoidItem {
    id: root

    readonly property var panel: service.panel
    readonly property bool here: ["connecting", "ready"].includes(panel?.status)
    readonly property string iconName: panel?.shape ?? "buds"
    readonly property var words: ({
        es: ["PodStudio no está abierto", "Abrir PodStudio"],
        ca: ["PodStudio no està obert", "Obre PodStudio"],
    })[Qt.locale().name.slice(0, 2)] ?? ["PodStudio isn't running", "Open PodStudio"]

    function icon(name) {
        return Qt.resolvedUrl(`../icons/podstudio-${name}-symbolic.svg`);
    }

    function start() {
        launcher.active = false;
        launcher.active = true;
    }

    Client { id: service }
    Loader { id: launcher; active: false; source: "Launcher.qml" }

    Plasmoid.status: here ? PlasmaCore.Types.ActiveStatus : PlasmaCore.Types.PassiveStatus
    Plasmoid.icon: "audio-headphones"
    toolTipMainText: panel?.name ?? "PodStudio"
    toolTipSubText: !panel ? words[0]
        : [panel.detail, ...panel.batteries.map(b => `${b.label} ${b.old ? "~" : ""}${b.level}%`)].join("\n")

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: root.here ? root.panel.labels.disconnect : root.panel?.labels.connect ?? ""
            icon.name: root.here ? "network-disconnect" : "network-connect"
            visible: !!root.panel && root.panel.status !== "none"
            onTriggered: service.act(root.here ? "disconnect" : "connect")
        },
        PlasmaCore.Action {
            text: root.panel?.labels.open ?? root.words[1]
            icon.name: "window"
            onTriggered: root.panel ? service.toggleWindow() : root.start()
        }
    ]

    switchWidth: Kirigami.Units.gridUnit * 12
    switchHeight: Kirigami.Units.gridUnit * 12
    compactRepresentation: Compact { plasmoidItem: root; client: service }
    fullRepresentation: Full { plasmoidItem: root; client: service }
}
