import QtQuick
import qs.Common
import qs.Widgets
import qs.Modules.Plugins

PluginComponent {
    id: root

    readonly property color plain: pods.low ? Theme.warning : Theme.widgetTextColor

    PodStudioState { id: pods }

    ccWidgetIcon: "headphones"
    ccWidgetPrimaryText: pods.panel?.name ?? "PodStudio"
    ccWidgetSecondaryText: [pods.level, pods.panel?.detail].filter(Boolean).join(" · ")
    ccWidgetIsActive: pods.here
    onCcWidgetToggled: pods.act(pods.here ? "disconnect" : "connect")

    pillRightClickAction: () => pods.act("cycle")

    horizontalBarPill: Component {
        Row {
            spacing: Theme.spacingXS
            opacity: pods.here ? 1 : 0.5
            PodStudioIcon {
                anchors.verticalCenter: parent.verticalCenter
                name: pods.panel?.shape ?? "buds"
                color: root.plain
                size: Theme.iconSizeSmall
            }
            StyledText {
                anchors.verticalCenter: parent.verticalCenter
                visible: pods.level !== ""
                text: pods.level
                color: root.plain
                font.pixelSize: Theme.fontSizeSmall
            }
        }
    }

    verticalBarPill: Component {
        PodStudioIcon {
            opacity: pods.here ? 1 : 0.5
            name: pods.panel?.shape ?? "buds"
            color: root.plain
            size: Theme.iconSizeSmall
        }
    }

    popoutWidth: 360
    popoutHeight: 0
    popoutContent: Component {
        PopoutComponent {
            id: popout
            headerText: pods.panel?.name ?? "PodStudio"
            detailsText: pods.error || (pods.panel?.detail ?? "")
            showCloseButton: false

            Item {
                width: parent.width
                implicitHeight: card.implicitHeight + Theme.spacingM + Theme.spacingS

                // In line with the title above, which has a margin of its own.
                PodStudioCard {
                    id: card
                    anchors { fill: parent; margins: Theme.spacingS; topMargin: Theme.spacingM }
                    podstudio: pods
                    showsName: false
                    ink: Theme.surfaceText
                    accent: Theme.primary
                    warning: Theme.warning
                    family: Theme.fontFamily
                    size: Theme.fontSizeMedium
                    corner: Theme.cornerRadius
                    speed: Theme.shortDuration
                    onDone: popout.closePopout?.()
                }
            }
        }
    }
}
