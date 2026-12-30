import QtQuick
import "Icons.js" as Icons

Item {
    id: icon
    /// `buds`, `headphones`, `charging` or a mode.
    property string name: "buds"
    property color color: "white"
    property int size: 20

    implicitWidth: size
    implicitHeight: size

    Image {
        anchors.fill: parent
        // Twice as large, for screens with a scale.
        sourceSize: Qt.size(icon.size * 2, icon.size * 2)
        source: "data:image/svg+xml;utf8," + encodeURIComponent(
            `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="${Qt.rgba(icon.color.r, icon.color.g, icon.color.b, 1)}" d="${Icons.paths[icon.name] ?? ""}"/></svg>`)
        opacity: icon.color.a
    }
}
