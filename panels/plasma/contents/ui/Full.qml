import QtQuick
import QtQuick.Layouts
import QtQuick.Templates as Templates
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.extras as PlasmaExtras

PlasmaExtras.Representation {
    id: full

    required property var plasmoidItem
    required property var client
    readonly property var panel: plasmoidItem.panel
    readonly property bool here: plasmoidItem.here

    Layout.minimumWidth: Kirigami.Units.gridUnit * 21
    Layout.preferredWidth: Kirigami.Units.gridUnit * 21
    Layout.minimumHeight: implicitHeight
    Layout.preferredHeight: implicitHeight
    Layout.maximumHeight: implicitHeight
    collapseMarginsHint: true

    // Lists kept by length, so that a new state changes values and not the controls under
    // the pointer.
    component Batteries: RowLayout {
        spacing: Kirigami.Units.largeSpacing
        uniformCellSizes: true
        Repeater {
            model: full.panel?.batteries.length ?? 0
            ColumnLayout {
                id: battery
                Layout.fillWidth: true
                required property int index
                readonly property var info: full.panel?.batteries[index]
                readonly property color ink: info?.low ? Kirigami.Theme.neutralTextColor : Kirigami.Theme.textColor
                spacing: Kirigami.Units.smallSpacing
                opacity: info?.old ? 0.6 : 1
                Image {
                    Layout.alignment: Qt.AlignHCenter
                    readonly property int side: Kirigami.Units.gridUnit * (full.panel?.batteries.length === 1 ? 5.5 : 3.6)
                    visible: status === Image.Ready
                    source: battery.info?.picture ? `file://${battery.info.picture}` : ""
                    Layout.preferredWidth: side
                    Layout.preferredHeight: side
                    mipmap: true
                }
                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: Kirigami.Units.smallSpacing / 2
                    PlasmaComponents.Label {
                        text: `${battery.info?.old ? "~" : ""}${battery.info?.level ?? 0}%`
                        font.bold: true
                        font.features: { "tnum": 1 }
                        color: battery.ink
                    }
                    Kirigami.Icon {
                        visible: battery.info?.charging ?? false
                        source: full.plasmoidItem.icon("charging")
                        isMask: true
                        color: battery.ink
                        implicitWidth: Kirigami.Units.iconSizes.small * 0.75
                        implicitHeight: implicitWidth
                    }
                }
                Item {
                    Layout.alignment: Qt.AlignHCenter
                    implicitWidth: Kirigami.Units.gridUnit * 2.5
                    implicitHeight: 4
                    Rectangle { anchors.fill: parent; radius: 2; color: battery.ink; opacity: 0.2 }
                    Rectangle {
                        width: Math.max(parent.width * (battery.info?.level ?? 0) / 100, height)
                        height: parent.height
                        radius: 2
                        color: battery.ink
                        Behavior on width { NumberAnimation { duration: Kirigami.Units.longDuration } }
                    }
                }
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: battery.info?.label ?? ""
                    font: Kirigami.Theme.smallFont
                    opacity: 0.8
                }
            }
        }
    }

    component Modes: Rectangle {
        implicitHeight: parts.implicitHeight + 6
        radius: Kirigami.Units.cornerRadius + 3
        color: Qt.alpha(Kirigami.Theme.textColor, 0.07)
        RowLayout {
            id: parts
            anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 3 }
            spacing: 2
            uniformCellSizes: true
            Repeater {
                model: full.panel?.modes.length ?? 0
                Templates.AbstractButton {
                    id: mode
                    required property int index
                    readonly property var info: full.panel?.modes[index]
                    readonly property color ink: checked ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    implicitHeight: face.implicitHeight + Kirigami.Units.largeSpacing * 2
                    hoverEnabled: true
                    checked: info?.active ?? false
                    Accessible.name: info?.label ?? ""
                    Accessible.role: Accessible.RadioButton
                    onClicked: full.client.act(info.id)
                    background: Rectangle {
                        radius: Kirigami.Units.cornerRadius
                        color: mode.checked ? Kirigami.Theme.highlightColor
                            : Qt.alpha(Kirigami.Theme.textColor, mode.hovered || mode.visualFocus ? 0.1 : 0)
                        border.width: mode.visualFocus ? 1 : 0
                        border.color: Kirigami.Theme.textColor
                    }
                    contentItem: ColumnLayout {
                        id: face
                        spacing: Kirigami.Units.smallSpacing
                        Kirigami.Icon {
                            Layout.alignment: Qt.AlignHCenter
                            source: full.plasmoidItem.icon(mode.info?.id ?? "off")
                            isMask: true
                            color: mode.ink
                            implicitWidth: Kirigami.Units.iconSizes.smallMedium
                            implicitHeight: implicitWidth
                        }
                        PlasmaComponents.Label {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            text: mode.info?.label ?? ""
                            color: mode.ink
                            font: Kirigami.Theme.smallFont
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }
    }

    header: PlasmaExtras.PlasmoidHeading {
        contentItem: RowLayout {
            spacing: Kirigami.Units.largeSpacing
            ColumnLayout {
                Layout.leftMargin: Kirigami.Units.smallSpacing
                spacing: 0
                Kirigami.Heading {
                    Layout.fillWidth: true
                    level: 4
                    text: full.panel?.name ?? "PodStudio"
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                }
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    text: full.client.error || (full.panel?.detail ?? full.plasmoidItem.words[0])
                    textFormat: Text.PlainText
                    font: Kirigami.Theme.smallFont
                    elide: Text.ElideRight
                    opacity: 0.8
                }
            }
            PlasmaComponents.Button {
                visible: !full.panel || full.panel.status !== "none"
                enabled: !full.client.busy || full.here
                text: !full.panel ? full.plasmoidItem.words[1]
                    : full.here ? full.panel.labels.disconnect
                    : full.client.busy ? full.panel.labels.connecting : full.panel.labels.connect
                onClicked: {
                    if (!full.panel)
                        full.plasmoidItem.start();
                    else
                        full.client.act(full.here ? "disconnect" : "connect");
                }
            }
        }
    }

    contentItem: ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Batteries {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.largeSpacing
            Layout.bottomMargin: 0
            visible: (full.panel?.batteries.length ?? 0) > 0
        }
        Modes {
            Layout.fillWidth: true
            Layout.leftMargin: Kirigami.Units.largeSpacing
            Layout.rightMargin: Kirigami.Units.largeSpacing
            visible: (full.panel?.modes.length ?? 0) > 0
        }
        RowLayout {
            Layout.leftMargin: Kirigami.Units.largeSpacing
            Layout.rightMargin: Kirigami.Units.largeSpacing
            visible: !!full.panel?.strength
            spacing: Kirigami.Units.largeSpacing
            PlasmaComponents.Label {
                text: full.panel?.strength?.less ?? ""
                font: Kirigami.Theme.smallFont
            }
            PlasmaComponents.Slider {
                id: strength
                Layout.fillWidth: true
                from: 0
                to: 100
                Accessible.name: full.panel?.strength?.label ?? ""
                onMoved: soon.running = true
                // Not while it's being moved.
                Binding on value {
                    value: full.panel?.strength?.value ?? 0
                    when: !strength.pressed && !soon.running
                    restoreMode: Binding.RestoreNone
                }
                Timer {
                    id: soon
                    interval: 150
                    onTriggered: full.client.setStrength(Math.round(strength.value))
                }
            }
            PlasmaComponents.Label {
                text: full.panel?.strength?.more ?? ""
                font: Kirigami.Theme.smallFont
            }
        }
        Repeater {
            model: full.panel?.switches.length ?? 0
            RowLayout {
                id: line
                required property int index
                readonly property var info: full.panel?.switches[index]
                Layout.leftMargin: Kirigami.Units.largeSpacing
                Layout.rightMargin: Kirigami.Units.largeSpacing
                PlasmaComponents.Label {
                    Layout.fillWidth: true
                    text: line.info?.label ?? ""
                    elide: Text.ElideRight
                }
                PlasmaComponents.Switch {
                    Accessible.name: line.info?.label ?? ""
                    checked: line.info?.on ?? false
                    onToggled: {
                        full.client.change(line.info.id, checked);
                        checked = Qt.binding(() => line.info?.on ?? false);
                    }
                }
            }
        }
        PlasmaComponents.ToolButton {
            Layout.fillWidth: true
            Layout.margins: Kirigami.Units.smallSpacing
            Layout.topMargin: 0
            visible: !!full.panel
            text: full.panel?.labels.open ?? ""
            onClicked: {
                full.client.toggleWindow();
                full.plasmoidItem.expanded = false;
            }
        }
        // Opened larger than it needs, everything stays together.
        Item { Layout.fillHeight: true }
    }
}
