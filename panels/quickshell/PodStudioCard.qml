// Batteries, modes and switches. The bar it's in gives it the colours and the font.
import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: card

    required property PodStudioState podstudio
    readonly property var panel: podstudio.panel

    property color ink: "white"
    property color accent: ink
    property color warning: "#e66100"
    property string family: ""
    property int size: 13
    property int corner: 6
    property int speed: 160

    spacing: size

    signal done()

    component Words: Text {
        textFormat: Text.PlainText
        color: card.ink
        font.family: card.family
        font.pixelSize: card.size
        elide: Text.ElideRight
    }
    component Small: Words {
        font.pixelSize: Math.round(card.size * 0.85)
        opacity: 0.8
    }
    component Press: Rectangle {
        id: press
        property bool on: false
        readonly property bool pointed: area.containsMouse
        signal clicked()
        activeFocusOnTab: true
        radius: card.corner
        color: Qt.alpha(card.ink, pointed || activeFocus ? 0.08 : 0)
        Accessible.role: Accessible.Button
        Accessible.onPressAction: clicked()
        Keys.onSpacePressed: clicked()
        Keys.onReturnPressed: clicked()
        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: press.clicked()
        }
    }
    component TextPress: Press {
        property alias text: words.text
        Layout.fillWidth: true
        implicitHeight: words.implicitHeight + card.size
        Accessible.name: text
        color: Qt.alpha(card.ink, hovered || activeFocus ? 0.16 : 0.08)
        readonly property bool hovered: hover.hovered
        HoverHandler { id: hover }
        Words { id: words; anchors.centerIn: parent }
    }

    ColumnLayout {
        spacing: 1
        Words {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: card.panel?.name ?? "PodStudio"
            font.bold: true
            font.pixelSize: Math.round(card.size * 1.1)
        }
        Small {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: card.podstudio.error || (card.panel?.detail ?? "")
            color: card.podstudio.error ? card.warning : card.ink
        }
    }

    RowLayout {
        visible: batteries.count > 0
        spacing: card.size
        uniformCellSizes: true
        // Lists go by length, so that a new state changes values and not the controls
        // under the pointer.
        Repeater {
            id: batteries
            model: card.panel?.batteries.length ?? 0
            ColumnLayout {
                id: battery
                Layout.fillWidth: true
                required property int index
                readonly property var info: card.panel?.batteries[index]
                readonly property color ink: info?.low ? card.warning : card.ink
                spacing: 3
                opacity: info?.old ? 0.6 : 1
                Image {
                    Layout.alignment: Qt.AlignHCenter
                    readonly property int side: Math.round(card.size * (batteries.count === 1 ? 7.4 : 4.9))
                    visible: status === Image.Ready
                    source: battery.info?.picture ? `file://${battery.info.picture}` : ""
                    Layout.preferredWidth: side
                    Layout.preferredHeight: side
                    mipmap: true
                }
                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: 3
                    Words {
                        text: `${battery.info?.old ? "~" : ""}${battery.info?.level ?? 0}%`
                        font.bold: true
                        color: battery.ink
                    }
                    PodStudioIcon {
                        visible: battery.info?.charging ?? false
                        name: "charging"
                        color: battery.ink
                        size: card.size
                    }
                }
                Rectangle {
                    Layout.alignment: Qt.AlignHCenter
                    implicitWidth: Math.round(card.size * 3.4)
                    implicitHeight: 4
                    radius: 2
                    color: Qt.alpha(battery.ink, 0.2)
                    Rectangle {
                        width: Math.max(parent.width * (battery.info?.level ?? 0) / 100, 4)
                        height: 4
                        radius: 2
                        color: battery.ink
                        Behavior on width { NumberAnimation { duration: card.speed; easing.type: Easing.OutCubic } }
                    }
                }
                Small {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: battery.info?.label ?? ""
                }
            }
        }
    }

    Rectangle {
        visible: modes.count > 0
        Layout.fillWidth: true
        implicitHeight: parts.implicitHeight + 6
        radius: card.corner > 0 ? card.corner + 3 : 0
        color: Qt.alpha(card.ink, 0.07)
        RowLayout {
            id: parts
            anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 3 }
            spacing: 2
            uniformCellSizes: true
            Repeater {
                id: modes
                model: card.panel?.modes.length ?? 0
                Press {
                    id: mode
                    required property int index
                    readonly property var info: card.panel?.modes[index]
                    // Whichever stands out over the accent.
                    readonly property color face: on ? (card.accent.hslLightness > 0.6 ? "#101014" : "white") : card.ink
                    Layout.fillWidth: true
                    implicitHeight: look.implicitHeight + card.size
                    on: info?.active ?? false
                    color: on ? card.accent : Qt.alpha(card.ink, pointed || activeFocus ? 0.1 : 0)
                    border.width: on && activeFocus ? 2 : 0
                    border.color: card.ink
                    Accessible.name: info?.label ?? ""
                    Accessible.role: Accessible.RadioButton
                    Accessible.checked: on
                    onClicked: card.podstudio.act(info.id)
                    ColumnLayout {
                        id: look
                        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter }
                        spacing: 4
                        PodStudioIcon {
                            Layout.alignment: Qt.AlignHCenter
                            name: mode.info?.id ?? "off"
                            color: mode.face
                            size: Math.round(card.size * 1.6)
                        }
                        Small {
                            Layout.fillWidth: true
                            horizontalAlignment: Text.AlignHCenter
                            text: mode.info?.label ?? ""
                            color: mode.face
                            opacity: mode.on ? 1 : 0.8
                            font.pixelSize: Math.round(card.size * 0.78)
                        }
                    }
                }
            }
        }
    }

    RowLayout {
        id: strength
        visible: !!card.panel?.strength
        spacing: card.size * 0.8
        Small { text: card.panel?.strength?.less ?? "" }
        Item {
            id: slider
            // Its own while it moves, PodStudio's the rest of the time.
            property real moving: -1
            readonly property real value: moving >= 0 ? moving : card.panel?.strength?.value ?? 0
            Layout.fillWidth: true
            implicitHeight: card.size * 1.4
            activeFocusOnTab: true
            Accessible.role: Accessible.Slider
            Accessible.name: card.panel?.strength?.label ?? ""
            Keys.onLeftPressed: card.podstudio.setStrength(Math.max(0, value - 10))
            Keys.onRightPressed: card.podstudio.setStrength(Math.min(100, value + 10))
            Rectangle {
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter }
                height: 4
                radius: 2
                color: Qt.alpha(card.ink, 0.2)
                Rectangle { width: knob.x + knob.width / 2; height: 4; radius: 2; color: card.accent }
            }
            Rectangle {
                id: knob
                x: (slider.width - width) * slider.value / 100
                anchors.verticalCenter: parent.verticalCenter
                width: card.size
                height: width
                radius: width / 2
                color: card.accent
                border.width: slider.activeFocus ? 2 : 0
                border.color: card.ink
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                preventStealing: true
                function move(x) {
                    slider.moving = Math.max(0, Math.min(100, 100 * (x - knob.width / 2) / (width - knob.width)));
                }
                onPressed: mouse => move(mouse.x)
                onPositionChanged: mouse => move(mouse.x)
                onReleased: {
                    card.podstudio.setStrength(slider.moving);
                    settle.restart();
                }
                onCanceled: slider.moving = -1
            }
            Timer { id: settle; interval: 600; onTriggered: slider.moving = -1 }
        }
        Small { text: card.panel?.strength?.more ?? "" }
    }

    Repeater {
        model: card.panel?.switches.length ?? 0
        RowLayout {
            id: line
            required property int index
            readonly property var info: card.panel?.switches[index]
            Words { Layout.fillWidth: true; text: line.info?.label ?? "" }
            Rectangle {
                id: track
                readonly property bool on: line.info?.on ?? false
                function flip() { card.podstudio.change(line.info.id, !on); }
                implicitWidth: card.size * 2.4
                implicitHeight: card.size * 1.3
                radius: height / 2
                color: on ? card.accent : Qt.alpha(card.ink, 0.2)
                border.width: activeFocus ? 2 : 0
                border.color: card.ink
                activeFocusOnTab: true
                Accessible.role: Accessible.CheckBox
                Accessible.name: line.info?.label ?? ""
                Accessible.checked: on
                Accessible.onPressAction: flip()
                Keys.onSpacePressed: flip()
                Rectangle {
                    x: track.on ? parent.width - width - 2 : 2
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.height - 4
                    height: width
                    radius: width / 2
                    // Whichever stands out over the track.
                    color: track.on && card.accent.hslLightness > 0.6 ? "black" : "white"
                    Behavior on x { NumberAnimation { duration: card.speed; easing.type: Easing.OutCubic } }
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: track.flip()
                }
            }
        }
    }

    RowLayout {
        spacing: card.size * 0.6
        TextPress {
            visible: card.podstudio.running && card.panel.status !== "none"
            Layout.preferredWidth: 1
            text: card.podstudio.here ? card.panel.labels.disconnect
                : card.podstudio.busy ? card.panel?.labels.connecting ?? "" : card.panel?.labels.connect ?? ""
            onClicked: {
                if (card.podstudio.here)
                    card.podstudio.act("disconnect");
                else if (!card.podstudio.busy)
                    card.podstudio.act("connect");
            }
        }
        TextPress {
            Layout.preferredWidth: 1
            text: card.panel?.labels.open ?? "PodStudio"
            onClicked: {
                card.podstudio.toggleWindow();
                card.done();
            }
        }
    }
}
