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

private func wait<T>(_ message: String, _ poll: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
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
            var coordinationError: NSError?
            var writeError: Error?
            NSFileCoordinator().coordinate(writingItemAt: url, options: [], error: &coordinationError) { item in
                do {
                    if let body {
                        try body.write(to: item, options: .withoutOverwriting)
                    } else {
                        try FileManager.default.createDirectory(at: item, withIntermediateDirectories: false)
                        try files["Notes/Notes.txt"]!.write(
                            to: item.appendingPathComponent("Notes.txt"), options: .withoutOverwriting
                        )
                    }
                } catch {
                    writeError = error
                }
            }
            if let error = coordinationError ?? writeError { throw error }
            try ("written " + url.lastPathComponent).write(to: log, atomically: true, encoding: .utf8)
            completionHandler(nil)
        } catch {
            try? ("failed " + String(describing: error)).write(to: log, atomically: true, encoding: .utf8)
            completionHandler(error)
        }
    }
}

private final class Source: NSView, NSDraggingSource {
    let dir: URL
    let promises: [Promise]
    private var starting = false
    private var states: [String] = []

    init(frame: NSRect, dir: URL) {
        self.dir = dir
        promises = [
            Promise(name: "Guide.txt", body: files["Guide.txt"]!, log: dir.appendingPathComponent("file-write")),
            Promise(name: "Notes", body: nil, log: dir.appendingPathComponent("folder-write")),
        ]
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
                let provider = NSFilePromiseProvider(fileType: promise.contentType.identifier, delegate: promise)
                let item = NSDraggingItem(pasteboardWriter: provider)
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

@MainActor private func source(_ dir: URL) throws {
    guard let screen = NSScreen.main else { throw Failure("No display for the fixture") }
    let area = screen.visibleFrame
    let frame = NSRect(x: area.minX + 28, y: area.midY, width: 206, height: 86)
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = "ArcForge file promise fixture"
    window.level = .floating
    window.hidesOnDeactivate = false
    let view = Source(frame: NSRect(origin: .zero, size: frame.size), dir: dir)
    window.contentView = view
    view.addSubview(NSTextField(labelWithString: "Drag the file and folder"), positioned: .below, relativeTo: nil)
    view.subviews.first?.frame = NSRect(x: 18, y: 58, width: 180, height: 20)
    DispatchQueue.main.async {
        window.orderFrontRegardless()
        view.record("ready")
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
            && layer == (title == nil ? Int(CGWindowLevelForKey(.floatingWindow)) : 0)
    }
    guard let bounds = match?[kCGWindowBounds as String] as? NSDictionary else { return nil }
    return CGRect(dictionaryRepresentation: bounds)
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

@MainActor private func replay(_ root: URL) throws {
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(), "Hosted input or capture is unavailable")
    let target = root.appendingPathComponent("ArcForge Published Fixture", isDirectory: true)
    try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
    try require(NSWorkspace.shared.open(target), "Finder could not open the fixture folder")
    let finder = try wait("Finder did not open") { NSRunningApplication.runningApplications(withBundleIdentifier: finderBundle).first }
    let finderFrame = try wait("Finder did not show the fixture folder") {
        ownedFrame(pid: finder.processIdentifier, title: target.lastPathComponent)
    }
    let destination = CGPoint(x: finderFrame.minX + finderFrame.width * 0.72,
                              y: finderFrame.minY + finderFrame.height * 0.62)
    let receiptEntries = { try FileManager.default.contentsOfDirectory(atPath: target.path).filter { $0 != ".DS_Store" } }
    for cancel in [true, false] {
        let name = cancel ? "cancel" : "drop"
        let state = root.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: state, withIntermediateDirectories: false)
        func sourceState() -> String { (try? String(contentsOf: state.appendingPathComponent("source-state"), encoding: .utf8)) ?? "" }
        func writes() -> [String?] {
            ["file-write", "folder-write"].map { try? String(contentsOf: state.appendingPathComponent($0), encoding: .utf8) }
        }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        process.arguments = ["source", state.path]
        try process.run()
        var heldAt: CGPoint?
        defer {
            if let heldAt {
                if sourceState().contains("began") { escape() }
                try? post(.leftMouseUp, heldAt)
            }
            if process.isRunning { process.terminate(); process.waitUntilExit() }
        }
        _ = try wait("Source was not ready") { sourceState() == "ready" ? true : nil }
        let frame = try wait("Source window was unavailable") { ownedFrame(pid: process.processIdentifier, title: nil) }
        let start = CGPoint(x: frame.midX, y: frame.minY + frame.height * 0.77)
        let outside = CGPoint(x: frame.maxX + 12, y: start.y)
        try require(hit(start, owner: process.processIdentifier), "The pointer source is outside the fixture view")
        try require(hit(destination, owner: finder.processIdentifier), "The pointer destination is outside Finder")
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
        let before = try receiptEntries()
        try require(writes().allSatisfy { $0 == nil } && before.isEmpty, "A promise wrote before release")
        if cancel { escape() }
        else { try capture(root.appendingPathComponent("01-held-over-finder.png")) }
        try post(.leftMouseUp, destination)
        heldAt = nil
        _ = try wait("The drag ended with an unexpected operation; last state: " + sourceState()) {
            sourceState().hasSuffix(cancel ? "ended-without-copy" : "ended-copy") ? true : nil
        }
        if cancel {
            let after = try receiptEntries()
            try require(writes().allSatisfy { $0 == nil } && after.isEmpty, "Cancel wrote a promised item")
            print("Canceled without requesting either promise")
        } else {
            _ = try wait("Finder did not request and receive both promises") {
                writes() == ["written Guide.txt", "written Notes"] ? true : nil
            }
            let after = try receiptEntries()
            let folder = try FileManager.default.contentsOfDirectory(atPath: target.appendingPathComponent("Notes").path)
            try require(after.sorted() == ["Guide.txt", "Notes"] && folder == ["Notes.txt"],
                        "Finder received an unexpected selection")
            for (relative, expected) in files {
                let actual = try Data(contentsOf: target.appendingPathComponent(relative))
                try require(actual == expected, "Finder received different bytes for " + relative)
            }
            try capture(root.appendingPathComponent("02-finder-received.png"))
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
        if args[1] == "source" { try source(dir) }
        else if args[1] == "replay" { try replay(dir) }
        else { throw Failure("Unknown mode " + args[1]) }
    }
}
