import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
    id: root
    moduleName: "local.proton-run"
    implicitWidth: button.implicitWidth
    implicitHeight: button.implicitHeight

    property bool popupOpen: false
    property string outputText: ""
    property string statusKey: "idle"
    readonly property string dataHome: {
        var value = Quickshell.env("XDG_DATA_HOME") || "";
        return value.startsWith("/") ? value : Quickshell.env("HOME") + "/.local/share";
    }
    readonly property string runner: dataHome + "/proton-run/bin/proton-run"

    function close() { popupOpen = false; }
    function appendOutput(line) {
        // Keep diagnostics bounded and render them only as plain text.
        if (outputText.length < 4096)
            outputText = (outputText + String(line) + "\n").slice(0, 4096);
    }
    function execute(action) {
        if (task.running || (action !== "doctor" && action !== "sync-shortcuts"))
            return;
        outputText = "";
        statusKey = "running";
        task.command = [root.runner, action];
        task.running = true;
    }

    Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

    Process {
        id: task
        stdout: SplitParser { onRead: function(line) { root.appendOutput(line); } }
        stderr: SplitParser { onRead: function(line) { root.appendOutput(line); } }
        onRunningChanged: {
            if (!running) Qt.callLater(function() {
                // Failed-to-start does not necessarily emit exited.
                if (!task.running && root.statusKey === "running")
                    root.statusKey = "failed";
            });
        }
        onExited: function(exitCode, exitStatus) {
            root.statusKey = exitCode === 0 && exitStatus === 0 ? "done" : "failed";
        }
    }

    WidgetButton {
        id: button
        anchors.fill: parent
        bar: root.bar
        text: "Proton"
        tooltipText: strings.t("tooltip")
        onPressed: function(mouseButton) {
            root.popupOpen = !root.popupOpen;
        }
    }

    PopupCard {
        id: popup
        anchorItem: root
        bar: root.bar
        owner: root
        open: root.popupOpen
        contentWidth: popup.fittedContentWidth(Style.space(360))
        contentHeight: popup.fittedContentHeight(column.implicitHeight)

        Column {
            id: column
            width: parent.width
            spacing: Style.space(8)

            Text {
                textFormat: Text.PlainText
                text: "Proton Run"
                color: Commons.Color.popups.text
                font.family: Style.font.family
                font.pixelSize: Style.font.subtitle
                font.bold: true
            }
            Text {
                width: parent.width
                textFormat: Text.PlainText
                text: strings.t("description")
                wrapMode: Text.Wrap
                color: Commons.Color.popups.text
                font.family: Style.font.family
                font.pixelSize: Style.font.body
            }
            Button {
                text: strings.t("doctor")
                enabled: !task.running
                onClicked: root.execute("doctor")
            }
            Button {
                text: strings.t("sync")
                enabled: !task.running
                onClicked: root.execute("sync-shortcuts")
            }
            Text {
                width: parent.width
                textFormat: Text.PlainText
                text: strings.t(root.statusKey)
                wrapMode: Text.Wrap
                color: Commons.Color.popups.text
                font.family: Style.font.family
                font.pixelSize: Style.font.body
            }
            Text {
                width: parent.width
                textFormat: Text.PlainText
                text: root.outputText
                visible: text.length > 0
                wrapMode: Text.WrapAnywhere
                maximumLineCount: 12
                elide: Text.ElideRight
                color: Commons.Color.popups.text
                font.family: Style.font.family
                font.pixelSize: Style.font.body
            }
        }
    }
}
