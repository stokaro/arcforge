import AppKit
import ApplicationServices
import UniformTypeIdentifiers

private let files = [
    "Guide.txt": Data("the selected file\n".utf8),
    "Notes/Notes.txt": Data("the selected folder member\n".utf8),
]
private let finderBundle = "com.apple.finder"
private let workflow = ProcessInfo.processInfo.environment

private struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

private func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

private func wait<T>(_ message: String, seconds: TimeInterval = 12, _ poll: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(seconds)
    repeat {
        if let result = poll() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
    } while Date() < deadline
    throw Failure(message)
}

private final class Promise: NSObject, NSFilePromiseProviderDelegate, @unchecked Sendable {
    let name: String
    let body: Data?
    let log: URL
    private let queue = OperationQueue()

    init(name: String, body: Data?, log: URL) {
        self.name = name
        self.body = body
        self.log = log
        super.init()
    }

    var contentType: UTType { body == nil ? .folder : .plainText }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, fileNameForType type: String) -> String {
        name
    }

    func operationQueue(for provider: NSFilePromiseProvider) -> OperationQueue { queue }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, writePromiseTo url: URL,
                             completionHandler: @escaping (Error?) -> Void) {
        do {
            try ("requested " + url.lastPathComponent).write(to: log, atomically: true, encoding: .utf8)
            if let body {
                try body.write(to: url, options: .withoutOverwriting)
            } else {
                try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
                try files["Notes/Notes.txt"]!.write(
                    to: url.appendingPathComponent("Notes.txt"), options: .withoutOverwriting
                )
            }
            completionHandler(nil)
            try? ("written " + url.lastPathComponent).write(to: log, atomically: true, encoding: .utf8)
        } catch {
            try? ("failed " + String(describing: error)).write(to: log, atomically: true, encoding: .utf8)
            completionHandler(error)
        }
    }
}

private final class ArchiveOffer: NSFilePromiseProvider {
    private let promise: Promise
    private let privateDirectory: URL
    private let lock = NSLock()

    init(promise: Promise, privateDirectory: URL) {
        self.promise = promise
        self.privateDirectory = privateDirectory
        super.init()
        fileType = promise.contentType.identifier
        delegate = promise
    }

    override func writableTypes(for pasteboard: NSPasteboard) -> [NSPasteboard.PasteboardType] {
        let types = super.writableTypes(for: pasteboard)
        return promise.body == nil ? types : types + [.fileURL]
    }

    override func writingOptions(forType type: NSPasteboard.PasteboardType,
                                 pasteboard: NSPasteboard) -> NSPasteboard.WritingOptions {
        if type == .fileURL { return .promised }
        return super.writingOptions(forType: type, pasteboard: pasteboard)
    }

    override func pasteboardPropertyList(forType type: NSPasteboard.PasteboardType) -> Any? {
        guard type == .fileURL else { return super.pasteboardPropertyList(forType: type) }
        guard let body = promise.body else { return nil }
        return lock.withLock {
            let url = privateDirectory.appendingPathComponent(promise.name)
            let journal = privateDirectory.deletingLastPathComponent().appendingPathComponent("file-url-read")
            if FileManager.default.fileExists(atPath: url.path) { return url.absoluteString }
            do {
                try "requested".write(to: journal, atomically: true, encoding: .utf8)
                try FileManager.default.createDirectory(at: privateDirectory, withIntermediateDirectories: false,
                                                        attributes: [.posixPermissions: 0o700])
                try body.write(to: url, options: .withoutOverwriting)
                try (Thread.isMainThread ? "main" : "background").write(to: journal, atomically: true, encoding: .utf8)
                return url.absoluteString
            } catch {
                try? ("failed " + String(describing: error)).write(to: journal, atomically: true, encoding: .utf8)
                return nil
            }
        }
    }
}

private final class LazyURL: NSObject, NSPasteboardItemDataProvider {
    let offer: ArchiveOffer
    init(_ offer: ArchiveOffer) { self.offer = offer }

    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem,
                    provideDataForType type: NSPasteboard.PasteboardType) {
        if let value = offer.pasteboardPropertyList(forType: type) as? String {
            item.setString(value, forType: type)
        }
    }
}

private final class Source: NSView, NSDraggingSource {
    let dir: URL
    let promises: [Promise]
    private let urlOnly: Bool
    private var urlProviders: [LazyURL] = []
    private var starting = false
    private var states: [String] = []

