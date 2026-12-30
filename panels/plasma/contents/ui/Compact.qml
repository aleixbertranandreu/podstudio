import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasmoid

MouseArea {
    id: compact

    required property var plasmoidItem
    required property var client
    readonly property bool upright: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    // The tray gives every icon the same room.
    readonly property bool inTray: Plasmoid.containmentDisplayHints & PlasmaCore.Types.ContainmentDrawsPlasmoidHeading
    readonly property bool showsLevel: !upright && !inTray && plasmoidItem.here && plasmoidItem.panel.level !== null

    Layout.minimumWidth: showsLevel ? line.implicitWidth : -1
    Layout.maximumWidth: showsLevel ? line.implicitWidth : -1

    acceptedButtons: Qt.LeftButton | Qt.MiddleButton
    property bool wasExpanded
    onPressed: wasExpanded = plasmoidItem.expanded
    onClicked: mouse => {
        if (mouse.button === Qt.MiddleButton)
            client.act("cycle");
        else
            plasmoidItem.expanded = !wasExpanded;
    }

    Accessible.name: plasmoidItem.toolTipMainText
    Accessible.role: Accessible.Button

    RowLayout {
        id: line
        anchors.fill: compact.showsLevel ? undefined : parent
        anchors.centerIn: compact.showsLevel ? parent : undefined
        height: parent.height
        spacing: Kirigami.Units.smallSpacing

        Kirigami.Icon {
            Layout.fillWidth: !compact.showsLevel
            Layout.fillHeight: true
            Layout.preferredWidth: compact.showsLevel ? Math.min(compact.height, Kirigami.Units.iconSizes.medium) : -1
            source: compact.plasmoidItem.icon(compact.plasmoidItem.iconName)
            isMask: true
            color: low ? Kirigami.Theme.neutralTextColor : Kirigami.Theme.textColor
            opacity: compact.plasmoidItem.here ? 1 : 0.5
            readonly property bool low: compact.plasmoidItem.here && compact.plasmoidItem.panel.low
        }
        PlasmaComponents.Label {
            visible: compact.showsLevel
            text: `${compact.plasmoidItem.panel?.level ?? ""}%`
            color: compact.plasmoidItem.panel?.low ? Kirigami.Theme.neutralTextColor : Kirigami.Theme.textColor
            font.features: { "tnum": 1 }
        }
    }
}
