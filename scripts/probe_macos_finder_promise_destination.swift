import AppKit
import ApplicationServices
import UniformTypeIdentifiers

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func wait<T>(_ message: String, _ poll: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(16)
    repeat {
        if let result = poll() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
    } while Date() < deadline
    throw Failure(message)
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func windows(_ app: AXUIElement) -> [AXUIElement] {
    attribute(app, "AXWindows") as? [AXUIElement] ?? []
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func place(_ window: AXUIElement, _ frame: CGRect) throws {
    var origin = frame.origin
    var size = frame.size
    guard let sizeValue = AXValueCreate(.cgSize, &size), let originValue = AXValueCreate(.cgPoint, &origin)
    else { throw Failure("Could not encode the fixture window frame") }
    try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, sizeValue) == .success,
                "The fixture window did not accept a size")
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, originValue) == .success,
                "The fixture window did not accept a position")
}

func hit(_ point: CGPoint, owner: pid_t) -> Bool {
    var element: AXUIElement?
    guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),
                                           Float(point.x), Float(point.y), &element) == .success,
          let element else { return false }
    var pid: pid_t = 0
    return AXUIElementGetPid(element, &pid) == .success && pid == owner
}

func post(_ type: CGEventType, _ at: CGPoint, flags: CGEventFlags = []) throws {
    guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)
    else { throw Failure("Could not build the pointer event") }
    event.flags = flags
    event.post(tap: .cghidEventTap)
    RunLoop.main.run(until: Date().addingTimeInterval(0.09))
}

func key(_ code: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
    }
    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
}

func capture(_ output: URL, _ name: String) throws {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", output.appendingPathComponent(name + ".png").path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "Could not capture the composed desktop")
}

func finderIcon(in window: AXUIElement, for file: URL) -> CGPoint? {
    let names = [file.lastPathComponent, file.deletingPathExtension().lastPathComponent]
    let fileURL = file.resolvingSymlinksInPath()
    guard let windowFrame = bounds(window) else { return nil }
    var nodes = attribute(window, "AXChildren") as? [AXUIElement] ?? []
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let node = nodes[index]
        let labels = ["AXTitle", "AXDescription", "AXValue", "AXFilename"].compactMap { attribute(node, $0) as? String }
        let url = (attribute(node, "AXURL") as? URL)?.resolvingSymlinksInPath()
        let labeled = labels.contains { label in names.contains { label == $0 || label.hasPrefix($0 + ", ") } }
        if (url == fileURL || labeled), let frame = bounds(node),
           frame.width < windowFrame.width / 2, frame.height < windowFrame.height / 2 {
            let point = CGPoint(x: frame.midX, y: frame.midY)
            if windowFrame.contains(point) { return point }
        }
        let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
        nodes += children.prefix(max(0, 768 - nodes.count))
    }
    return nil
}


func dockItem(_ title: String) -> CGRect? {
    guard let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first
    else { return nil }
    let root = AXUIElementCreateApplication(dock.processIdentifier)
    for list in attribute(root, "AXChildren") as? [AXUIElement] ?? [] {
        for item in attribute(list, "AXChildren") as? [AXUIElement] ?? [] {
            if attribute(item, "AXTitle") as? String == title, let frame = bounds(item) { return frame }
        }
    }
    return nil
}

/// The Dock grows a new tile from nothing and moves the others aside, so the
/// frame counts only once it has an icon's size and stays put.
func settledDockItem(_ title: String) throws -> CGRect {
    try wait("\(title) did not settle in the Dock") { () -> CGRect? in
        guard let first = dockItem(title), first.width >= 24, first.height >= 24 else { return nil }
        RunLoop.main.run(until: Date().addingTimeInterval(0.7))
        return dockItem(title) == first ? first : nil
    }
}

private let original = Data("original bytes\n".utf8)
private let promised = Data("promised bytes\n".utf8)
private let requestedName = "Guide.txt"
private let alternateName = "Guide selected by the source.txt"

private func trace(_ value: String) {
    FileHandle.standardOutput.write(Data((value + "\n").utf8))
}

private final class CompanionProvider: NSObject, NSPasteboardItemDataProvider {
    let url: URL
    let mode: String

    init(url: URL, mode: String) {
        self.url = url
        self.mode = mode
    }

    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem,
                    provideDataForType type: NSPasteboard.PasteboardType) {
        guard type == .fileURL else { return }
        trace("\(mode) requested a lazy file URL")
        do {
            if !FileManager.default.fileExists(atPath: url.path) {
                try promised.write(to: url, options: .withoutOverwriting)
            }
            guard try Data(contentsOf: url) == promised else {
                throw Failure("The companion file differs from the fixture")
            }
            trace("\(mode) provided a lazy file URL: \(item.setString(url.absoluteString, forType: type))")
        } catch {
            trace("\(mode) lazy file URL failed: \(error)")
        }
    }
}

private final class SourceView: FinderProbeSourceView, NSDraggingSource {
    let modern: FinderProbePromise
    let modernSibling: FinderProbePromise?
    let destination: URL
    let mode: String
    let companion: URL?
    let lazyCompanion: CompanionProvider?
    var deferred: (path: URL, replace: Bool)?