    init(frame: NSRect, dir: URL, fileOnly: Bool, urlOnly: Bool) {
        self.dir = dir
        self.urlOnly = urlOnly
        let selection = [
            Promise(name: "Guide.txt", body: files["Guide.txt"]!, log: dir.appendingPathComponent("file-write")),
            Promise(name: "Notes", body: nil, log: dir.appendingPathComponent("folder-write")),
        ]
        promises = fileOnly ? Array(selection.prefix(1)) : selection
        super.init(frame: frame)
    }

    required init?(coder: NSCoder) { nil }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { record("pressed") }

    override func mouseDragged(with event: NSEvent) {
        // Model the rendered workspace deciding to hand the drag to AppKit
        // after the pointer has crossed the content boundary.
        guard !starting, !bounds.contains(convert(event.locationInWindow, from: nil)) else { return }
        starting = true
        DispatchQueue.main.async {
            guard self.window != nil, NSEvent.pressedMouseButtons & 1 == 1 else {
                self.record("released-before-start")
                return
            }
            let point = self.convert(event.locationInWindow, from: nil)
            let items = self.promises.enumerated().map { index, promise in
                let provider = ArchiveOffer(promise: promise, privateDirectory: self.dir.appendingPathComponent("Editor Copy"))
                let writer: any NSPasteboardWriting
                if self.urlOnly {
                    let lazyURL = LazyURL(provider)
                    let pasteboardItem = NSPasteboardItem()
                    pasteboardItem.setDataProvider(lazyURL, forTypes: [.fileURL])
                    self.urlProviders.append(lazyURL)
                    writer = pasteboardItem
                } else {
                    writer = provider
                }
                let item = NSDraggingItem(pasteboardWriter: writer)
                item.setDraggingFrame(
                    NSRect(x: point.x - 16 + CGFloat(index * 8), y: point.y - 16, width: 32, height: 32),
                    contents: NSWorkspace.shared.icon(for: promise.contentType)
                )
                return item
            }
            let session = self.beginDraggingSession(with: items, event: event, source: self)
            session.animatesToStartingPositionsOnCancelOrFail = false
        }
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .outsideApplication ? .copy : []
    }

    func draggingSession(_ session: NSDraggingSession, willBeginAt screenPoint: NSPoint) {
        record("began")
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        record(operation == .copy ? "ended-copy" : "ended-without-copy")
    }

    func record(_ state: String) {
        states.append(state)
        do {
            try states.joined(separator: "\n").write(
                to: dir.appendingPathComponent("source-state"), atomically: true, encoding: .utf8
            )
        } catch {
            fputs("Unable to record the drag state: \(error)\n", stderr)
            exit(1)
        }
    }
}

@MainActor private func source(_ dir: URL, fileOnly: Bool, urlOnly: Bool) throws {
    guard let screen = NSScreen.main else { throw Failure("No display for the fixture") }
    let area = screen.visibleFrame
    let frame = NSRect(x: area.minX + 28, y: area.midY, width: 206, height: 86)
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = "ArcForge file promise fixture"
    window.level = .floating
    window.hidesOnDeactivate = false
    let view = Source(frame: NSRect(origin: .zero, size: frame.size), dir: dir, fileOnly: fileOnly, urlOnly: urlOnly)
    window.contentView = view
    view.addSubview(NSTextField(labelWithString: "Drag the file and folder"), positioned: .below, relativeTo: nil)
    view.subviews.first?.frame = NSRect(x: 18, y: 58, width: 180, height: 20)
    DispatchQueue.main.async {
        window.orderFrontRegardless()
        view.record("ready")
    }
    withExtendedLifetime(window) { app.run() }
}

private let editorName = "ArcForge Editor Receiver"
private let edited = Data("the editor replaced the file\n".utf8)

private final class EditorReceiver: NSView {
    let output: URL

    init(frame: NSRect, output: URL) {
        self.output = output
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
    }

