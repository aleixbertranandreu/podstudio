import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
    id: root
    moduleName: "aleixbertranandreu.podstudio"
    implicitWidth: button.implicitWidth
    implicitHeight: button.implicitHeight

    property bool popupOpen: false
    function close() { popupOpen = false; }

    PodStudioState { id: pods }

    WidgetButton {
        id: button
        anchors.fill: parent
        bar: root.bar
        labelVisible: false
        hasVisualContent: true
        dimmed: !pods.here
        fixedWidth: root.vertical ? -1 : row.implicitWidth + scaledHorizontalMargin * 2
        fixedHeight: root.vertical ? Style.bar.iconSlot : -1
        // Omarchy doesn't say how it reads tooltips, and anyone names their headphones.
        tooltipText: pods.panel ? `${pods.panel.name} · ${pods.panel.detail}`.replace(/[<>&]/g, "") : "PodStudio"
        onPressed: mouseButton => {
            if (mouseButton === Qt.MiddleButton)
                pods.act("cycle");
            else if (mouseButton === Qt.RightButton)
                pods.act(pods.here ? "disconnect" : "connect");
            else
                root.popupOpen = !root.popupOpen;
        }

        Row {
            id: row
            readonly property color ink: pods.low ? button.activeColor : button.foreground
            anchors.centerIn: parent
            spacing: Style.space(5)
            scale: button.pressScale
            PodStudioIcon {
                anchors.verticalCenter: parent.verticalCenter
                name: pods.panel?.shape ?? "buds"
                color: row.ink
                size: Style.bar.iconSize
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: !root.vertical && pods.level !== ""
                textFormat: Text.PlainText
                text: pods.level
                color: row.ink
                font.family: button.fontFamily
                font.pixelSize: button.fontSize
            }
        }
    }

    PopupCard {
        id: popup
        anchorItem: root
        bar: root.bar
        owner: root
        open: root.popupOpen
        contentWidth: popup.fittedContentWidth(Style.space(330))
        contentHeight: popup.fittedContentHeight(card.implicitHeight)

        PodStudioCard {
            id: card
            width: parent.width
            podstudio: pods
            ink: Commons.Color.popups.text
            accent: Commons.Color.accent
            warning: Commons.Color.urgent
            family: Style.font.family
            size: Style.font.body
            corner: Style.cornerRadius
            speed: Style.duration(160)
            onDone: root.close()
        }
    }
}
