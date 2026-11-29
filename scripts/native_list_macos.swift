// A native AppKit list that `cargo xtask type-capture` measures ArcForge's
// list text against. It shows three folder names in an NSTableView with
// Finder's list metrics (the 13 pt system font, 16 pt icons, 24 pt rows),
// captures its own window with screencapture and reports where the first
// name is drawn, in the image's pixels. It never requests screen-recording
// permission.
//
// Usage: native-list-macos OUTPUT.png light|dark
import AppKit
import CoreGraphics
import Foundation

func output(_ value: [String: Any]) {
    let bytes = try! JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(bytes)
    FileHandle.standardOutput.write(Data([10]))
}

let arguments = CommandLine.arguments
guard arguments.count == 3, ["light", "dark"].contains(arguments[2]) else {
    output(["status": "unavailable", "reason": "expected OUTPUT.png light|dark"])
    exit(2)
}
let outputPath = arguments[1]
let dark = arguments[2] == "dark"
guard CGPreflightScreenCaptureAccess() else {
    output(["status": "unavailable", "reason": "existing screen-recording permission is absent"])
    exit(0)
}
let names = ["Documents", "Photos", "Data"]

final class Source: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    var labels: [NSTextField] = []

    func numberOfRows(in tableView: NSTableView) -> Int { names.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = NSTableCellView()
        let icon = NSImageView(image: NSWorkspace.shared.icon(for: .folder))
        icon.frame = NSRect(x: 4, y: 4, width: 16, height: 16)
        icon.imageScaling = .scaleProportionallyUpOrDown
        let label = NSTextField(labelWithString: names[row])
        label.font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        label.lineBreakMode = .byTruncatingTail
        label.sizeToFit()
        label.frame.origin = NSPoint(x: 26, y: (24 - label.frame.height) / 2)
        cell.addSubview(icon)
        cell.addSubview(label)
        cell.imageView = icon
        cell.textField = label
        if row == 0 { labels.append(label) }
        return cell
    }
}

let application = NSApplication.shared
application.setActivationPolicy(.regular)
application.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)

let window = NSWindow(
    contentRect: NSRect(x: 200, y: 300, width: 360, height: 140),
    styleMask: [.titled],
    backing: .buffered,
    defer: false
)
window.title = "Native list reference"
let table = NSTableView()
table.headerView = nil
table.style = .fullWidth
table.rowHeight = 24
table.intercellSpacing = NSSize(width: 0, height: 0)
let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("name"))
column.width = 340
table.addTableColumn(column)
let source = Source()
table.dataSource = source
table.delegate = source
let scroll = NSScrollView(frame: window.contentView!.bounds)
scroll.autoresizingMask = [.width, .height]
scroll.documentView = table
scroll.hasVerticalScroller = false
window.contentView!.addSubview(scroll)
table.reloadData()
window.makeKeyAndOrderFront(nil)
application.activate()

// Let AppKit lay out and draw the rows before the capture.
let deadline = Date().addingTimeInterval(1.0)
while Date() < deadline {
    RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.05))
}

guard let label = source.labels.first else {
    output(["status": "unavailable", "reason": "the table drew no rows"])
    exit(1)
}
let scale = window.backingScaleFactor
// The label's frame from the top-left of the window frame, which the
// window capture starts at.
let inWindow = label.convert(label.bounds, to: nil)
let frame = window.frame
let rect = [
    Double(inWindow.minX * scale),
    Double((frame.height - inWindow.maxY) * scale),
    Double(inWindow.width * scale),
    Double(inWindow.height * scale),
]
let capture = Process()
capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
capture.arguments = ["-x", "-o", "-l", String(window.windowNumber), outputPath]
do {
    try capture.run()
    capture.waitUntilExit()
} catch {
    output(["status": "unavailable", "reason": "screencapture failed: \(error)"])
    exit(1)
}
guard capture.terminationStatus == 0, FileManager.default.fileExists(atPath: outputPath) else {
    output(["status": "unavailable", "reason": "screencapture exited with \(capture.terminationStatus)"])
    exit(1)
}
let font = label.font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
output([
    "status": "captured",
    "toolkit": "AppKit NSTableView",
    "appearance": dark ? "dark" : "light",
    "label": names[0],
    "label_rect": rect,
    "scale": Double(scale),
    "font": [
        "name": font.fontName,
        "family": font.familyName ?? "",
        "points": Double(font.pointSize),
        "cap_height_points": Double(font.capHeight),
    ],
    "row_points": 24,
    "icon_points": 16,
    "capture_api": "/usr/sbin/screencapture -x -o -l",
    "process_id": ProcessInfo.processInfo.processIdentifier,
])
exit(0)
