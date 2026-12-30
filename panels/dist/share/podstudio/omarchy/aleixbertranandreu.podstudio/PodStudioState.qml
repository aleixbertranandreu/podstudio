// What PodStudio shows, and how to ask it for things. See docs/panels.md.
import QtQuick
import Quickshell.Io

Item {
    id: root
    visible: false

    /// What to show, or null until the first answer.
    property var panel: null
    readonly property bool running: !!panel && panel.status !== "stopped"
    readonly property bool here: !!panel && ["connecting", "ready"].includes(panel.status)
    readonly property bool low: here && !!panel.low
    /// For the bar: the lowest earbud, or nothing.
    readonly property string level: here && Number.isInteger(panel.level) ? `${panel.level}%` : ""
    /// Asking for something that takes a while.
    property bool busy: false
    /// Why the last thing asked for didn't work.
    property string error: ""

    // Each one is a word: nothing here goes through a shell.
    function ask(words) {
        if (command.running) {
            // One at a time. Of the ones for the same thing only the last matters: the end
            // of a slider, a switch turned back.
            const about = w => w.slice(0, -1).join(" ");
            command.waiting = [...command.waiting.filter(w => about(w) !== about(words)), words];
            return;
        }
        error = "";
        busy = true;
        command.command = ["podstudio", ...words];
        command.running = true;
    }
    function act(name) { ask([name]); }
    function change(id, on) { ask(["switch", id, on ? "on" : "off"]); }
    function setStrength(value) { ask(["strength", String(Math.round(value))]); }
    function toggleWindow() { ask(["toggle"]); }

    Process {
        id: command
        property var waiting: []
        stderr: StdioCollector { id: complaint }
        onExited: code => {
            root.busy = false;
            root.error = code === 0 ? "" : complaint.text.trim();
            if (waiting.length) {
                const [words, ...rest] = waiting;
                waiting = rest;
                root.ask(words);
            }
        }
    }

    // One line for every change, with no asking now and then.
    Process {
        id: watcher
        running: true
        command: ["podstudio", "watch"]
        stdout: SplitParser {
            onRead: line => {
                try {
                    root.panel = JSON.parse(line);
                } catch (e) {
                    console.warn("PodStudio:", e);
                }
            }
        }
        onExited: again.start()
    }
    Timer {
        id: again
        interval: 30000
        onTriggered: watcher.running = true
    }
}
