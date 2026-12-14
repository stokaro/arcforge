// An app that takes dropped files the way most Mac apps do. Its window
// reads their file URLs from the drag pasteboard when the button is
// released, and files dropped on its Dock icon arrive as an open request.
// It reads each file at once. The app-drop probe (#540) drops ArcForge's
// archive entries on its window and checks what it recorded, and that no
// drop meant for another app reached it.
//
// It records the deliveries in received-urls.json beside its app bundle.

import AppKit

/// Append one delivery to the output: how the files came and what each
/// held when it arrived.
@MainActor func record(_ via: String, _ urls: [URL], to output: URL) {
    let files = urls.map { url -> [String: String] in
        let text = (try? Data(contentsOf: url)).flatMap { String(data: $0, encoding: .utf8) }
        return ["path": url.path, "text": text ?? ""]
    }
    var drops = (try? Data(contentsOf: output))
        .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["drops"] as? [[String: Any]] ?? []
    drops.append(["via": via, "files": files])
    if let data = try? JSONSerialization.data(withJSONObject: ["drops": drops], options: [.sortedKeys]) {
        try? data.write(to: output, options: .atomic)
    }
}

final class Delegate: NSObject, NSApplicationDelegate {
    let output: URL

    init(output: URL) {
        self.output = output
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        record("open", urls, to: output)
    }
}

final class DropView: NSView {
    private let output: URL
    private let sourceFile: String?
    private var received = 0

    init(frame: NSRect, output: URL, sourceFile: String?) {
        self.output = output
        self.sourceFile = sourceFile
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
        if sourceFile != nil {
            setAccessibilityElement(true)
            setAccessibilityRole(.group)
            setAccessibilityLabel("Legacy file drag source")
        }
    }

    required init?(coder: NSCoder) { nil }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    // The Finder compatibility control uses AppKit's legacy file drag API.
    @available(macOS, deprecated: 10.7)
    override func mouseDown(with event: NSEvent) {
        guard let sourceFile else { return super.mouseDown(with: event) }
        let point = convert(event.locationInWindow, from: nil)
        let icon = NSRect(x: point.x - 16, y: point.y - 16, width: 32, height: 32)
        let started = dragFile(sourceFile, from: icon, slideBack: true, event: event)
        FileHandle.standardError.write(Data("AppKit dragFile started: \(started)\n".utf8))
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let urls = sender.draggingPasteboard.readObjects(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
        record("window", urls, to: output)
        received += 1
        needsDisplay = true
        return !urls.isEmpty
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.textBackgroundColor.setFill()
        dirtyRect.fill()
        let text = sourceFile.map { "Drag \(URL(fileURLWithPath: $0).lastPathComponent)" }
            ?? (received == 0 ? "Drop files here" : "Received \(received) drop(s)")
        text.draw(at: NSPoint(x: 20, y: bounds.midY - 8),
                  withAttributes: [.font: NSFont.systemFont(ofSize: NSFont.systemFontSize),
                                   .foregroundColor: NSColor.textColor])
    }
}

let output = Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("received-urls.json")
let application = NSApplication.shared
let delegate = Delegate(output: output)
application.delegate = delegate
application.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 120, y: 120, width: 520, height: 200),
                      styleMask: [.titled, .miniaturizable, .resizable], backing: .buffered, defer: false)
let sourceFile = CommandLine.arguments.dropFirst().first
window.title = sourceFile == nil ? "File URL Receiver" : "Legacy file drag"
if sourceFile != nil { window.level = .floating }
let view = DropView(frame: NSRect(x: 0, y: 0, width: 520, height: 200), output: output, sourceFile: sourceFile)
view.autoresizingMask = [.width, .height]
window.contentView = view
window.makeKeyAndOrderFront(nil)
application.activate(ignoringOtherApps: true)
application.run()