    init(destination: URL, mode: String, companion: URL?) {
        self.destination = destination
        self.mode = mode
        self.companion = companion
        lazyCompanion = mode.contains("-lazy")
            ? companion.map { CompanionProvider(url: $0, mode: mode) }
            : nil
        let promises = OperationQueue()
        promises.maxConcurrentOperationCount = 1
        let batch = mode.hasPrefix("modern-choice-batch-") ? FinderProbeBatch() : nil
        modern = FinderProbePromise(name: requestedName, contents: promised, directory: destination,
                                    askAboutConflict: mode.hasPrefix("modern-choice-") && batch == nil,
                                    queue: promises, batch: batch)
        modernSibling = batch.map {
            FinderProbePromise(name: "Other.txt", contents: promised, directory: destination,
                               askAboutConflict: false, queue: promises, batch: $0)
        }
        super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: CGRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        "Drag Guide.txt".draw(at: CGPoint(x: 24, y: bounds.midY),
                              withAttributes: [.font: NSFont.systemFont(ofSize: 18)])
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    @available(macOS, deprecated: 10.13)
    override func mouseDown(with event: NSEvent) {
        let start = convert(event.locationInWindow, from: nil)
        let icon = NSRect(x: start.x - 16, y: start.y - 16, width: 32, height: 32)
        if mode.hasPrefix("url-lazy-") {
            guard let writer = companionWriter() else { return }
            let item = NSDraggingItem(pasteboardWriter: writer)
            item.setDraggingFrame(icon, contents: NSWorkspace.shared.icon(for: .plainText))
            beginDraggingSession(with: [item], event: event, source: self)
        } else if mode.hasPrefix("url-"), let companion {
            let item = NSDraggingItem(pasteboardWriter: companion as NSURL)
            item.setDraggingFrame(icon, contents: NSWorkspace.shared.icon(for: .plainText))
            beginDraggingSession(with: [item], event: event, source: self)
        } else if mode.hasPrefix("modern") {
            trace("\(mode) mouse down")
            let item = NSDraggingItem(pasteboardWriter: NSFilePromiseProvider(fileType: "public.plain-text", delegate: modern))
            item.setDraggingFrame(icon, contents: NSWorkspace.shared.icon(for: .plainText))
            var items = [item]
            if let modernSibling {
                let sibling = NSDraggingItem(pasteboardWriter: NSFilePromiseProvider(
                    fileType: "public.plain-text", delegate: modernSibling
                ))
                sibling.setDraggingFrame(icon.offsetBy(dx: 4, dy: -4), contents: NSWorkspace.shared.icon(for: .plainText))
                items.append(sibling)
            }
            if mode.contains("-lazy") {
                guard let writer = companionWriter() else { return }
                let urlItem = NSDraggingItem(pasteboardWriter: writer)
                urlItem.setDraggingFrame(icon, contents: nil)
                items.append(urlItem)
            }
            beginDraggingSession(with: items, event: event, source: self)
        } else {
            trace("\(mode) mouse down")
            let started = dragPromisedFiles(ofTypes: ["txt"], from: icon, source: self, slideBack: true, event: event)
            trace("\(mode) drag returned: \(started)")
            if let deferred {
                do {
                    if deferred.replace {
                        guard try Data(contentsOf: deferred.path) == original else {
                            throw Failure("The fixture changed while the question was open")
                        }
                        try promised.write(to: deferred.path, options: .atomic)
                    } else {
                        try promised.write(to: deferred.path, options: .withoutOverwriting)
                    }
                    trace("\(mode) wrote \(deferred.path.lastPathComponent)")
                } catch {
                    trace("\(mode) write failed: \(error)")
                }
            }
        }
    }

    private func companionWriter() -> NSPasteboardItem? {
        guard let lazyCompanion else { return nil }
        let item = NSPasteboardItem()
        guard item.setDataProvider(lazyCompanion, forTypes: [.fileURL]) else {
            trace("\(mode) could not register the lazy file URL")
            return nil
        }
        return item
    }

    @available(macOS, deprecated: 10.13)
    override func namesOfPromisedFilesDropped(atDestination url: URL) -> [String]? {
        trace("\(mode) destination callback")
        guard url.isFileURL,
              url.resolvingSymlinksInPath().path == destination.resolvingSymlinksInPath().path else {
                let path = url.resolvingSymlinksInPath()
                if path.path == "/System/Applications" || path.path == "/Applications" {
                    trace("\(mode) destination was the Finder applications directory; will not write there")
                } else if path.path == URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath().path {
                    trace("\(mode) destination was the user's temporary directory; will not write there")
                } else {
                    trace("\(mode) destination was not the selected fixture folder")
                }
            return nil
        }
        var name = alternateName
        var replace = false
        if mode.hasPrefix("choice-") {
            let question = NSAlert()
            question.messageText = "Guide.txt already exists"
            question.informativeText = "Keep both files or replace the existing fixture."
            question.addButton(withTitle: "Keep Both")
            question.addButton(withTitle: "Replace").hasDestructiveAction = true
            question.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
            switch question.runModal() {
            case .alertFirstButtonReturn:
                break
            case .alertSecondButtonReturn:
                name = requestedName
                replace = true
            default:
                return nil
            }
        }
        deferred = (url.appendingPathComponent(name), replace)
        return [name]
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? [] : [.copy, .generic]
    }

    func draggingSession(_ session: NSDraggingSession, willBeginAt screenPoint: NSPoint) {
        let board = session.draggingPasteboard
        let promisedTypes = board.types ?? []
        trace("\(mode) drag started with pasteboard types: \(promisedTypes.map(\.rawValue))")
        if mode.hasPrefix("hybrid"), let companion {
            let attached: Bool
            if mode.contains("-lazy") {
                attached = companionWriter().map { board.writeObjects([$0]) } ?? false
            } else {
                let change = board.addTypes([.fileURL], owner: nil)
                attached = change != 0 && board.setString(companion.absoluteString, forType: .fileURL)
            }
            trace("hybrid URL attached: \(attached), item count: \(board.pasteboardItems?.count ?? 0)")
        }
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        trace("\(mode) drag ended: \(operation.rawValue)")
    }
}

@main private struct PromiseDestinationReplay {
    @MainActor static func main() {
        do {
            let args = CommandLine.arguments
            if args.count == 5 && args[1] == "--source" {
                if let sentinel = ProcessInfo.processInfo.environment["FINDER_PROBE_SANDBOX_SENTINEL"] {
                    try require((try? Data(contentsOf: URL(fileURLWithPath: sentinel))) == nil,
                                "The sandboxed source could read the unopened control file")
                    trace("The sandboxed source could not read the unopened control file")
                }
                let app = NSApplication.shared
                app.setActivationPolicy(.regular)
                app.finishLaunching()
                let source = SourceView(destination: URL(fileURLWithPath: args[3]), mode: args[2],
                                        companion: URL(fileURLWithPath: args[4]))
                let window = NSWindow(contentRect: CGRect(x: 30, y: 460, width: 450, height: 250),
                                      styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
                window.title = "Promise source"
                window.contentView = source
                window.makeKeyAndOrderFront(nil)
                withExtendedLifetime(window) { app.run() }
                return
            }
            try require(args.count == 3 || (args.count == 4 && ["--url-conflict", "--modern-conflict", "--sandbox-approved-replace"].contains(args[3])),
                        "Pass an output directory and the receiver app bundle")
            let env = ProcessInfo.processInfo.environment
            try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted",
                        "Use the isolated hosted desktop")
            try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                        "Hosted accessibility, input, or capture is unavailable")
            let output = URL(fileURLWithPath: args[1], isDirectory: true)
            var failures = [String]()
            let modes = switch args.count == 4 ? args[3] : "" {
            case "--url-conflict": ["url-lazy-cancel", "url-lazy-keep", "url-lazy-replace"]
            case "--sandbox-approved-replace": ["modern", "modern-choice-replace"]
            case "--modern-conflict":
                ["modern", "modern-choice-stop", "modern-choice-keep", "modern-choice-replace",
                 "modern-choice-batch-stop", "modern-choice-batch-keep"]
            default: ["modern", "legacy", "hybrid-lazy", "choice-cancel", "choice-keep", "choice-replace"]
            }
            for mode in modes {
                do { try run(output, mode: mode) }
                catch {
                    failures.append("\(mode): \(error)")
                    try? capture(output, "\(mode)-failed")
                }
            }
            if args.count == 3 {
                do { try runApp(output, receiver: URL(fileURLWithPath: args[2], isDirectory: true)) }
                catch {
                    failures.append("App destinations: \(error)")
                    try? capture(output, "app-destinations-failed")
                }
            }
            try require(failures.isEmpty, failures.joined(separator: "\n"))
        } catch {
            FileHandle.standardError.write(Data("Finder promise replay: \(error)\n".utf8))
            exit(1)
        }
    }