    required init?(coder: NSCoder) { nil }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        if sender.draggingPasteboard.availableType(from: [.fileURL]) == .fileURL {
            try? "entered \(sender.draggingSequenceNumber)".write(
                to: output.appendingPathComponent("editor-state"), atomically: true, encoding: .utf8
            )
            return .copy
        }
        return []
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        do {
            let pasteboard = sender.draggingPasteboard
            let objects = pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            let urls = (objects ?? []).compactMap { ($0 as? NSURL).map { $0 as URL } }
            let route: String
            let file: URL
            if urls.count == 1, let received = urls.first {
                file = received
                route = "NSURL"
            } else if let value = pasteboard.string(forType: .fileURL), let received = URL(string: value) {
                file = received
                route = "public.file-url"
            } else {
                throw Failure("The editor could not read a file URL; NSURL count \(urls.count); types "
                              + (pasteboard.types ?? []).map(\.rawValue).joined(separator: ", "))
            }
            guard file.isFileURL, file.lastPathComponent == "Guide.txt",
                  try Data(contentsOf: file) == files["Guide.txt"] else {
                throw Failure("The editor did not receive the selected file and expected bytes")
            }
            try route.write(to: output.appendingPathComponent("editor-reading-api"), atomically: true, encoding: .utf8)
            try edited.write(to: file, options: .atomic)
            try "replaced \(sender.draggingSequenceNumber)".write(
                to: output.appendingPathComponent("editor-state"), atomically: true, encoding: .utf8
            )
            return true
        } catch {
            try? ("failed " + String(describing: error)).write(
                to: output.appendingPathComponent("editor-state"), atomically: true, encoding: .utf8
            )
            return false
        }
    }
}

@MainActor private func showEditor(_ dir: URL) throws {
    guard let screen = NSScreen.main else { throw Failure("No display for the fixture") }
    let area = screen.visibleFrame
    let frame = NSRect(x: area.midX, y: area.midY - 100, width: 360, height: 220)
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = editorName
    window.level = .floating
    window.hidesOnDeactivate = false
    let view = EditorReceiver(frame: NSRect(origin: .zero, size: frame.size), output: dir)
    view.setAccessibilityElement(true)
    view.setAccessibilityRole(.group)
    view.setAccessibilityLabel(editorName)
    window.contentView = view
    DispatchQueue.main.async {
        window.makeKeyAndOrderFront(nil)
        app.activate()
    }
    withExtendedLifetime(window) { app.run() }
}

private func ownedFrame(pid: pid_t, title: String?) -> CGRect? {
    guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                     kCGNullWindowID) as? [[String: Any]] else { return nil }
    let match = windows.first { item in
        if let title, item[kCGWindowName as String] as? String != title { return false }
        let layer = item[kCGWindowLayer as String] as? Int ?? -1
        return item[kCGWindowOwnerPID as String] as? pid_t == pid
            && layer == (title == nil || title == editorName ? Int(CGWindowLevelForKey(.floatingWindow)) : 0)
    }
    guard let bounds = match?[kCGWindowBounds as String] as? NSDictionary else { return nil }
    return CGRect(dictionaryRepresentation: bounds)
}

private func finderShowsItems(pid: pid_t, title: String, names: Set<String>) -> Bool {
    func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
        var result: CFTypeRef?
        return AXUIElementCopyAttributeValue(node, name as CFString, &result) == .success ? result : nil
    }
    let app = AXUIElementCreateApplication(pid)
    guard let windows = attribute(app, "AXWindows") as? [AXUIElement],
          let window = windows.first(where: { attribute($0, "AXTitle") as? String == title })
    else { return false }
    var remaining = names
    var nodes = [window]
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let node = nodes[index]
        for key in ["AXTitle", "AXValue", "AXDescription"] {
            if let value = attribute(node, key) as? String { remaining.remove(value) }
        }
        if remaining.isEmpty { return true }
        let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
        nodes += children.prefix(max(0, 768 - nodes.count))
    }
    return false
}

private func hit(_ point: CGPoint, owner: pid_t) -> Bool {
    var element: AXUIElement?
    guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),
                                           Float(point.x), Float(point.y), &element) == .success,
          let element else { return false }
    var pid: pid_t = 0
    return AXUIElementGetPid(element, &pid) == .success && pid == owner
}

private func post(_ type: CGEventType, _ at: CGPoint) throws {
    guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)
    else { throw Failure("Could not build the pointer event") }
    event.post(tap: .cghidEventTap)
    RunLoop.main.run(until: Date().addingTimeInterval(0.08))
}

private func escape() {
    for down in [true, false] {
        CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: down)?.post(tap: .cghidEventTap)
    }
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
}

private func capture(_ path: URL) throws {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", path.path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "Could not capture the composed desktop")
}

