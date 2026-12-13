// An app window that takes dropped files the way most Mac apps do: it reads
// their file URLs from the drag pasteboard when the button is released, and
// reads each file at once. The app-drop probe (#540) drops ArcForge's
// archive entries on it and checks what it recorded.
//
// Usage: probe_macos_url_receiver OUTPUT.json

import AppKit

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
        let files = urls.map { url -> [String: String] in
            let text = (try? Data(contentsOf: url)).flatMap { String(data: $0, encoding: .utf8) }
            return ["path": url.path, "text": text ?? ""]
        }
        received += 1
        let record: [String: Any] = ["drop": received, "files": files]
        if let data = try? JSONSerialization.data(withJSONObject: record, options: [.sortedKeys]) {
            try? data.write(to: output, options: .atomic)
        }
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