    @MainActor private static func run(_ output: URL, mode: String) throws {
        let folder = output.appendingPathComponent("Promise test \(mode)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let existing = folder.appendingPathComponent(requestedName)
        try original.write(to: existing, options: .withoutOverwriting)

        try require(NSWorkspace.shared.open(folder), "Finder could not open the fixture folder")
        let finder = try wait("Finder did not register a process") {
            NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
        }
        let finderAX = AXUIElementCreateApplication(finder.processIdentifier)
        let finderWindow = try wait("Finder did not show \(folder.lastPathComponent)") {
            windows(finderAX).first { attribute($0, "AXTitle") as? String == folder.lastPathComponent }
        }
        _ = finder.activate()
        _ = try wait("Finder did not activate") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier ? true : nil
        }
        key(19, flags: .maskCommand)
        let screen = CGDisplayBounds(CGMainDisplayID())
        try place(finderWindow, CGRect(x: screen.minX + screen.width * 0.48,
                                      y: screen.minY + screen.height * 0.34,
                                      width: screen.width * 0.51, height: screen.height * 0.54))

        let urlConflict = mode.hasPrefix("url-lazy-")
        let companion: URL
        if urlConflict {
            let prepared = output.appendingPathComponent("Companion URL-\(mode)", isDirectory: true)
            try FileManager.default.createDirectory(at: prepared, withIntermediateDirectories: false)
            companion = prepared.appendingPathComponent(requestedName)
        } else {
            companion = output.appendingPathComponent("Companion URL-\(mode).txt")
        }
        if !mode.contains("-lazy") {
            try promised.write(to: companion, options: .withoutOverwriting)
        }
        let sourceTrace = output.appendingPathComponent("\(mode)-source.log")
        try Data().write(to: sourceTrace, options: .withoutOverwriting)
        let sourceLog = try FileHandle(forWritingTo: sourceTrace)
        defer { try? sourceLog.close() }
        let process = Process()
        let environment = ProcessInfo.processInfo.environment
        process.executableURL = environment["FINDER_PROBE_SOURCE"].map { URL(fileURLWithPath: $0) }
            ?? Bundle.main.executableURL
        process.arguments = ["--source", mode, folder.path, companion.path]
        process.standardOutput = sourceLog
        process.standardError = sourceLog
        try process.run()
        var heldAt: CGPoint?
        defer {
            if let heldAt { key(53); try? post(.leftMouseUp, heldAt) }
            if process.isRunning { process.terminate(); process.waitUntilExit() }
        }
        let sourceAX = AXUIElementCreateApplication(process.processIdentifier)
        let sourceWindow = try wait("The \(mode) promise source did not open") {
            windows(sourceAX).first { attribute($0, "AXTitle") as? String == "Promise source" }
        }
        try place(sourceWindow, CGRect(x: screen.minX + 30, y: screen.minY + 45,
                                       width: screen.width * 0.36, height: 250))
        _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
        if NSWorkspace.shared.frontmostApplication?.processIdentifier != process.processIdentifier,
           let frame = bounds(sourceWindow) {
            let caption = CGPoint(x: frame.midX, y: frame.minY + 13)
            try require(hit(caption, owner: process.processIdentifier), "The source title bar was not exposed")
            try post(.leftMouseDown, caption)
            try post(.leftMouseUp, caption)
        }
        _ = try wait("The \(mode) promise source was not active before the drag") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
        }
        let (start, end) = try wait("The source and Finder drop points were not exposed") { () -> (CGPoint, CGPoint)? in
            guard let from = bounds(sourceWindow), let to = bounds(finderWindow) else { return nil }
            let start = CGPoint(x: from.midX, y: from.midY)
            let end = CGPoint(x: to.midX, y: to.minY + to.height * 0.55)
            return hit(start, owner: process.processIdentifier) && hit(end, owner: finder.processIdentifier)
                ? (start, end) : nil
        }