@MainActor private func replay(_ root: URL, usesEditor: Bool, urlOnly: Bool) throws {
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                "Hosted accessibility, input, or capture is unavailable")
    let target: URL
    let receiverPID: pid_t
    let receiverTitle: String
    let receiver = Process()
    defer { if receiver.isRunning { receiver.terminate(); receiver.waitUntilExit() } }
    if usesEditor {
        target = root
        receiver.executableURL = URL(fileURLWithPath: CommandLine.arguments[0] + "-receiver")
        receiver.arguments = ["editor-receiver", root.path]
        try receiver.run()
        receiverPID = receiver.processIdentifier
        receiverTitle = editorName
    } else {
        target = root.appendingPathComponent("ArcForge Published Fixture", isDirectory: true)
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
        try require(NSWorkspace.shared.open(target), "Finder could not open the fixture folder")
        receiverPID = try wait("Finder did not open") {
            NSRunningApplication.runningApplications(withBundleIdentifier: finderBundle).first?.processIdentifier
        }
        receiverTitle = target.lastPathComponent
    }
    let receiverFrame = try wait("The receiver did not show its window") {
        ownedFrame(pid: receiverPID, title: receiverTitle)
    }
    let destination = CGPoint(x: receiverFrame.minX + receiverFrame.width * 0.72,
                              y: receiverFrame.minY + receiverFrame.height * 0.62)
    func receiptEntries() throws -> [String] {
        if usesEditor { return [] }
        return try FileManager.default.contentsOfDirectory(atPath: target.path).filter { $0 != ".DS_Store" }
    }
    func editorState() -> String {
        (try? String(contentsOf: root.appendingPathComponent("editor-state"), encoding: .utf8)) ?? ""
    }
    var lastEditorSequence: String?
    for cancel in [true, false] {
        let name = cancel ? "cancel" : "drop"
        let state = root.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: state, withIntermediateDirectories: false)
        func sourceState() -> String { (try? String(contentsOf: state.appendingPathComponent("source-state"), encoding: .utf8)) ?? "" }
        func writes() -> [String?] {
            ["file-write", "folder-write", "file-url-read"].map {
                try? String(contentsOf: state.appendingPathComponent($0), encoding: .utf8)
            }
        }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        let mode = urlOnly ? "control-source" : usesEditor ? "editor-source" : "source"
        process.arguments = [mode, state.path]
        try process.run()
        var heldAt: CGPoint?
        defer {
            if heldAt != nil {
                if sourceState().contains("began"), !sourceState().contains("ended-") {
                    escape()
                    _ = try? wait("The failed gesture did not end", seconds: 2) {
                        sourceState().contains("ended-") ? true : nil
                    }
                }
                // Remove the drag source before releasing a button that might
                // still own a session. A failed check must never finish a drop.
                if process.isRunning { process.terminate(); process.waitUntilExit() }
                try? post(.leftMouseUp, CGPoint(x: 24, y: 120))
            } else if process.isRunning {
                process.terminate()
                process.waitUntilExit()
            }
        }
        _ = try wait("Source was not ready") { sourceState() == "ready" ? true : nil }
        let frame = try wait("Source window was unavailable") { ownedFrame(pid: process.processIdentifier, title: nil) }
        let start = CGPoint(x: frame.midX, y: frame.minY + frame.height * 0.77)
        let outside = CGPoint(x: frame.maxX + 12, y: start.y)
        try require(hit(start, owner: process.processIdentifier), "The pointer source is outside the fixture view")
        if usesEditor {
            _ = NSRunningApplication(processIdentifier: receiverPID)?.activate()
        }
        _ = try wait("The pointer destination is outside the receiver", seconds: 4) {
            hit(destination, owner: receiverPID) ? true : nil
        }
        try post(.mouseMoved, start)
        try post(.leftMouseDown, start)
        heldAt = start
        _ = try wait("Source did not get the mouse press") { sourceState().hasSuffix("pressed") ? true : nil }
        try post(.leftMouseDragged, outside)
        heldAt = outside
        _ = try wait("Starting the native drag after leaving the view failed") { sourceState().hasSuffix("began") ? true : nil }
        for step in 1...8 {
            let ratio = CGFloat(step) / 8
            let point = CGPoint(x: outside.x + (destination.x - outside.x) * ratio,
                                y: outside.y + (destination.y - outside.y) * ratio)
            try post(.leftMouseDragged, point)
            heldAt = point
        }
        if usesEditor {
            lastEditorSequence = try wait("The receiver did not accept this drag during hover") {
                let current = editorState()
                guard let sequence = current.split(separator: " ").last,
                      current.hasPrefix("entered "), String(sequence) != lastEditorSequence
                else { return nil as String? }
                return String(sequence)
            }
        }
        if !cancel { try capture(root.appendingPathComponent("01-held-over-receiver.png")) }
        let before = try receiptEntries()
        let editorCopy = state.appendingPathComponent("Editor Copy")
        try require(writes().allSatisfy { $0 == nil } && before.isEmpty
                        && !FileManager.default.fileExists(atPath: editorCopy.path),
                    "A promise materialized before release")
        if cancel {
            escape()
            _ = try wait("AppKit did not cancel before mouse-up") {
                sourceState().hasSuffix("ended-without-copy") ? true : nil
            }
        }
        try post(.leftMouseUp, destination)
        heldAt = nil
        _ = try wait("The drag ended with an unexpected operation; last state: " + sourceState()) {
            sourceState().hasSuffix(cancel ? "ended-without-copy" : "ended-copy") ? true : nil
        }
        if cancel {
            let after = try receiptEntries()
            try require(writes().allSatisfy { $0 == nil } && after.isEmpty, "Cancel wrote a promised item")
            print("Canceled without requesting either promise")
        } else if usesEditor {
            _ = try wait("The editor did not complete its read and replace") {
                editorState() == "replaced " + (lastEditorSequence ?? "") ? true : nil
            }
            let privateFile = state.appendingPathComponent("Editor Copy/Guide.txt")
            let actual = try Data(contentsOf: privateFile)
            let requests = writes()
            try require(actual == edited && requests[0] == nil && requests[1] == nil,
                        "The editor did not replace only its private URL copy")
            guard let thread = requests[2], thread == "main" || thread == "background" else {
                throw Failure("No successful lazy URL callback")
            }
            print("The editor received and replaced the private URL copy. Callback thread: " + thread)
        } else {
            do {
                _ = try wait("Finder did not receive both promises") {
                    let result = writes()
                    return result.contains(where: { $0?.hasPrefix("failed ") == true })
                        || result == ["written Guide.txt", "written Notes", nil] ? true : nil
                }
            } catch {
                throw Failure("\(error). Delegate results: \(writes())")
            }
            try require(writes() == ["written Guide.txt", "written Notes", nil],
                        "Finder received a failed promise: " + String(describing: writes()))
            let after = try receiptEntries()
            let folder = try FileManager.default.contentsOfDirectory(atPath: target.appendingPathComponent("Notes").path)
            try require(after.sorted() == ["Guide.txt", "Notes"] && folder == ["Notes.txt"],
                        "Finder received an unexpected selection")
            for (relative, expected) in files {
                let actual = try Data(contentsOf: target.appendingPathComponent(relative))
                try require(actual == expected, "Finder received different bytes for " + relative)
            }
            if (try? wait("Finder did not expose both published names", seconds: 5, {
                finderShowsItems(pid: receiverPID, title: receiverTitle, names: ["Guide.txt", "Notes"]) ? true : nil
            })) != nil {
                try capture(root.appendingPathComponent("02-finder-received.png"))
            } else {
                print("Finder window items unavailable for evidence capture; published payloads checked on disk")
            }
            print("Finder received the promised file and folder with the expected names and bytes")
        }
    }
}

@main private struct FilePromiseProbe {
    @MainActor static func main() {
        do { try run() }
        catch {
            fputs("File promise replay: \(error)\n", stderr)
            exit(1)
        }
    }

    @MainActor private static func run() throws {
        try require(workflow["GITHUB_ACTIONS"] == "true" && workflow["RUNNER_ENVIRONMENT"] == "github-hosted",
                    "Use the isolated hosted desktop")
        let args = CommandLine.arguments
        try require(args.count == 3, "Pass source or replay and an output directory")
        let dir = URL(fileURLWithPath: args[2], isDirectory: true)
        switch args[1] {
        case "source", "editor-source", "control-source":
            try source(dir, fileOnly: args[1] != "source", urlOnly: args[1] == "control-source")
        case "finder", "editor", "editor-control":
            try replay(dir, usesEditor: args[1] != "finder", urlOnly: args[1] == "editor-control")
        case "editor-receiver": try showEditor(dir)
        default: throw Failure("Unknown mode " + args[1])
        }
    }
}
