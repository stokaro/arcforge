// Drag an archive file from ArcForge onto an app's window and onto
// TextEdit's Dock icon, edit the copy the Dock opened in TextEdit, and
// update the archive from the question ArcForge asks (#540).
import AppKit
import ApplicationServices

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

func namedRow(_ window: AXUIElement, _ name: String) -> AXUIElement? {
    var nodes = [window]
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let node = nodes[index]
        if attribute(node, "AXRole") as? String == "AXRow" {
            let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
            if labels.contains(where: { $0 == name || $0.hasPrefix(name + ", ") }) { return node }
        }
        let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
        nodes += children.prefix(max(0, 768 - nodes.count))
    }
    return nil
}

func selected(_ node: AXUIElement?) -> Bool {
    guard let node else { return false }
    return (attribute(node, "AXSelected") as? NSNumber)?.boolValue ?? false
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

func runTool(_ executable: String, _ arguments: [String]) throws -> (Int32, Data) {
    let command = Process()
    let pipe = Pipe()
    command.executableURL = URL(fileURLWithPath: executable)
    command.arguments = arguments
    command.standardOutput = pipe
    try command.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    command.waitUntilExit()
    return (command.terminationStatus, data)
}

func entry(_ archive: URL, _ name: String) -> String? {
    guard let (status, data) = try? runTool("/usr/bin/unzip", ["-p", archive.path, name]), status == 0 else {
        return nil
    }
    return String(data: data, encoding: .utf8)
}

/// The copies ArcForge recorded in its recovery root.
func recordedCopies() -> [URL] {
    let root = FileManager.default.temporaryDirectory
        .appendingPathComponent("arcforge-\(getuid())", isDirectory: true)
    guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { return [] }
    return walk.compactMap { $0 as? URL }.filter { $0.lastPathComponent == "copy.json" }
}

/// Every copy-N folder in the recovery root. ArcForge reserves folder
/// numbers without touching the disk and writes a copy's payload before its
/// record, so a folder is the first trace of a write.
func copyFolders() -> [URL] {
    let root = FileManager.default.temporaryDirectory
        .appendingPathComponent("arcforge-\(getuid())", isDirectory: true)
    guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isDirectoryKey])
    else { return [] }
    return walk.compactMap { $0 as? URL }.filter {
        $0.lastPathComponent.hasPrefix("copy-")
            && (try? $0.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
    }
}

/// The Notes.txt payloads in copy folders, with or without a record yet.
func copiedNotes() -> [URL] {
    copyFolders().compactMap { folder in
        guard let walk = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: nil) else { return nil }
        return walk.compactMap { $0 as? URL }.first { $0.lastPathComponent == "Notes.txt" }
    }
}

/// Press a button of an ArcForge alert by its title.
/// Choose a menu item of `app` through Accessibility: a keystroke goes to
/// the frontmost app, which a background tool cannot choose.
func choose(_ app: AXUIElement, _ matches: (String) -> Bool) -> Bool {
    guard let bar = attribute(app, "AXMenuBar") else { return false }
    // SAFETY of the cast: AXMenuBar is an AXUIElement.
    var nodes = [bar as! AXUIElement]
    var index = 0
    while index < nodes.count && index < 2000 {
        let node = nodes[index]
        index += 1
        if attribute(node, "AXRole") as? String == "AXMenuItem",
           let title = attribute(node, "AXTitle") as? String, matches(title) {
            return AXUIElementPerformAction(node, "AXPress" as CFString) == .success
        }
        nodes += attribute(node, "AXChildren") as? [AXUIElement] ?? []
    }
    return false
}

func press(_ app: AXUIElement, _ title: String) -> Bool {
    for window in windows(app) {
        var nodes = [window]
        var index = 0
        while index < nodes.count && index < 400 {
            let node = nodes[index]
            index += 1
            if attribute(node, "AXRole") as? String == "AXButton", attribute(node, "AXTitle") as? String == title {
                return AXUIElementPerformAction(node, "AXPress" as CFString) == .success
            }
            nodes += attribute(node, "AXChildren") as? [AXUIElement] ?? []
        }
    }
    return false
}

func append(_ text: String, to file: URL) throws {
    let handle = try FileHandle(forWritingTo: file)
    defer { try? handle.close() }
    try handle.seekToEnd()
    try handle.write(contentsOf: Data(text.utf8))
}

