import org.kde.plasma.plasma5support as P5Support

P5Support.DataSource {
    engine: "executable"
    onNewData: source => disconnectSource(source)
    Component.onCompleted: connectSource("podstudio-desktop --hidden")
}
