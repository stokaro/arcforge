// An app that takes dropped files the way most Mac apps do. Its window
// reads their file URLs from the drag pasteboard when the button is
// released, and files dropped on its Dock icon arrive as an open request.
// It reads each file at once. The app-drop probe (#540) drops ArcForge's
// archive entries on its window and checks what it recorded, and that no
// drop meant for another app reached it.
//
// It records the deliveries in received-urls.json beside its app bundle.

import AppKit
import UniformTypeIdentifiers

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

final class DragFile: NSObject, NSPasteboardItemDataProvider, NSFilePromiseProviderDelegate {
    let url: URL

    init(_ url: URL) {
        self.url = url
    }

    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem, provideDataForType type: NSPasteboard.PasteboardType) {
        let wrote = item.setString(url.absoluteString, forType: type)
        FileHandle.standardError.write(Data("AppKit requested the lazy URL: \(wrote)\n".utf8))
    }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, fileNameForType type: String) -> String {
        FileHandle.standardError.write(Data("AppKit requested the promised name\n".utf8))
        return url.lastPathComponent
    }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, writePromiseTo destination: URL,
                             completionHandler: @escaping @Sendable ((any Error)?) -> Void) {
        var coordinationError: NSError?
        var copyError: (any Error)?
        NSFileCoordinator().coordinate(writingItemAt: destination, error: &coordinationError) { coordinated in
            do { try FileManager.default.copyItem(at: url, to: coordinated) }
            catch { copyError = error }
        }
        FileHandle.standardError.write(Data("AppKit requested the file promise write\n".utf8))
        completionHandler(coordinationError ?? copyError)
    }
}

final class FilePromiseWithURL: NSFilePromiseProvider {
    var file: URL?
    var urlFirst = true

    override func writableTypes(for pasteboard: NSPasteboard) -> [NSPasteboard.PasteboardType] {
        let promisedTypes = super.writableTypes(for: pasteboard)
        return urlFirst ? [.fileURL] + promisedTypes : promisedTypes + [.fileURL]
    }

    override func writingOptions(forType type: NSPasteboard.PasteboardType, pasteboard: NSPasteboard) -> NSPasteboard.WritingOptions {
        type == .fileURL ? .promised : super.writingOptions(forType: type, pasteboard: pasteboard)
    }

    override func pasteboardPropertyList(forType type: NSPasteboard.PasteboardType) -> Any? {
        if type == .fileURL {
            FileHandle.standardError.write(Data("AppKit requested the URL from its promise writer\n".utf8))
            return file?.absoluteString
        }
        return super.pasteboardPropertyList(forType: type)
    }
}

final class DropView: NSView, NSDraggingSource {
    private let output: URL
    private let sourceFile: String?
    private let sourceMode: String?
    private var dragFileProvider: DragFile?
    private var received = 0

    init(frame: NSRect, output: URL, sourceFile: String?, sourceMode: String?) {
        self.output = output
        self.sourceFile = sourceFile
        self.sourceMode = sourceMode
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
        if sourceFile != nil {
            setAccessibilityElement(true)
            setAccessibilityRole(.group)
            setAccessibilityLabel("File drag source")
        }
    }

    required init?(coder: NSCoder) { nil }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { .copy }