func texts(_ node: AXUIElement, limit: Int = 400) -> [String] {
    var nodes = [node]
    var found: [String] = []
    var index = 0
    while index < nodes.count && index < limit {
        let current = nodes[index]
        index += 1
        for name in ["AXValue", "AXTitle", "AXDescription"] {
            if let text = attribute(current, name) as? String, !text.isEmpty { found.append(text) }
        }
        nodes += attribute(current, "AXChildren") as? [AXUIElement] ?? []
    }
    return found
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

@main struct AppDropReplay {
    @MainActor static func main() {
        do { try run() }
        catch {
            fputs("ArcForge app drop replay: \(error)\n", stderr)
            exit(1)
        }
    }

    @MainActor private static func run() throws {
        let env = ProcessInfo.processInfo.environment
        try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted",
                    "Use the isolated hosted desktop")
        try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                    "Hosted accessibility, input, or capture is unavailable")
        let args = CommandLine.arguments
        try require(args.count == 7,
                    "Pass ArcForge, a ZIP fixture, its original Notes.txt text, the TextEdit replay helper, the file URL receiver app, and an output directory")
        let archive = URL(fileURLWithPath: args[2])
        let original = args[3]
        let replayHelper = args[4]
        let receiverBundle = URL(fileURLWithPath: args[5], isDirectory: true)
        let output = URL(fileURLWithPath: args[6], isDirectory: true)
        let suffix = "Edited after the drop.\n"
        try require(entry(archive, "Notes.txt") == original, "The fixture does not hold the expected text")
        try require(copyFolders().isEmpty, "The recovery root already holds copies")

        // A running TextEdit has a Dock icon. Start it with an untitled
        // document instead of its open panel.
        let textEdit = Process()
        textEdit.executableURL = URL(fileURLWithPath: "/System/Applications/TextEdit.app/Contents/MacOS/TextEdit")
        textEdit.arguments = ["-NSShowAppCentricOpenPanelInsteadOfUntitledFile", "NO"]
        try textEdit.run()
        defer { if textEdit.isRunning { textEdit.terminate() } }
        _ = try settledDockItem("TextEdit")

        let settings = output.appendingPathComponent("settings", isDirectory: true)
        try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
        let preferences: [String: Any] = [
            "appearance": "light", "favorites_visible": false, "inspector_visible": false,
        ]
        try JSONSerialization.data(withJSONObject: preferences).write(to: settings.appendingPathComponent("settings.json"))
        let application = Process()
        application.executableURL = URL(fileURLWithPath: args[1])
        application.arguments = ["--", archive.path]
        application.environment = env.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
        try application.run()
        var heldAt: CGPoint?
        defer {
            if let heldAt { try? post(.leftMouseUp, heldAt) }
            if application.isRunning { application.terminate(); application.waitUntilExit() }
        }
        let app = AXUIElementCreateApplication(application.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.7)
        let arcforge = try wait("ArcForge did not register") {
            NSRunningApplication(processIdentifier: application.processIdentifier)
        }
        _ = arcforge.activate()
        let window = try wait("ArcForge did not open the ZIP") {
            windows(app).first { (attribute($0, "AXTitle") as? String)?.contains(archive.lastPathComponent) == true }
        }
        let screen = CGDisplayBounds(CGMainDisplayID())
        try place(window, CGRect(x: screen.minX + 6, y: screen.minY + 36, width: 900, height: 440))
        let sourceFrame = try wait("The ArcForge frame was unavailable") { bounds(window) }
        let row = try wait("The Notes.txt row was unavailable") { () -> CGPoint? in
            guard let row = namedRow(window, "Notes.txt"), let frame = bounds(row) else { return nil }
            let point = CGPoint(x: frame.minX + min(75, frame.width / 4), y: frame.midY)
            return sourceFrame.contains(point) && hit(point, owner: application.processIdentifier) ? point : nil
        }
        try post(.leftMouseDown, row)
        try post(.leftMouseUp, row)
        _ = try wait("The Notes.txt row was not selected") { selected(namedRow(window, "Notes.txt")) ? true : nil }

        // ArcForge's own tile has appeared since TextEdit started.
        let icon = try settledDockItem("TextEdit")
        print("TextEdit's Dock icon is at \(icon)")
        let dock = CGPoint(x: icon.midX, y: icon.midY)
        let editor = AXUIElementCreateApplication(textEdit.processIdentifier)
        AXUIElementSetMessagingTimeout(editor, 0.7)
        func notesOpenInTextEdit() -> Bool {
            windows(editor).contains { (attribute($0, "AXTitle") as? String)?.contains("Notes") == true }
        }
        // Holds the Notes.txt row over `goal`, then either cancels with
        // Escape or releases there. Returns the copies that existed while
        // the button was still down.
        // Held over a Dock icon for long, the Dock shows the app's windows,
        // and a release on the icon then opens nothing; `hold` keeps a
        // drop on an icon short, and its frame is captured after.
        func drag(to goal: CGPoint, cancel: Bool, frame: String?, hold: TimeInterval = 1.2,
                  from origin: CGPoint? = nil, verifyTarget: (() throws -> Void)? = nil) throws -> [URL] {
            let origin = origin ?? row
            try post(.mouseMoved, origin)
            try post(.leftMouseDown, origin)
            heldAt = origin
            let start = CGPoint(x: origin.x + 12, y: origin.y)
            try post(.leftMouseDragged, start)
            for step in 1...18 {
                let fraction = CGFloat(step) / 18
                let location = CGPoint(x: start.x + (goal.x - start.x) * fraction,
                                       y: start.y + (goal.y - start.y) * fraction)
                try post(.leftMouseDragged, location)
                heldAt = location
            }
            RunLoop.main.run(until: Date().addingTimeInterval(hold))
            if env["ARCFORGE_DIAG_FINDER_APP"] == "1", let frame {
                let types = NSPasteboard(name: .drag).types?.map(\.rawValue) ?? []
                print("Pasteboard types at \(frame): \(types)")
            }
            let held = copyFolders()
            if let frame { try capture(output, frame) }
            do { try verifyTarget?() }
            catch {
                key(53)
                try post(.leftMouseUp, origin)
                heldAt = nil
                throw error
            }
            if cancel {
                key(53) // Escape cancels the held drag.
                try post(.leftMouseUp, origin)
            } else {
                try post(.leftMouseUp, goal)
            }
            heldAt = nil
            return held
        }

        // The Dock reads the file URL while the pointer rests on an icon,
        // so the held drag may write a copy. Escape removes it, records
        // nothing and opens nothing.
        if env["ARCFORGE_DIAG_FINDER_APP"] != "1" {
            let heldBeforeEscape = try drag(to: dock, cancel: true, frame: "01-held-over-dock-before-escape")
            print("Copies written while held over the Dock: \(heldBeforeEscape.count)")
            RunLoop.main.run(until: Date().addingTimeInterval(1.5))
            try require(copyFolders().isEmpty, "A copy stayed after the canceled drag")
            try require(recordedCopies().isEmpty, "The canceled drag recorded a copy")
            try require(!notesOpenInTextEdit(), "TextEdit opened Notes.txt after a canceled drag")
            print("Escape over the Dock left no copy, and TextEdit opened nothing.")
        }

        // DIAGNOSIS ONLY (probe branch): drop on TextEdit's icon in a Finder
        // window and report what TextEdit opened and what ArcForge wrote.
        if env["ARCFORGE_DIAG_FINDER_APP"] == "1" {
            func everything(_ node: AXUIElement, depth: Int = 0) -> [AXUIElement] {
                guard depth < 12 else { return [] }
                let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
                return children + children.flatMap { everything($0, depth: depth + 1) }
            }
            func report(_ label: String) {
                print("== \(label)")
                for window in windows(editor) {
                    print("TextEdit window \"\(attribute(window, "AXTitle") as? String ?? "?")\": \(attribute(window, "AXDocument") as? String ?? "no document")")
                }
                print("Copy folders: \(copyFolders().map(\.path))")
                print("Recorded copies: \(recordedCopies().map(\.path))")
                let temporary = URL(fileURLWithPath: NSTemporaryDirectory())
                if let walk = FileManager.default.enumerator(at: temporary, includingPropertiesForKeys: nil) {
                    for case let file as URL in walk where file.lastPathComponent.hasPrefix("Notes") {
                        print("Notes file under the temporary folder: \(file.path)")
                    }
                }
                for window in windows(app) { print("ArcForge window: \(texts(window, limit: 40).joined(separator: " | "))") }
            }
            let (opened, _) = try runTool("/usr/bin/open", ["-R", "/System/Applications/TextEdit.app"])
            try require(opened == 0, "open did not reveal TextEdit in Finder")
            let finderApp = try wait("Finder is not running") {
                NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
            }
            let finder = AXUIElementCreateApplication(finderApp.processIdentifier)
            AXUIElementSetMessagingTimeout(finder, 0.7)
            let finderWindow = try wait("Finder did not show Applications") {
                windows(finder).first { (attribute($0, "AXTitle") as? String) == "Applications" }
            }
            // Keep the entire window above the Dock. Finder otherwise moves
            // the window upward when it comes forward during the drag.
            let finderTop = screen.minY + 435
            try place(finderWindow, CGRect(x: screen.minX + 8, y: finderTop,
                                          width: screen.width - 16, height: screen.maxY - 80 - finderTop))
            _ = finderApp.activate()
            _ = AXUIElementPerformAction(finderWindow, kAXRaiseAction as CFString)
            _ = try wait("Finder did not activate after revealing TextEdit") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == finderApp.processIdentifier ? true : nil
            }
            func textEditItem() -> AXUIElement? {
                everything(finderWindow).first { node in
                    let names = ["AXTitle", "AXValue", "AXDescription", "AXFilename"].compactMap { attribute(node, $0) as? String }
                    guard names.contains(where: { $0 == "TextEdit" || $0 == "TextEdit.app" }),
                          let frame = bounds(node) else { return false }
                    return frame.width >= 16 && frame.height >= 16
                }
            }
            // Finder can insert a promised file into Applications and scroll
            // away from the icon. Reacquire the icon for each gesture.
            func revealTarget() throws -> CGPoint {
                let (revealedApp, _) = try runTool("/usr/bin/open", ["-R", "/System/Applications/TextEdit.app"])
                try require(revealedApp == 0, "Finder did not reveal TextEdit")
                RunLoop.main.run(until: Date().addingTimeInterval(0.7))
                return try wait("TextEdit's Finder icon was not visible") { () -> CGPoint? in
                    guard let item = textEditItem(), let frame = bounds(item) else { return nil }
                    let point = CGPoint(x: frame.midX, y: frame.midY)
                    return hit(point, owner: finderApp.processIdentifier) ? point : nil
                }
            }
            func verifyTarget(_ point: CGPoint) throws {
                let frame = textEditItem().flatMap(bounds)
                try require(frame?.contains(point) == true && hit(point, owner: finderApp.processIdentifier),
                            "TextEdit's Finder icon is at \(String(describing: frame)); release point is \(point)")
            }
            let target = try revealTarget()
            try capture(output, "diag-01-finder-ready")
            _ = arcforge.activate()
            let held = try drag(to: target, cancel: false,
                                frame: "diag-02-held-over-finder-icon", verifyTarget: { try verifyTarget(target) })
            print("Copies written while held over the Finder icon: \(held.count)")
            RunLoop.main.run(until: Date().addingTimeInterval(2))
            report("2 s after the release")
            RunLoop.main.run(until: Date().addingTimeInterval(6))
            report("8 s after the release")
            try capture(output, "diag-03-after-finder-icon-drop")

            // Use the same target and pointer gesture with a real Finder item.
            // A successful control separates a rejected archive drag from
            // a failure to hit the app icon in the hosted desktop.
            let controlDirectory = output.appendingPathComponent("Finder Control", isDirectory: true)
            try FileManager.default.createDirectory(at: controlDirectory, withIntermediateDirectories: false)
            let control = controlDirectory.appendingPathComponent("Control.txt")
            try Data(original.utf8).write(to: control)
            _ = finderApp.activate()
            key(45, flags: .maskCommand) // Open a second Finder window.
            let (revealed, _) = try runTool("/usr/bin/open", ["-R", control.path])
            try require(revealed == 0, "Finder did not reveal the on-disk control")
            let controlWindow = try wait("Finder has no window with the control file") {
                windows(finder).first { attribute($0, "AXTitle") as? String == "Finder Control" }
            }
            try place(controlWindow, CGRect(x: screen.minX + 8, y: screen.minY + 40, width: 580, height: 390))
            let controlPoint = try wait("The control file is not visible in Finder") { () -> CGPoint? in
                for node in everything(controlWindow) {
                    let names = ["AXTitle", "AXValue", "AXDescription", "AXFilename"]
                        .compactMap { attribute(node, $0) as? String }
                    guard names.contains("Control.txt") || names.contains("Control"),
                          let frame = bounds(node), frame.width >= 16, frame.height >= 16 else { continue }
                    let point = CGPoint(x: frame.midX, y: frame.minY + min(24, frame.height / 3))
                    if hit(point, owner: finderApp.processIdentifier) { return point }
                }
                return nil
            }
            let controlTarget = try revealTarget()
            _ = AXUIElementPerformAction(controlWindow, kAXRaiseAction as CFString)
            _ = try drag(to: controlTarget, cancel: false, frame: "diag-04-held-finder-file", from: controlPoint,
                         verifyTarget: { try verifyTarget(controlTarget) })
            let openedControl = try wait("TextEdit did not open the on-disk control file from Finder") {
                windows(editor).first { (attribute($0, "AXTitle") as? String)?.contains("Control") == true }
            }
            try require((attribute(openedControl, "AXDocument") as? String)?.hasSuffix("/Control.txt") == true,
                        "TextEdit opened another document instead of the Finder control")
            print("Finder opened the on-disk control in TextEdit at the same drop point.")
            try capture(output, "diag-05-after-finder-control")

            func replayFileSource(_ mode: String) throws -> Bool {
                let file = controlDirectory.appendingPathComponent("AppKit-\(mode).txt")
                try Data(original.utf8).write(to: file)
                let source = Process()
                source.executableURL = receiverBundle.appendingPathComponent("Contents/MacOS/url-receiver")
                source.arguments = [file.path, mode]
                try source.run()
                defer {
                    if source.isRunning { source.terminate() }
                    source.waitUntilExit()
                }
                let sourceApp = try wait("The AppKit drag source did not register") {
                    NSRunningApplication(processIdentifier: source.processIdentifier)
                }
                let accessibility = AXUIElementCreateApplication(source.processIdentifier)
                AXUIElementSetMessagingTimeout(accessibility, 0.7)
                let window = try wait("The AppKit drag source did not open a window") {
                    windows(accessibility).first { attribute($0, "AXTitle") as? String == "File drag control" }
                }
                try place(window, CGRect(x: screen.minX + 8, y: screen.minY + 40, width: 400, height: 220))
                let target = try revealTarget()
                _ = sourceApp.activate()
                _ = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
                let sourcePoint = try wait("The \(mode) drag source did not become visible") { () -> CGPoint? in
                    guard let frame = bounds(window) else { return nil }
                    let point = CGPoint(x: frame.midX, y: frame.midY)
                    return hit(point, owner: source.processIdentifier) ? point : nil
                }
                _ = try drag(to: target, cancel: false, frame: "diag-held-\(mode)", from: sourcePoint,
                             verifyTarget: { try verifyTarget(target) })
                let opened = try? wait("TextEdit did not open the \(mode) control file") {
                    windows(editor).first {
                        (attribute($0, "AXDocument") as? String)?.hasSuffix("/" + file.lastPathComponent) == true
                    }
                }
                print("Finder opened the AppKit \(mode) drag: \(opened != nil)")
                try capture(output, "diag-after-\(mode)")
                return opened != nil
            }
            for mode in ["lazy", "lazy-with-promise", "url-before-promise", "one-item-url-first", "one-item-promise-first"] {
                _ = try replayFileSource(mode)
            }
            try require(try replayFileSource("legacy"), "Finder did not open the legacy AppKit file control")
            return
        }

        // An app's window reads the file URL when the button is released
        // over it. TextEdit's text view refuses every drag ArcForge starts
        // on the hosted runners, even one with only a plain file URL
        // (TextEdit logs CoreDrag error -1850), so a minimal AppKit window
        // that reads dropped file URLs as most apps do takes the drop.
        // Launch Services starts it, and it records what it gets beside its
        // bundle.
        let received = receiverBundle.deletingLastPathComponent().appendingPathComponent("received-urls.json")
        let receiverID = "com.stokaro.arcforge.probe.url-receiver"
        let (launched, _) = try runTool("/usr/bin/open", [receiverBundle.path])
        try require(launched == 0, "Launch Services did not start the file URL receiver")
        let receiver = try wait("The file URL receiver did not start") {
            NSRunningApplication.runningApplications(withBundleIdentifier: receiverID).first
        }
        defer { receiver.terminate() }
        let receiverApp = AXUIElementCreateApplication(receiver.processIdentifier)
        let receiverWindow = try wait("The file URL receiver has no window") {
            windows(receiverApp).first { attribute($0, "AXTitle") as? String == "File URL Receiver" }
        }
        try place(receiverWindow, CGRect(x: screen.minX + 120, y: screen.minY + 500, width: 520, height: 190))
        // TextEdit's untitled window goes beside it, out of the way.
        if let untitled = windows(editor).first {
            try place(untitled, CGRect(x: screen.minX + 660, y: screen.minY + 500, width: 340, height: 190))
        }
        let receiverFrame = try wait("The receiver window frame was unavailable") { bounds(receiverWindow) }
        let dropPoint = CGPoint(x: receiverFrame.midX, y: receiverFrame.midY + 10)
        _ = try wait("The receiver window was not under the drop point") {
            hit(dropPoint, owner: receiver.processIdentifier) ? true : nil
        }
        _ = arcforge.activate()
        let heldOverWindow = try drag(to: dropPoint, cancel: false, frame: "02-held-over-app-window")
        print("Copies written while held over the app's window: \(heldOverWindow.count)")
        let windowCopy = try wait("The app's window did not read a recorded recovery-folder copy") { () -> URL? in
            let files = copiedNotes()
            return files.count == 1 && copyFolders().count == 1 && recordedCopies().count == 1 ? files[0] : nil
        }
        // What the app recorded: how each delivery came, and its files.
        func deliveries() -> [[String: Any]] {
            (try? Data(contentsOf: received))
                .flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["drops"]
                as? [[String: Any]] ?? []
        }
        let receipt = try wait("The app's window recorded no drop") { () -> [String: Any]? in
            deliveries().first { $0["via"] as? String == "window" }
        }
        try capture(output, "03-app-window-after-drop")
        let files = receipt["files"] as? [[String: String]] ?? []
        try require(deliveries().count == 1 && files.count == 1,
                    "The app's window did not get exactly one file URL: \(deliveries())")
        try require(URL(fileURLWithPath: files[0]["path"] ?? "").standardizedFileURL.resolvingSymlinksInPath()
                        == windowCopy.standardizedFileURL.resolvingSymlinksInPath(),
                    "The app's window got another path than the recorded copy: \(receipt)")
        try require(files[0]["text"] == original, "The copy did not hold the entry's bytes when the app read it")
        let record = try JSONSerialization.jsonObject(with: Data(contentsOf: recordedCopies()[0])) as? [String: Any]
        try require(record?["dragged_out_at"] is NSNumber, "The copy is not recorded as dragged out")
        print("Releasing over an app's window gave it the recorded copy \(windowCopy.path)")

        // Released on TextEdit's Dock icon, the drop opens a recorded copy
        // of its own in TextEdit, which an editor then changes. The Dock
        // also asks for the file promise in the temporary folder, which
        // ArcForge refuses, so TextEdit opens only that copy. The icon
        // moved when the receiver's joined the Dock.
        let textEditIcon = try settledDockItem("TextEdit")
        _ = arcforge.activate()
        _ = try drag(to: CGPoint(x: textEditIcon.midX, y: textEditIcon.midY), cancel: false, frame: nil, hold: 0.4)
        _ = try wait("TextEdit did not open Notes.txt from its Dock icon") { notesOpenInTextEdit() ? true : nil }
        try capture(output, "04-textedit-after-dock-drop")
        let copy = try wait("The Dock's drop did not leave a second recorded copy") { () -> URL? in
            let files = copiedNotes().filter { $0.standardizedFileURL != windowCopy.standardizedFileURL }
            return files.count == 1 && copyFolders().count == 2 && recordedCopies().count == 2 ? files[0] : nil
        }
        try require((try? String(contentsOf: copy, encoding: .utf8)) == original,
                    "The copy TextEdit opened does not hold the entry's bytes")
        let promised = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("Notes.txt")
        try require(!FileManager.default.fileExists(atPath: promised.path),
                    "The Dock was given the promised file in the temporary folder as well")
        func notesWindows() -> [AXUIElement] {
            windows(editor).filter { (attribute($0, "AXTitle") as? String)?.contains("Notes") == true }
        }
        if (try? wait("") { notesWindows().count == 1 ? true : nil }) == nil {
            // Name every window and every Notes file outside ArcForge's
            // copies, so a failed run shows what the Dock opened.
            for window in windows(editor) {
                let title = attribute(window, "AXTitle") as? String ?? "?"
                let document = attribute(window, "AXDocument") as? String ?? "no document"
                print("TextEdit window \"\(title)\": \(document)")
            }
            let temporary = URL(fileURLWithPath: NSTemporaryDirectory())
            if let walk = FileManager.default.enumerator(at: temporary, includingPropertiesForKeys: nil) {
                for case let file as URL in walk
                where file.lastPathComponent.hasPrefix("Notes") && !file.path.contains("/arcforge-") {
                    print("Notes file in the temporary folder: \(file.path)")
                }
            }
        }
        try require(notesWindows().count == 1, "TextEdit shows \(notesWindows().count) Notes documents, not one")
        try require(deliveries().count == 1, "The receiver got files meant for TextEdit: \(deliveries())")
        print("Releasing over TextEdit's Dock icon opened the recorded copy \(copy.path) and nothing else")

        let (status, report) = try runTool(replayHelper, [copy.path, suffix, String(application.processIdentifier)])
        try require(status == 0, "The TextEdit replay failed")
        print(String(data: report, encoding: .utf8) ?? "")

        let question = "Do you want to update “Notes.txt” in “\(archive.lastPathComponent)”?"
        func asked(_ text: String) -> Bool { windows(app).contains { texts($0).contains { $0.contains(text) } } }
        func answer(_ text: String, _ button: String, frame: String? = nil) throws {
            _ = arcforge.activate()
            do {
                _ = try wait("ArcForge did not ask “\(text)”") { asked(text) ? true : nil }
            } catch {
                // Show what was there instead.
                try? capture(output, "missing-question")
                print("ArcForge running: \(application.isRunning); its windows:")
                for window in windows(app) {
                    print("- \(attribute(window, "AXTitle") as? String ?? "untitled"): \(texts(window))")
                }
                throw error
            }
            if let frame { try capture(output, frame) }
            _ = try wait("ArcForge's question has no \(button) button") { press(app, button) ? true : nil }
            _ = try wait("The question “\(text)” did not close") { asked(text) ? nil : true }
        }

        // A change answered with Not Now is asked about again when quitting:
        // Update in Archive stops quitting and stages it.
        try answer(question, "Not Now", frame: "05-update-question")
        _ = try wait("ArcForge has no Quit menu item") { choose(app) { $0.hasPrefix("Quit ") } ? true : nil }
        let keepChanges = "Do you want to keep the changes made to “Notes.txt”?"
        try answer(keepChanges, "Update in Archive", frame: "06-quit-question")
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        try require(application.isRunning, "Update in Archive did not stop quitting")
        try require(entry(archive, "Notes.txt") == original, "The archive changed before Save")
        print("Update in Archive when quitting kept ArcForge open and staged the edit.")

        // A newer change answered with Not Now is asked about again before
        // the archive closes, and Update in Archive keeps it open.
        let second = "Second edit.\n"
        try append(second, to: copy)
        try answer(question, "Not Now")
        _ = try wait("ArcForge has no Close Archive menu item") { choose(app) { $0 == "Close Archive" } ? true : nil }
        let beforeClosing = "Do you want to update “Notes.txt” in “\(archive.lastPathComponent)” before closing it?"
        try answer(beforeClosing, "Update in Archive", frame: "07-before-closing-question")
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        try require(windows(app).contains {
            (attribute($0, "AXTitle") as? String)?.contains(archive.lastPathComponent) == true
        }, "The archive closed after Update in Archive")
        _ = try wait("ArcForge has no Save menu item") { choose(app) { $0 == "Save" } ? true : nil }
        _ = try wait("The archive did not receive the edits") {
            entry(archive, "Notes.txt") == original + suffix + second ? true : nil
        }
        try require(entry(archive, "Other.txt") == "outside the selection\n", "Save changed another entry")
        print("Update in Archive before closing staged the newer edit, and Save wrote it.")

        _ = try wait("ArcForge has no Quit menu item") { choose(app) { $0.hasPrefix("Quit ") } ? true : nil }
        _ = try wait("ArcForge did not quit") { application.isRunning ? nil : true }
        try require(application.terminationStatus == 0, "ArcForge exited with \(application.terminationStatus)")
        try require(FileManager.default.fileExists(atPath: copy.path), "Quitting removed the copy TextEdit opened")
        try require(FileManager.default.fileExists(atPath: windowCopy.path),
                    "Quitting removed the copy the app's window was given")
        print("Quitting kept the copies that were given to the apps.")
    }
}
