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

func finderIcon(in window: AXUIElement, for file: URL) -> CGPoint? {
    let names = [file.lastPathComponent, file.deletingPathExtension().lastPathComponent]
    let fileURL = file.resolvingSymlinksInPath()
    guard let windowFrame = bounds(window) else { return nil }
    var nodes = attribute(window, "AXChildren") as? [AXUIElement] ?? []
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let node = nodes[index]
        let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
        let url = (attribute(node, "AXURL") as? URL)?.resolvingSymlinksInPath()
        let labeled = labels.contains { label in names.contains { label == $0 || label.hasPrefix($0 + ", ") } }
        if (url == fileURL || labeled), let frame = bounds(node),
           frame.width < windowFrame.width / 2, frame.height < windowFrame.height / 2 {
            let point = CGPoint(x: frame.midX, y: frame.minY + frame.height / 3)
            if windowFrame.contains(point) { return point }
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
        try require(args.count == 7 || (args.count == 8 && args[7] == "--finder-app-icon"),
                    "Pass ArcForge, a ZIP fixture, its original Notes.txt text, the TextEdit replay helper, the file URL receiver app, and an output directory, optionally with --finder-app-icon")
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
        func sourcePoint() throws -> CGPoint {
            _ = arcforge.activate()
            _ = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            if NSWorkspace.shared.frontmostApplication?.processIdentifier != application.processIdentifier {
                let focusPoint = try wait("The ArcForge title bar was not available to activate the window") { () -> CGPoint? in
                    guard let frame = bounds(window) else { return nil }
                    let point = CGPoint(x: frame.minX + 180, y: frame.minY + 24)
                    return hit(point, owner: application.processIdentifier) ? point : nil
                }
                try post(.leftMouseDown, focusPoint)
                try post(.leftMouseUp, focusPoint)
            }
            return try wait("The active ArcForge window did not expose the Notes.txt drag grip") { () -> CGPoint? in
                guard NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                      let sourceFrame = bounds(window),
                      let row = namedRow(window, "Notes.txt"), let frame = bounds(row)
                else { return nil }
                // This root-level row's file icon is the fixed grip before
                // its name. The surrounding row also starts marquee selection.
                let point = CGPoint(x: frame.minX + 30, y: frame.midY)
                return sourceFrame.contains(point) && hit(point, owner: application.processIdentifier) ? point : nil
            }
        }
        let row = try sourcePoint()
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
        func holdDrag(from point: CGPoint, to goal: CGPoint, wait hold: TimeInterval) throws {
            try post(.mouseMoved, point)
            try post(.leftMouseDown, point)
            heldAt = point
            let start = CGPoint(x: point.x + 12, y: point.y)
            try post(.leftMouseDragged, start)
            for step in 1...18 {
                let fraction = CGFloat(step) / 18
                let location = CGPoint(x: start.x + (goal.x - start.x) * fraction,
                                       y: start.y + (goal.y - start.y) * fraction)
                try post(.leftMouseDragged, location)
                heldAt = location
            }
            RunLoop.main.run(until: Date().addingTimeInterval(hold))
        }
        func drag(to goal: CGPoint, cancel: Bool, frame: String?, hold: TimeInterval = 1.2) throws -> [URL] {
            let row = try sourcePoint()
            try require(selected(namedRow(window, "Notes.txt")) && !selected(namedRow(window, "Other.txt")),
                        "The source drag must start with only Notes.txt selected")
            try holdDrag(from: row, to: goal, wait: hold)
            let held = copyFolders()
            if let frame { try capture(output, frame) }
            if cancel {
                key(53) // Escape cancels the held drag.
                try post(.leftMouseUp, row)
            } else {
                try post(.leftMouseUp, goal)
            }
            heldAt = nil
            return held
        }

        // The Dock reads the file URL while the pointer rests on an icon,
        // so the held drag may write a copy. Escape removes it, records
        // nothing and opens nothing.
        let heldBeforeEscape = try drag(to: dock, cancel: true, frame: "01-held-over-dock-before-escape")
        print("Copies written while held over the Dock: \(heldBeforeEscape.count)")
        RunLoop.main.run(until: Date().addingTimeInterval(1.5))
        try require(copyFolders().isEmpty, "A copy stayed after the canceled drag")
        try require(recordedCopies().isEmpty, "The canceled drag recorded a copy")
        try require(!notesOpenInTextEdit(), "TextEdit opened Notes.txt after a canceled drag")
        print("Escape over the Dock left no copy, and TextEdit opened nothing.")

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
        _ = try sourcePoint()
        _ = try wait("The receiver window was not under the drop point") {
            hit(dropPoint, owner: receiver.processIdentifier) ? true : nil
        }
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
        let busy = "“Notes.txt” is still open in another app."
        func quitWithWriter() throws {
            _ = arcforge.activate()
            _ = try wait("ArcForge has no Quit menu item") { choose(app) { $0.hasPrefix("Quit ") } ? true : nil }
            _ = try wait("N09 did not explain how to leave the editor copy for recovery") {
                asked(busy) && asked("private temporary folder") && asked("restart") ? true : nil
            }
        }
        if args.last == "--finder-app-icon" {
            // Hold the real handoff without an advisory lock, as an editor can.
            let writer = try FileHandle(forWritingTo: copy)
            try quitWithWriter()
            try answer(busy, "Cancel", frame: "n09-busy-cancel")
            try require(application.isRunning && entry(archive, "Notes.txt") == original,
                        "Cancel ended the app or wrote the archive")
            try require(try String(contentsOf: copy, encoding: .utf8) == original + suffix,
                        "Cancel lost the first edit")
            try quitWithWriter()
            try writer.close()
            try answer(busy, "Try Again")
        } else {
            _ = try wait("ArcForge has no Quit menu item") { choose(app) { $0.hasPrefix("Quit ") } ? true : nil }
        }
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

        func checkFinderIcon() throws {
            let directory = receiverBundle.deletingLastPathComponent()
            func directoryContents() throws -> Set<String> {
                try Set(FileManager.default.contentsOfDirectory(atPath: directory.path)).subtracting([".DS_Store"])
            }
            let sourceBytes = try Data(contentsOf: archive)
            let controlFile = directory.appendingPathComponent("Finder Control.txt")
            let controlText = "Plain text from Finder.\n"
            try controlText.write(to: controlFile, atomically: true, encoding: .utf8)
            let existingFiles = try directoryContents()
            try require(NSWorkspace.shared.open(directory), "Finder could not open the probe applications folder")
            let finder = try wait("Finder did not open") {
                NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
            }
            let finderAX = AXUIElementCreateApplication(finder.processIdentifier)
            AXUIElementSetMessagingTimeout(finderAX, 0.7)
            let finderWindow = try wait("Finder did not show the probe applications folder") {
                windows(finderAX).first { attribute($0, "AXTitle") as? String == directory.lastPathComponent }
            }
            _ = finder.activate()
            _ = try wait("Finder did not activate") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier ? true : nil
            }
            key(18, flags: .maskCommand) // Icon view makes the app itself the target.
            try place(finderWindow, CGRect(x: screen.minX + 100, y: screen.minY + 490,
                                            width: min(680, screen.width - 110), height: min(440, screen.height - 510)))
            func visibleIcon(_ file: URL) throws -> CGPoint {
                try wait("Finder did not expose a visible icon for \(file.lastPathComponent)") { () -> CGPoint? in
                    guard let point = finderIcon(in: finderWindow, for: file),
                          hit(point, owner: finder.processIdentifier)
                    else { return nil }
                    return point
                }
            }
            let beforeControl = deliveries().count
            let controlSource = try visibleIcon(controlFile)
            let controlTarget = try visibleIcon(receiverBundle)
            print("Dragging the on-disk control from \(controlSource) onto the app icon at \(controlTarget)")
            try holdDrag(from: controlSource, to: controlTarget, wait: 0.5)
            try capture(output, "08a-finder-control-held")
            try post(.leftMouseUp, controlTarget)
            heldAt = nil
            let control = try wait("Finder did not open the on-disk control at the app icon") { () -> [[String: String]]? in
                deliveries().dropFirst(beforeControl).first { $0["via"] as? String == "open" }?["files"]
                    as? [[String: String]]
            }
            try require(control.count == 1 && control[0]["text"] == controlText
                && URL(fileURLWithPath: control[0]["path"] ?? "").resolvingSymlinksInPath() == controlFile.resolvingSymlinksInPath(),
                        "The app did not read the exact on-disk control file")
            print("The same Finder app icon opened the on-disk control.")

            let existingRecords = Set(recordedCopies())
            let existingDeliveries = deliveries().count
            // Opening the control raises the receiver's own window. Put its
            // covering window behind Finder again before raising ArcForge.
            _ = finder.activate()
            _ = AXUIElementPerformAction(finderWindow, kAXRaiseAction as CFString)
            _ = try wait("Finder did not regain focus after the control drop") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier ? true : nil
            }
            let source = try sourcePoint()
            if !selected(namedRow(window, "Notes.txt")) {
                try post(.leftMouseDown, source)
                try post(.leftMouseUp, source)
            }
            let target: CGPoint
            do {
                target = try visibleIcon(receiverBundle)
            } catch {
                try? capture(output, "08b-finder-target-unavailable")
                throw error
            }
            print("Dragging the archive entry onto the app icon at \(target)")
            _ = try drag(to: target, cancel: false, frame: "08-held-over-finder-app-icon", hold: 0.5)
            let delivery: [String: Any]
            do {
                delivery = try wait("The receiver app did not open a file from its icon in Finder") {
                    deliveries().dropFirst(existingDeliveries).first { $0["via"] as? String == "open" }
                }
            } catch {
                if let files = try? directoryContents() {
                    let added = files.subtracting(existingFiles).sorted()
                    print("Files left next to the app after the archive drop: \(added)")
                }
                try? capture(output, "09-finder-app-icon-after-refusal")
                throw error
            }
            let files = delivery["files"] as? [[String: String]] ?? []
            try require(deliveries().count == existingDeliveries + 1 && files.count == 1,
                        "The app did not open exactly one file: \(delivery)")
            let opened = URL(fileURLWithPath: files[0]["path"] ?? "").resolvingSymlinksInPath()
            try require(files[0]["text"] == original + suffix + second,
                        "The app did not read the edited archive entry's exact bytes")
            _ = try wait("The file opened through Finder was not recorded as a dragged copy") { () -> Bool? in
                let newRecords = Set(recordedCopies()).subtracting(existingRecords)
                guard newRecords.count == 1, let record = newRecords.first,
                      let data = try? Data(contentsOf: record),
                      let info = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      info["dragged_out_at"] is NSNumber else { return nil }
                let directory = record.deletingLastPathComponent().resolvingSymlinksInPath()
                let file = opened.path
                return file.hasPrefix(directory.path + "/") ? true : nil
            }
            try require(try directoryContents() == existingFiles,
                        "Finder left an extracted file next to the app")
            try require(try Data(contentsOf: archive) == sourceBytes, "The Finder icon drop changed the archive")
            try capture(output, "09-finder-app-icon-after-drop")
            print("Dropping on an application icon in Finder opened exactly one recorded recovery copy.")
        }

        // Finder can accept the promise as a file in the containing folder
        // instead of opening the app. Keep that failure, but still exercise
        // recovery of the independent TextEdit handoff.
        var finderError: Error?
        if args.last == "--finder-app-icon" {
            do {
                try checkFinderIcon()
            } catch {
                finderError = error
                print("Finder icon check failed: \(error)")
            }
        }

        let third = "In progress.\n"
        let last = "Saved after Quit Anyway.\n"
        var finalWriter: FileHandle?
        if args.last == "--finder-app-icon" {
            try append(third, to: copy)
            try answer(question, "Not Now")
            let writer = try FileHandle(forWritingTo: copy)
            try writer.seekToEnd()
            finalWriter = writer
            try quitWithWriter()
            try answer(busy, "Quit Anyway", frame: "n09-quit-anyway")
        } else {
            _ = try wait("ArcForge has no Quit menu item") { choose(app) { $0.hasPrefix("Quit ") } ? true : nil }
        }
        _ = try wait("ArcForge did not quit") { application.isRunning ? nil : true }
        try require(application.terminationStatus == 0, "ArcForge exited with \(application.terminationStatus)")
        try require(FileManager.default.fileExists(atPath: copy.path), "Quitting removed the copy TextEdit opened")
        try require(FileManager.default.fileExists(atPath: windowCopy.path),
                    "Quitting removed the copy the app's window was given")
        print("Quitting kept the copies that were given to the apps.")
        if let writer = finalWriter {
            let saved = original + suffix + second
            let recovered = saved + third + last
            for pass in 1...2 {
                let next = Process()
                next.executableURL = application.executableURL
                next.arguments = application.arguments
                next.environment = application.environment
                try next.run()
                defer { if next.isRunning { next.terminate() } }
                let owner = AXUIElementCreateApplication(next.processIdentifier)
                _ = try wait("G14 did not offer the changed Notes.txt after Quit Anyway") {
                    windows(owner).contains {
                        let text = texts($0).joined(separator: "\n")
                        return text.contains("Do you want to recover") && text.contains("from a previous session")
                            && text.contains("Notes.txt") && text.contains(archive.lastPathComponent)
                    } ? true : nil
                }
                try capture(output, pass == 1 ? "g14-after-quit-anyway" : "g14-after-cancel")
                if pass == 1 {
                    // The editor finishes after recovery has discovered its file.
                    try writer.write(contentsOf: Data(last.utf8))
                    try writer.close()
                }
                try require(press(owner, "Cancel"), "G14 could not be canceled")
                _ = try wait("Cancel left the recovery alert open") {
                    windows(owner).contains { texts($0).joined().contains("Do you want to recover") } ? nil : true
                }
                try require(entry(archive, "Notes.txt") == saved && entry(archive, "Other.txt") == "outside the selection\n",
                            "Quit Anyway or recovery changed the archive")
                _ = try wait("No Quit after canceling recovery") { choose(owner) { $0.hasPrefix("Quit ") } ? true : nil }
                _ = try wait("The recovery process did not quit cleanly") { next.isRunning ? nil : true }
                try require(next.terminationStatus == 0, "Relaunch exited unsuccessfully")
                try require(try String(contentsOf: copy, encoding: .utf8) == recovered,
                            "Cancel lost the last write after Quit Anyway")
            }
            print("N09 and G14 preserved the last editor write and left both ZIP entries intact.")
        }
        if let finderError { throw finderError }
    }
}
