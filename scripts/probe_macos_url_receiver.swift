// An app that takes dropped files the way most Mac apps do. Its window
// reads their file URLs from the drag pasteboard when the button is
// released, and files dropped on its Dock icon arrive as an open request.
// It reads each file at once. The app-drop probe (#540) drops ArcForge's
// archive entries on both and checks what it recorded.
//
// Usage: probe_macos_url_receiver OUTPUT.json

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
    private var received = 0

    init(frame: NSRect, output: URL) {
        self.output = output
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { nil }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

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
        let text = received == 0 ? "Drop files here" : "Received \(received) drop(s)"
        text.draw(at: NSPoint(x: 20, y: bounds.midY - 8),
                  withAttributes: [.font: NSFont.systemFont(ofSize: NSFont.systemFontSize),
                                   .foregroundColor: NSColor.textColor])
    }
}

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("Pass the output JSON path\n".utf8))
    exit(2)
}
let output = URL(fileURLWithPath: CommandLine.arguments[1])
let application = NSApplication.shared
let delegate = Delegate(output: output)
application.delegate = delegate
application.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 120, y: 120, width: 520, height: 200),
                      styleMask: [.titled, .miniaturizable, .resizable], backing: .buffered, defer: false)
window.title = "File URL Receiver"
let view = DropView(frame: NSRect(x: 0, y: 0, width: 520, height: 200), output: output)
view.autoresizingMask = [.width, .height]
window.contentView = view
window.makeKeyAndOrderFront(nil)
application.activate(ignoringOtherApps: true)
application.run()