        try post(.mouseMoved, start)
        try post(.leftMouseDown, start)
        heldAt = start
        for step in 1...14 {
            let fraction = CGFloat(step) / 14
            let point = CGPoint(x: start.x + (end.x - start.x) * fraction,
                                y: start.y + (end.y - start.y) * fraction)
            try post(.leftMouseDragged, point)
            heldAt = point
        }
        try capture(output, "\(mode)-held")
        let before = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0 != ".DS_Store" }
        try require(before == [requestedName], "The \(mode) source wrote before release")
        try post(.leftMouseUp, end)
        heldAt = nil

        if urlConflict {
            var verified = false
            defer { if !verified { key(53) } }
            try verifyFinderURLConflict(output, mode: mode, finder: finderAX, destination: folder,
                                        existing: existing, companion: companion)
            verified = true
            return
        }

        if mode.hasPrefix("modern-choice-") {
            try verifyModernConflict(output, mode: mode, finder: finderAX, finderWindow: finderWindow,
                                     source: sourceAX, destination: folder, existing: existing, sourceTrace: sourceTrace)
            return
        }

        let chosen: String? = switch mode {
        case "choice-cancel": "Cancel"
        case "choice-keep": "Keep Both"
        case "choice-replace": "Replace"
        default: nil
        }
        if let chosen {
            let button = try wait("The native conflict question did not show \(chosen)") { () -> AXUIElement? in
                var nodes = windows(sourceAX)
                for index in 0..<384 {
                    guard index < nodes.count else { break }
                    let node = nodes[index]
                    if attribute(node, "AXRole") as? String == "AXButton",
                       attribute(node, "AXTitle") as? String == chosen {
                        return node
                    }
                    let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
                    nodes += children.prefix(max(0, 384 - nodes.count))
                }
                return nil
            }
            let atQuestion = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0 != ".DS_Store" }
            let unchanged = try Data(contentsOf: existing)
            try require(atQuestion == [requestedName] && unchanged == original,
                        "The \(mode) destination changed before the user answered")
            try capture(output, "\(mode)-question")
            try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
                        "Could not invoke the native \(chosen) button")
            let log = try wait("The \(mode) drag did not complete") { () -> String? in
                guard let text = try? String(contentsOf: sourceTrace, encoding: .utf8),
                      text.contains("\(mode) drag returned:"), text.contains("\(mode) destination callback") else {
                    return nil
                }
                return text
            }
            if mode != "choice-cancel" {
                let delivered = mode == "choice-replace" ? existing : folder.appendingPathComponent(alternateName)
                _ = try wait("The file from \(chosen) did not arrive") {
                    (try? Data(contentsOf: delivered)) == promised ? true : nil
                }
            } else {
                try require(!log.contains("wrote "), "Cancel left a written file")
            }
            let names = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0 != ".DS_Store" }.sorted()
            let expected = mode == "choice-keep" ? [requestedName, alternateName].sorted() : [requestedName]
            try require(names == expected, "The \(mode) destination names did not match the choice")
            trace("native conflict choice passed: \(chosen)")
        } else if mode == "modern" {
            let numbered = folder.appendingPathComponent("Guide 2.txt")
            _ = try wait("The modern positive control did not deliver the numbered file") {
                (try? Data(contentsOf: numbered)) == promised ? true : nil
            }
            let log = try String(contentsOf: sourceTrace, encoding: .utf8)
            try require(log.contains("modern destination: Guide 2.txt"), "The modern callback did not see Finder's assigned name")
        } else {
            let log = try wait("The legacy drag did not return after release") { () -> String? in
                guard let text = try? String(contentsOf: sourceTrace, encoding: .utf8),
                      text.contains("\(mode) drag returned:") else { return nil }
                return text
            }
            if log.contains("\(mode) destination callback") {
                let alternate = folder.appendingPathComponent(alternateName)
                _ = try wait("Finder asked the legacy source but the alternate file did not arrive") {
                    (try? Data(contentsOf: alternate)) == promised ? true : nil
                }
                trace("\(mode) result: destination callback let the source choose the name")
            } else {
                let names = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0 != ".DS_Store" }
                try require(names == [requestedName], "The \(mode) drag left unexpected files without a destination callback")
                trace("\(mode) result: Finder did not invoke the destination callback")
            }
            if mode.hasPrefix("hybrid") {
                try require(log.contains("hybrid URL attached: true"), "The companion URL was not attached to the drag")
            }
            if mode == "hybrid-lazy" {
                try require(log.contains("\(mode) destination callback"), "Finder did not request the legacy promise")
            }
        }
        let bytes = try Data(contentsOf: existing)
        try require(bytes == (mode == "choice-replace" ? promised : original),
                    "The original file did not match the choice during the \(mode) probe")
        try capture(output, "\(mode)-after-release")
    }

    @MainActor private static func verifyModernConflict(
        _ output: URL, mode: String, finder: AXUIElement, finderWindow: AXUIElement,
        source: AXUIElement, destination: URL, existing: URL, sourceTrace: URL
    ) throws {
        let choice = switch mode {
        case "modern-choice-stop", "modern-choice-batch-stop": "Stop"
        case "modern-choice-keep", "modern-choice-batch-keep": "Keep Both"
        default: "Replace"
        }
        let keepsBoth = choice == "Keep Both"
        let replaces = choice == "Replace"
        let numberedName = "Guide 2.txt"
        let batch = mode.hasPrefix("modern-choice-batch-")
        var answered = false
        defer { if !answered { key(53) } }
        if replaces && ProcessInfo.processInfo.environment["FINDER_PROBE_AUTHORIZE_FOLDER"] == "1" {
            let choose = try wait("The sandboxed source did not open its native folder chooser") {
                findButton("Choose Folder", in: source)
            }
            try capture(output, "\(mode)-choose-folder")
            try require(AXUIElementPerformAction(choose, kAXPressAction as CFString) == .success,
                        "Could not grant access to the drop destination with the folder chooser")
        }
        let button = try wait("The modern promise did not show the source's native conflict question") {
            findButton(choice, in: source)
        }
        let atQuestion = try FileManager.default.contentsOfDirectory(atPath: destination.path)
            .filter { $0 != ".DS_Store" }.sorted()
        let numbered = destination.appendingPathComponent(numberedName)
        if atQuestion.contains(numberedName) {
            let placeholder = try Data(contentsOf: numbered)
            trace("\(mode) Finder reserved the assigned name with \(placeholder.count) bytes")
            try require(placeholder != promised, "The promised bytes appeared before the question was answered")
        }
        try require(atQuestion.allSatisfy { $0 == requestedName || $0 == numberedName || (batch && $0 == "Other.txt") }
                    && Data(contentsOf: existing) == original,
                    "The original fixture changed before the modern question was answered")
        try capture(output, "\(mode)-question")
        try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
                    "Could not invoke the modern conflict action")
        answered = true
        _ = try wait("The modern promise did not complete") {
            guard let log = try? String(contentsOf: sourceTrace, encoding: .utf8),
                  log.contains("modern destination: \(numberedName)") else { return nil as Bool? }
            if batch {
                guard let answer = log.range(of: "modern batch choice: \(choice)") else { return nil }
                let later = log[answer.upperBound...]
                if keepsBoth {
                    return later.components(separatedBy: "modern completion: wrote assigned name").count == 3 ? true : nil
                }
                return later.contains("modern batch canceled: \(numberedName)")
                    && later.contains("modern batch canceled: Other.txt") ? true : nil
            }
            guard log.contains("modern completion: \(keepsBoth ? "wrote assigned name" : "canceled assigned name")"),
                  !replaces || log.contains("Replace, fixture written: yes") else { return nil }
            return true
        }
        // Finder settles its file promise asynchronously after the completion handler returns.
        // Observe the destination for a Finder sheet or separate error window before checking bytes.
        let until = Date().addingTimeInterval(2)
        repeat {
            let sheets = (attribute(finderWindow, "AXChildren") as? [AXUIElement] ?? [])
                .filter { attribute($0, "AXRole") as? String == "AXSheet" }
            let alerts = windows(finder).filter {
                let subrole = attribute($0, "AXSubrole") as? String
                return subrole == "AXDialog" || subrole == "AXSystemDialog"
            }
            if !sheets.isEmpty || !alerts.isEmpty {
                try capture(output, "\(mode)-finder-alert")
                key(53)
                throw Failure("Finder showed an alert after the modern promise completed")
            }
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        } while Date() < until

        let after = try FileManager.default.contentsOfDirectory(atPath: destination.path)
            .filter { $0 != ".DS_Store" }.sorted()
        var expected = [requestedName]
        if keepsBoth { expected += batch ? [numberedName, "Other.txt"] : [numberedName] }
        try require(after == expected.sorted(), "Finder left unexpected destination names: \(after)")
        try require(try Data(contentsOf: existing) == (replaces ? promised : original),
                    "The original fixture did not match the modern conflict choice")
        if keepsBoth {
            try require(try Data(contentsOf: numbered) == promised, "The assigned name did not contain the promised bytes")
            if batch {
                let other = destination.appendingPathComponent("Other.txt")
                try require(try Data(contentsOf: other) == promised, "The second promise did not deliver the fixture")
            }
        }
        try capture(output, "\(mode)-after-release")
        trace("\(mode) passed: \(choice), correct destination bytes, and no Finder alert")
    }

    private static func findButton(_ title: String, in application: AXUIElement) -> AXUIElement? {
        var nodes = windows(application)
        for index in 0..<384 {
            guard index < nodes.count else { break }
            let node = nodes[index]
            if attribute(node, "AXRole") as? String == "AXButton",
               attribute(node, "AXTitle") as? String == title {
                return node
            }
            let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
            nodes += children.prefix(max(0, 384 - nodes.count))
        }
        return nil
    }

    @MainActor private static func verifyFinderURLConflict(
        _ output: URL, mode: String, finder: AXUIElement, destination: URL, existing: URL, companion: URL
    ) throws {
        func button(_ titles: Set<String>) -> AXUIElement? {
            var nodes = windows(finder)
            for index in 0..<384 {
                guard index < nodes.count else { break }
                let node = nodes[index]
                if attribute(node, "AXRole") as? String == "AXButton",
                   let title = attribute(node, "AXTitle") as? String, titles.contains(title) {
                    return node
                }
                let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
                nodes += children.prefix(max(0, 384 - nodes.count))
            }
            return nil
        }

        let canceled = mode == "url-lazy-cancel"
        let keepBoth = mode == "url-lazy-keep"
        let titles: Set<String> = canceled ? ["Stop", "Cancel"] : [keepBoth ? "Keep Both" : "Replace"]
        let action = try wait("Finder did not offer \(titles.sorted()) for \(mode)") { button(titles) }
        try require(try Data(contentsOf: existing) == original,
                    "Finder changed the destination before confirming the replacement")
        try capture(output, "\(mode)-question")
        try require(AXUIElementPerformAction(action, kAXPressAction as CFString) == .success,
                    "Finder did not accept the selected conflict action")
        _ = try wait("The \(mode) conflict dialog did not close") { button(titles) == nil ? true : nil }
        _ = try wait("The \(mode) destination bytes did not match the choice") {
            guard let names = try? FileManager.default.contentsOfDirectory(atPath: destination.path)
                .filter({ $0 != ".DS_Store" }) else { return nil as Bool? }
            let retained = (try? Data(contentsOf: existing)) == (canceled || keepBoth ? original : promised)
            guard retained, names.count == (keepBoth ? 2 : 1) else { return nil }
            if keepBoth {
                guard let other = names.first(where: { $0 != requestedName }),
                      (try? Data(contentsOf: destination.appendingPathComponent(other))) == promised else { return nil }
            }
            return true
        }
        try require(try Data(contentsOf: companion) == promised, "Finder removed or changed the source copy")
        try capture(output, "\(mode)-after-release")
        trace("\(mode) passed: native Finder question, correct destination bytes, and source copy preserved")
    }

    @MainActor private static func runApp(_ output: URL, receiver: URL) throws {
        let directory = receiver.deletingLastPathComponent()
        let deliveries = directory.appendingPathComponent("received-urls.json")
        let launch = Process()
        launch.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        launch.arguments = [receiver.path]
        try launch.run()
        launch.waitUntilExit()
        try require(launch.terminationStatus == 0, "Launch Services did not start the URL receiver")
        let editor = try wait("The file URL receiver did not register a process") {
            NSRunningApplication.runningApplications(withBundleIdentifier: "com.stokaro.arcforge.probe.url-receiver").first
        }
        defer { editor.terminate() }
        let editorAX = AXUIElementCreateApplication(editor.processIdentifier)
        let editorWindow = try wait("The file URL receiver did not open") { windows(editorAX).first }
        _ = NSRunningApplication(processIdentifier: editor.processIdentifier)?.activate()
        _ = try wait("The URL receiver did not reach the foreground") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == editor.processIdentifier ? true : nil
        }
        let screen = CGDisplayBounds(CGMainDisplayID())
        try place(editorWindow, CGRect(x: screen.minX + screen.width * 0.53, y: screen.minY + 45,
                                       width: screen.width * 0.46, height: 190))

        let textEditBundle = URL(fileURLWithPath: "/System/Applications/TextEdit.app", isDirectory: true)
        let textEdit = Process()
        textEdit.executableURL = textEditBundle.appendingPathComponent("Contents/MacOS/TextEdit")
        textEdit.arguments = ["-NSShowAppCentricOpenPanelInsteadOfUntitledFile", "NO"]
        try textEdit.run()
        defer { if textEdit.isRunning { textEdit.terminate() } }
        let textEditAX = AXUIElementCreateApplication(textEdit.processIdentifier)
        AXUIElementSetMessagingTimeout(textEditAX, 0.7)

        func drops() -> [[String: Any]] {
            (try? Data(contentsOf: deliveries))
                .flatMap { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] }?["drops"]
                as? [[String: Any]] ?? []
        }

        func reveal(_ file: URL) throws {
            let reveal = Process()
            reveal.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            reveal.arguments = ["-R", file.path]
            try reveal.run()
            reveal.waitUntilExit()
            try require(reveal.terminationStatus == 0, "Finder could not reveal \(file.lastPathComponent)")
        }

        func finderWindow() throws -> (NSRunningApplication, AXUIElement) {
            try reveal(textEditBundle)
            let finder = try wait("Finder did not register a process") {
                NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
            }
            let finderAX = AXUIElementCreateApplication(finder.processIdentifier)
            AXUIElementSetMessagingTimeout(finderAX, 0.7)
            let window = try wait("Finder did not show Applications") {
                windows(finderAX).first { attribute($0, "AXTitle") as? String == "Applications" }
            }
            _ = finder.activate()
            _ = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            _ = try wait("Finder did not activate") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier ? true : nil
            }
            let top = screen.minY + 435
            try place(window, CGRect(x: screen.minX + 8, y: top,
                                     width: screen.width - 16, height: screen.maxY - 80 - top))
            return (finder, window)
        }

        func openedInTextEdit(_ file: URL) -> Bool {
            windows(textEditAX).contains { window in
                guard let value = attribute(window, "AXDocument") as? String,
                      let document = URL(string: value), document.isFileURL else { return false }
                return document.resolvingSymlinksInPath() == file.resolvingSymlinksInPath()
            }
        }

        func holdDrag(from start: CGPoint, to end: CGPoint, tracking heldAt: inout CGPoint?) throws {
            try post(.mouseMoved, start)
            try post(.leftMouseDown, start)
            heldAt = start
            let first = CGPoint(x: start.x + 12, y: start.y)
            try post(.leftMouseDragged, first)
            for step in 1...16 {
                let fraction = CGFloat(step) / 16
                let point = CGPoint(x: first.x + (end.x - first.x) * fraction,
                                    y: first.y + (end.y - first.y) * fraction)
                try post(.leftMouseDragged, point)
                heldAt = point
            }
        }

        func finderControl(onDock: Bool) throws {
            let control = onDock ? "dock-control" : "finder-control"
            let sourceFolder = output.appendingPathComponent(control, isDirectory: true)
            try FileManager.default.createDirectory(at: sourceFolder, withIntermediateDirectories: false)
            // Finder exposes the window's title button in the same AX tree.
            // Give the file a different basename so it cannot match that button.
            let from = sourceFolder.appendingPathComponent("Source note for \(control).txt")
            try promised.write(to: from, options: .withoutOverwriting)
            let (finder, window) = try finderWindow()
            key(45, flags: .maskCommand) // Open a second Finder window.
            try reveal(from)
            let finderAX = AXUIElementCreateApplication(finder.processIdentifier)
            let sourceWindow = try wait("Finder did not show the control file's folder") {
                windows(finderAX).first { attribute($0, "AXTitle") as? String == sourceFolder.lastPathComponent }
            }
            defer {
                if let close = attribute(sourceWindow, "AXCloseButton") {
                    _ = AXUIElementPerformAction(close as! AXUIElement, kAXPressAction as CFString)
                }
            }
            try place(sourceWindow, CGRect(x: screen.minX + 8, y: screen.minY + 40, width: 580, height: 390))
            let end: CGPoint
            if onDock {
                let tile = try settledDockItem("TextEdit")
                end = CGPoint(x: tile.midX, y: tile.midY)
            } else {
                try reveal(textEditBundle)
                end = try wait("TextEdit's Finder icon was not exposed") {
                    finderIcon(in: window, for: textEditBundle).flatMap { hit($0, owner: finder.processIdentifier) ? $0 : nil }
                }
            }
            _ = AXUIElementPerformAction(sourceWindow, kAXRaiseAction as CFString)
            let start = try wait("The on-disk control icon was not exposed") {
                finderIcon(in: sourceWindow, for: from).flatMap { hit($0, owner: finder.processIdentifier) ? $0 : nil }
            }
            trace("\(control) drag starts at \(start) and releases at \(end)")
            var heldAt: CGPoint?
            defer { if let heldAt { key(53); try? post(.leftMouseUp, heldAt) } }
            try holdDrag(from: start, to: end, tracking: &heldAt)
            RunLoop.main.run(until: Date().addingTimeInterval(onDock ? 0.4 : 0.5))
            if !onDock { try capture(output, "\(control)-held") }
            try post(.leftMouseUp, end)
            heldAt = nil
            _ = try wait("The on-disk control did not open in TextEdit") {
                openedInTextEdit(from) ? true : nil
            }
            trace("\(control) result: TextEdit opened the exact on-disk file")
            try capture(output, "\(control)-after-release")
        }

        var failures = [String]()
        for onDock in [false, true] {
            let control = onDock ? "dock-control" : "finder-control"
            do { try finderControl(onDock: onDock) }
            catch {
                trace("\(control) result: \(error)")
                if onDock { failures.append("\(control): \(error)") }
                try? capture(output, "\(control)-failed")
            }
        }
        for mode in ["hybrid-window", "hybrid-lazy-window", "modern-lazy-dock", "hybrid-lazy-dock",
                     "url-icon", "modern-lazy-icon", "hybrid-lazy-icon"] {
            do {
                if mode.hasSuffix("-window") {
                    _ = editor.activate()
                    _ = AXUIElementPerformAction(editorWindow, kAXRaiseAction as CFString)
                }
                let source = Process()
                source.executableURL = Bundle.main.executableURL
                let companion = output.appendingPathComponent("Companion URL-\(mode).txt")
                let lazy = mode.contains("-lazy")
                if !lazy {
                    try promised.write(to: companion, options: .withoutOverwriting)
                }
                let traceFile = output.appendingPathComponent("\(mode)-source.log")
                try Data().write(to: traceFile, options: .withoutOverwriting)
                let sourceLog = try FileHandle(forWritingTo: traceFile)
                defer { try? sourceLog.close() }
                source.arguments = ["--source", mode, output.appendingPathComponent("Unused destination").path, companion.path]
                source.standardOutput = sourceLog
                source.standardError = sourceLog
                try source.run()
                var heldAt: CGPoint?
                defer {
                    if let heldAt { key(53); try? post(.leftMouseUp, heldAt) }
                    if source.isRunning { source.terminate(); source.waitUntilExit() }
                }
                let sourceAX = AXUIElementCreateApplication(source.processIdentifier)
                let sourceWindow = try wait("The \(mode) promise source did not open") {
                    windows(sourceAX).first { attribute($0, "AXTitle") as? String == "Promise source" }
                }
                try place(sourceWindow, CGRect(x: screen.minX + 30, y: screen.minY + 45,
                                               width: screen.width * 0.36, height: 250))
                let finderTarget = mode.hasSuffix("-icon") ? try finderWindow() : nil
                _ = NSRunningApplication(processIdentifier: source.processIdentifier)?.activate()
                if let frame = bounds(sourceWindow) {
                    let caption = CGPoint(x: frame.midX, y: frame.minY + 13)
                    try require(hit(caption, owner: source.processIdentifier), "The source title bar was not exposed")
                    try post(.leftMouseDown, caption)
                    try post(.leftMouseUp, caption)
                }
                do {
                    let (start, end) = try wait("The \(mode) endpoints were not exposed") { () -> (CGPoint, CGPoint)? in
                        guard let frame = bounds(sourceWindow),
                              NSWorkspace.shared.frontmostApplication?.processIdentifier == source.processIdentifier else { return nil }
                        let start = CGPoint(x: frame.midX, y: frame.midY)
                        guard hit(start, owner: source.processIdentifier) else { return nil }
                        let end: CGPoint
                        let owner: pid_t
                        if let (finder, window) = finderTarget {
                            guard let icon = finderIcon(in: window, for: textEditBundle) else { return nil }
                            end = icon
                            owner = finder.processIdentifier
                        } else if mode.hasSuffix("-dock") {
                            guard let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first,
                                  let tile = dockItem("TextEdit"), tile.width >= 24 else { return nil }
                            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
                            guard dockItem("TextEdit") == tile else { return nil }
                            end = CGPoint(x: tile.midX, y: tile.midY)
                            owner = dock.processIdentifier
                        } else {
                            guard let window = bounds(editorWindow) else { return nil }
                            end = CGPoint(x: window.midX, y: window.midY)
                            owner = editor.processIdentifier
                        }
                        return hit(end, owner: owner) ? (start, end) : nil
                    }

                    let before = drops().count
                    let dockCase = mode.hasSuffix("-dock")
                    try holdDrag(from: start, to: end, tracking: &heldAt)
                    RunLoop.main.run(until: Date().addingTimeInterval(dockCase ? 0.4 : 0.5))
                    if !dockCase { try capture(output, "\(mode)-held") }
                    try require(drops().count == before, "The receiver opened the \(mode) URL before release")
                    if lazy {
                        trace("\(mode) fixture exists while held: \(FileManager.default.fileExists(atPath: companion.path))")
                    }
                    try post(.leftMouseUp, end)
                    heldAt = nil
                    if dockCase || finderTarget != nil {
                        let found = try? wait("TextEdit did not open the \(mode) file") {
                            openedInTextEdit(companion) ? true : nil
                        }
                        trace("\(mode) result: \(found == true ? "TextEdit opened the exact companion file" : "no matching TextEdit file opened")")
                        try capture(output, "\(mode)-after-release")
                        if mode == "url-icon" || mode == "modern-lazy-dock" {
                            try require(found == true, "The \(mode) TextEdit control failed")
                        }
                        if found == true && lazy {
                            let bytes = try Data(contentsOf: companion)
                            try require(bytes == promised, "The \(mode) companion file did not contain the fixture bytes")
                        }
                        continue
                    }

                    let delivery: [String: Any]?
                    do {
                        delivery = try wait("The \(mode) receiver did not open a file") {
                            drops().dropFirst(before).first
                        }
                    } catch {
                        if mode.hasPrefix("url-") { throw error }
                        trace("\(mode) result: no file opened")
                        try capture(output, "\(mode)-after-release")
                        continue
                    }
                    let files = delivery?["files"] as? [[String: String]] ?? []
                    try require(delivery?["via"] as? String == "window" && files.count == 1
                                && files[0]["text"] == String(decoding: promised, as: UTF8.self)
                                && URL(fileURLWithPath: files[0]["path"] ?? "").resolvingSymlinksInPath() == companion.resolvingSymlinksInPath(),
                                "The \(mode) receiver did not read the exact companion file")
                    trace("\(mode) result: receiver opened the exact companion file")
                    try capture(output, "\(mode)-after-release")
                } catch {
                    trace("\(mode) foreground: \(NSWorkspace.shared.frontmostApplication?.localizedName ?? "unknown")")
                    trace("\(mode) source bounds: \(String(describing: bounds(sourceWindow)))")
                    trace("\(mode) receiver bounds: \(String(describing: bounds(editorWindow)))")
                    try? capture(output, "\(mode)-failed")
                    throw error
                }
            } catch {
                failures.append("\(mode): \(error)")
            }
        }
        try require(failures.isEmpty, failures.joined(separator: "\n"))
    }

}