    // This diagnostic also exercises the deprecated dragFile API as a control.
    @available(macOS, deprecated: 10.7)
    override func mouseDown(with event: NSEvent) {
        guard let sourceFile else { return super.mouseDown(with: event) }
        let point = convert(event.locationInWindow, from: nil)
        let icon = NSRect(x: point.x - 16, y: point.y - 16, width: 32, height: 32)
        if sourceMode == "legacy" {
            startLegacyDrag(sourceFile, from: icon, event: event)
            return
        }
        let url = URL(fileURLWithPath: sourceFile)
        let reverseItems = sourceMode == "url-before-promise"
        let providesLazyURL = sourceMode == "lazy" || sourceMode == "lazy-with-promise" || reverseItems
        let offersPromise = sourceMode == "url-with-promise" || sourceMode == "lazy-with-promise" || reverseItems
        let provider = DragFile(url)
        dragFileProvider = provider
        let image = NSWorkspace.shared.icon(forFile: sourceFile)
        if sourceMode == "one-item-url-first" || sourceMode == "one-item-promise-first" {
            let writer = FilePromiseWithURL(fileType: UTType.plainText.identifier, delegate: provider)
            writer.file = url
            writer.urlFirst = sourceMode == "one-item-url-first"
            let item = NSDraggingItem(pasteboardWriter: writer)
            item.setDraggingFrame(icon, contents: image)
            beginDraggingSession(with: [item], event: event, source: self)
            return
        }
        let item: NSDraggingItem
        if providesLazyURL {
            let writer = NSPasteboardItem()
            guard writer.setDataProvider(provider, forTypes: [.fileURL]) else {
                fatalError("The lazy URL was not offered")
            }
            item = NSDraggingItem(pasteboardWriter: writer)
        } else if sourceMode == "file-list" {
            let writer = NSPasteboardItem()
            // Use the same public.data tag mapping observed on the drag
            // pasteboard when AppKit starts its legacy dragFile control.
            guard let identifier = UTType(tag: "NSFilenamesPboardType",
                                          tagClass: UTTagClass(rawValue: "com.apple.nspboard-type"),
                                          conformingTo: .data)?.identifier else {
                fatalError("The filename list pasteboard type could not be resolved")
            }
            let filenames = NSPasteboard.PasteboardType(identifier)
            let wroteList = writer.setPropertyList([sourceFile], forType: filenames)
            let wroteURL = writer.setString(url.absoluteString, forType: .fileURL)
            guard wroteList, wroteURL else { fatalError("The file-list control did not offer both types") }
            FileHandle.standardError.write(Data("AppKit file list and URL published: \(identifier)\n".utf8))
            item = NSDraggingItem(pasteboardWriter: writer)
        } else {
            item = NSDraggingItem(pasteboardWriter: url as NSURL)
        }
        item.setDraggingFrame(icon, contents: offersPromise && !reverseItems ? nil : image)
        if offersPromise {
            let writer = NSFilePromiseProvider(fileType: UTType.plainText.identifier, delegate: provider)
            let promise = NSDraggingItem(pasteboardWriter: writer)
            promise.setDraggingFrame(icon, contents: reverseItems ? nil : image)
            beginDraggingSession(with: reverseItems ? [item, promise] : [promise, item], event: event, source: self)
        } else {
            beginDraggingSession(with: [item], event: event, source: self)
        }
    }

    @available(macOS, deprecated: 10.7)
    private func startLegacyDrag(_ sourceFile: String, from icon: NSRect, event: NSEvent) {
        let started = dragFile(sourceFile, from: icon, slideBack: true, event: event)
        FileHandle.standardError.write(Data("AppKit dragFile started: \(started)\n".utf8))
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        guard context == .outsideApplication else { return [] }
        return [.copy, .generic]
    }

    func draggingSession(_ session: NSDraggingSession, willBeginAt screenPoint: NSPoint) {
        FileHandle.standardError.write(Data("AppKit \(sourceMode ?? "default") drag started\n".utf8))
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        FileHandle.standardError.write(Data("AppKit \(sourceMode ?? "default") drag ended with operation \(operation.rawValue)\n".utf8))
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
let sourceMode = CommandLine.arguments.dropFirst(2).first
window.title = sourceFile == nil ? "File URL Receiver" : "File drag control"
if sourceFile != nil { window.level = .floating }
let view = DropView(frame: NSRect(x: 0, y: 0, width: 520, height: 200), output: output,
                    sourceFile: sourceFile, sourceMode: sourceMode)
view.autoresizingMask = [.width, .height]
window.contentView = view
window.makeKeyAndOrderFront(nil)
application.activate(ignoringOtherApps: true)
application.run()
