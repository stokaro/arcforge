import AppKit

final class FileDragSource: NSView, NSDraggingSource {
    let file: URL

    init(frame: NSRect, file: URL) {
        self.file = file
        super.init(frame: frame)
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        let icon = NSWorkspace.shared.icon(forFile: file.path)
        icon.draw(in: NSRect(x: 55, y: 29, width: 40, height: 40))
        let title = file.lastPathComponent as NSString
        let font = NSFont.systemFont(ofSize: 13)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor.labelColor]
        let labelWidth = title.size(withAttributes: attributes).width
        title.draw(at: NSPoint(x: (bounds.width - labelWidth) / 2, y: 8), withAttributes: attributes)
    }

    override func mouseDown(with event: NSEvent) {
        print("Native drag began")
        fflush(stdout)
        let item = NSDraggingItem(pasteboardWriter: file as NSURL)
        let icon = NSWorkspace.shared.icon(forFile: file.path)
        let point = convert(event.locationInWindow, from: nil)
        item.setDraggingFrame(NSRect(x: point.x - 18, y: point.y - 18, width: 36, height: 36), contents: icon)
        beginDraggingSession(with: [item], event: event, source: self)
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        print("Native drag ended with operation \(operation.rawValue)")
        fflush(stdout)
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        .copy
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let screen = NSScreen.main!.visibleFrame
let rect = NSRect(x: screen.minX + 25, y: screen.midY - 38, width: 150, height: 78)
let source = NSPanel(contentRect: rect, styleMask: [.titled, .nonactivatingPanel], backing: .buffered, defer: false)
source.title = "Disk File"
source.level = .floating
source.hidesOnDeactivate = false
source.isReleasedWhenClosed = false
source.contentView = FileDragSource(frame: NSRect(origin: .zero, size: rect.size), file: URL(fileURLWithPath: CommandLine.arguments[1]))
source.orderFrontRegardless()
app.run()
