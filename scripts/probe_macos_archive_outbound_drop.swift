import AppKit
import ApplicationServices

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func wait<T>(_ message: String, timeout: TimeInterval = 16, _ poll: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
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

/// Copies ArcForge recorded for an app. A file URL that Finder read while
/// the button was held is removed again when Finder takes the promise.
private func recordedCopies() -> [String] {
    let root = FileManager.default.temporaryDirectory
        .appendingPathComponent("arcforge-\(getuid())", isDirectory: true)
    guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil) else { return [] }
    return walk.compactMap { $0 as? URL }.filter { $0.lastPathComponent == "copy.json" }.map(\.path)
}

private func deliveredNames(in directory: URL) throws -> [String] {
    try FileManager.default.contentsOfDirectory(atPath: directory.path)
        .filter { $0 != ".DS_Store" }
        .sorted()
}

private func verifyPromisedFiles(in target: URL) throws {
    let folder = target.appendingPathComponent("Bundle Notes", isDirectory: true)
    let empty = folder.appendingPathComponent("Empty", isDirectory: true)
    let guide = target.appendingPathComponent("Guide.txt")
    let notes = folder.appendingPathComponent("Note.txt")
    do {
        _ = try wait("Finder did not receive the exact selected file and complete folder") {
            // A promised folder becomes visible as the writer creates it. The
            // file inside it can arrive before the following empty directory.
            guard (try? deliveredNames(in: target)) == ["Bundle Notes", "Guide.txt"],
                  (try? deliveredNames(in: folder)) == ["Empty", "Note.txt"],
                  (try? deliveredNames(in: empty)) == [],
                  (try? Data(contentsOf: guide)) == Data("guide bytes\n".utf8),
                  (try? Data(contentsOf: notes)) == Data("notes bytes\n".utf8)
            else { return nil as Bool? }
            return true
        }
    } catch {
        func listing(_ directory: URL) -> String {
            (try? deliveredNames(in: directory)).map { String(reflecting: $0) } ?? "unavailable"
        }
        throw Failure("\(error). Destination: \(listing(target)); Bundle Notes: \(listing(folder)); Empty: \(listing(empty))")
    }
}

@main struct FinderDropReplay {
    @MainActor static func main() {
        do { try run() }
        catch {
            fputs("ArcForge Finder replay: \(error)\n", stderr)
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
        let keepBothOnly = args.last == "--sandbox-keep-both"
        let stopDuringWrite = args.last == "--stop-during-write"
        try require(args.count == (keepBothOnly || stopDuringWrite ? 5 : 4),
                    "Pass ArcForge, a ZIP fixture, an output directory and optionally --sandbox-keep-both or --stop-during-write")
        let archive = URL(fileURLWithPath: args[2])
        let source = try Data(contentsOf: archive)
        let output = URL(fileURLWithPath: args[3], isDirectory: true)
        let target = output.appendingPathComponent(
            keepBothOnly ? "Keep Both Destination" : stopDuringWrite ? "Stop Destination" : "Drop Destination",
            isDirectory: true
        )
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: false)
        try require(NSWorkspace.shared.open(target), "Finder could not open the fixture folder")
        let finder = try wait("Finder did not register a process") {
            NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
        }
        let finderAX = AXUIElementCreateApplication(finder.processIdentifier)
        let finderWindow = try wait("Finder did not show the destination folder") {
            windows(finderAX).first { attribute($0, "AXTitle") as? String == target.lastPathComponent }
        }
        _ = finder.activate()
        _ = try wait("Finder did not activate") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier ? true : nil
        }
        key(19, flags: .maskCommand) // List view keeps both delivered names readable.
        let screen = CGDisplayBounds(CGMainDisplayID())
        try place(finderWindow, CGRect(x: screen.minX + screen.width * 0.35,
                                      y: screen.minY + screen.height * 0.56,
                                      width: screen.width * 0.64, height: screen.height * 0.39))
        let executable = URL(fileURLWithPath: args[1])
        let bundled = executable.pathExtension == "app"
        let process = Process()
        let application: NSRunningApplication
        if bundled {
            let bundle = Bundle(url: executable)
            guard let identifier = bundle?.bundleIdentifier else {
                throw Failure("Could not read the packaged application identifier")
            }
            // Launch Services passes an open-document event and the sandbox
            // grant for the archive. A path argument grants neither.
            process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            process.arguments = ["-n", "-a", executable.path, archive.path]
            let previous = Set(NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
                .map(\.processIdentifier))
            try process.run()
            process.waitUntilExit()
            try require(process.terminationStatus == 0, "Launch Services did not open the archive")
            application = try wait("The packaged ArcForge did not start", timeout: 60) {
                NSRunningApplication.runningApplications(withBundleIdentifier: identifier).first {
                    !previous.contains($0.processIdentifier)
                        && $0.bundleURL?.resolvingSymlinksInPath() == executable.resolvingSymlinksInPath()
                }
            }
        } else {
            let settings = output.appendingPathComponent("settings", isDirectory: true)
            try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
            let preferences: [String: Any] = [
                "appearance": "light", "favorites_visible": false, "inspector_visible": false,
            ]
            try JSONSerialization.data(withJSONObject: preferences).write(to: settings.appendingPathComponent("settings.json"))
            process.executableURL = executable
            process.arguments = ["--", archive.path]
            process.environment = env.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
            try process.run()
            do {
                application = try wait("ArcForge did not start") {
                    NSRunningApplication(processIdentifier: process.processIdentifier)
                }
            } catch {
                if process.isRunning { process.terminate(); process.waitUntilExit() }
                throw error
            }
        }
        var heldAt: CGPoint?
        defer {
            if let heldAt {
                key(53)
                try? post(.leftMouseUp, heldAt)
            }
            if bundled {
                application.terminate()
            } else if process.isRunning {
                process.terminate()
                process.waitUntilExit()
            }
        }
        let app = AXUIElementCreateApplication(application.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 0.7)
        _ = application.activate()
        let window = try wait("ArcForge did not open the original ZIP", timeout: bundled ? 60 : 16) {
            windows(app).first { (attribute($0, "AXTitle") as? String)?.contains(archive.lastPathComponent) == true }
        }
        try place(window, CGRect(x: screen.minX + 6, y: screen.minY + 36, width: 900, height: 440))
        key(19, flags: .maskCommand)
        let (sourceFrame, targetFrame) = try wait("The two workspace frames were unavailable") {
            guard let source = bounds(window), let target = bounds(finderWindow) else {
                return nil as (CGRect, CGRect)?
            }
            return (source, target)
        }
        let goal = CGPoint(x: targetFrame.minX + targetFrame.width * 0.72,
                           y: targetFrame.minY + targetFrame.height * 0.70)
        try require(screen.contains(goal) && !sourceFrame.contains(goal),
                    "The Finder destination was not visible outside the ArcForge window: \(sourceFrame), \(targetFrame)")
        try require(hit(goal, owner: finder.processIdentifier), "The drop point was not in Finder")
        func point(_ name: String) throws -> CGPoint {
            try wait("The ArcForge row \(name) was unavailable") {
                guard let row = namedRow(window, name), let frame = bounds(row) else { return nil as CGPoint? }
                let point = CGPoint(x: frame.minX + min(75, frame.width / 4), y: frame.midY)
                return sourceFrame.contains(point) && hit(point, owner: application.processIdentifier) ? point : nil
            }
        }
        let existingGuide = target.appendingPathComponent("Guide.txt")
        let originalGuide = Data("original destination bytes\n".utf8)
        let guide = try point("Guide.txt")
        if stopDuringWrite {
            try stopWhileWriting(window: window, application: application, finder: finder,
                                 from: try point("Large Payload"), small: guide, goal: goal,
                                 heldAt: &heldAt,
                                 target: target, archive: archive, source: source, output: output) {
                if bundled {
                    try resolveFolderGrant("Allow", requirePanel: true, frame: "00-sandbox-allow-folder",
                                           existing: false)
                }
            }
            return
        }
        func drag(cancel: Bool, captureHeld: Bool = false,
                  selection: [String] = ["Guide.txt", "Bundle Notes"], existing: [String] = []) throws {
            let title = CGPoint(x: sourceFrame.minX + 275, y: sourceFrame.minY + 18)
            if NSWorkspace.shared.frontmostApplication?.processIdentifier != application.processIdentifier {
                try require(hit(title, owner: application.processIdentifier), "The title bar was not available to activate ArcForge")
                try post(.leftMouseDown, title)
                try post(.leftMouseUp, title)
            }
            _ = try wait("ArcForge did not regain focus before the drag") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier ? true : nil
            }
            try require(["Guide.txt", "Bundle Notes", "Unused.txt"].allSatisfy {
                selected(namedRow(window, $0)) == selection.contains($0)
            }, "The requested archive rows were not selected before the gesture")
            print("Starting \(cancel ? "canceled" : "accepted") drag at \(guide) toward \(goal)")
            try require(hit(guide, owner: application.processIdentifier), "The next drag does not start on the ArcForge row")
            try post(.mouseMoved, guide)
            try post(.leftMouseDown, guide)
            heldAt = guide
            let start = CGPoint(x: guide.x + 12, y: guide.y)
            try post(.leftMouseDragged, start)
            for step in 1...14 {
                let fraction = CGFloat(step) / 14
                let location = CGPoint(x: start.x + (goal.x - start.x) * fraction,
                                       y: start.y + (goal.y - start.y) * fraction)
                try post(.leftMouseDragged, location)
                heldAt = location
            }
            if captureHeld { try capture(output, "01-arcforge-drag-over-finder") }
            let before = try deliveredNames(in: target)
            try require(before == existing, "The destination changed before the button was released")
            print("Recorded copies while held over Finder: \(recordedCopies().count)")
            if cancel {
                key(53)
                try post(.leftMouseUp, guide)
            } else {
                try post(.leftMouseUp, goal)
            }
            heldAt = nil
        }
        if !bundled {
            let notes = try point("Bundle Notes")
            try post(.leftMouseDown, guide)
            try post(.leftMouseUp, guide)
            try post(.leftMouseDown, notes, flags: .maskCommand)
            try post(.leftMouseUp, notes, flags: .maskCommand)
            _ = try wait("The application did not retain both selected archive rows") {
                selected(namedRow(window, "Guide.txt")) && selected(namedRow(window, "Bundle Notes")) ? true : nil
            }
            func verifyDelivery() throws {
                try verifyPromisedFiles(in: target)
                let unchanged = try Data(contentsOf: archive)
                try require(unchanged == source, "The original archive changed")
                do {
                    _ = try wait("Finder took the file URL instead of the promise") {
                        recordedCopies().isEmpty ? true : nil
                    }
                } catch {
                    throw Failure("\(error): \(recordedCopies())")
                }
            }
            try drag(cancel: false, captureHeld: true)
            try verifyDelivery()
            _ = finder.activate()
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            try capture(output, "02-finder-received-archive-selection")
            print("Finder received the exact two selected archive items. The ZIP is unchanged.")
            let evidence = output.appendingPathComponent("Delivered Files", isDirectory: true)
            try FileManager.default.createDirectory(at: evidence, withIntermediateDirectories: false)
            for name in try deliveredNames(in: target) {
                try FileManager.default.moveItem(at: target.appendingPathComponent(name),
                                                 to: evidence.appendingPathComponent(name))
            }
            try drag(cancel: true)
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            let afterCancel = try deliveredNames(in: target)
            try require(afterCancel.isEmpty, "Cancel wrote files")
            _ = try wait("A canceled drag left a recovery-folder copy") { recordedCopies().isEmpty ? true : nil }
            print("Canceled the next drag without writing a destination")
            try drag(cancel: false)
            try verifyDelivery()
            print("A third gesture succeeded after the canceled drag")

            // Files only: each item also offers apps a file URL, which Finder
            // can read while the pointer crosses it. Finder still takes the
            // promises, gets each file once, and the copies such reads wrote
            // are removed.
            for name in try deliveredNames(in: target) {
                try FileManager.default.removeItem(at: target.appendingPathComponent(name))
            }
            let title = CGPoint(x: sourceFrame.minX + 275, y: sourceFrame.minY + 18)
            try post(.leftMouseDown, title)
            try post(.leftMouseUp, title)
            _ = try wait("ArcForge did not regain focus before the files-only drag") {
                NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier ? true : nil
            }
            let unused = try point("Unused.txt")
            try post(.leftMouseDown, guide)
            try post(.leftMouseUp, guide)
            try post(.leftMouseDown, unused, flags: .maskCommand)
            try post(.leftMouseUp, unused, flags: .maskCommand)
            _ = try wait("The application did not select the two files") {
                selected(namedRow(window, "Guide.txt")) && selected(namedRow(window, "Unused.txt"))
                    && !selected(namedRow(window, "Bundle Notes")) ? true : nil
            }
            try post(.mouseMoved, guide)
            try post(.leftMouseDown, guide)
            heldAt = guide
            let start = CGPoint(x: guide.x + 12, y: guide.y)
            try post(.leftMouseDragged, start)
            for step in 1...14 {
                let fraction = CGFloat(step) / 14
                try post(.leftMouseDragged, CGPoint(x: start.x + (goal.x - start.x) * fraction,
                                                    y: start.y + (goal.y - start.y) * fraction))
            }
            heldAt = goal
            RunLoop.main.run(until: Date().addingTimeInterval(0.5))
            try capture(output, "03-arcforge-files-over-finder")
            print("Recorded copies while files were held over Finder: \(recordedCopies().count)")
            try post(.leftMouseUp, goal)
            heldAt = nil
            let unusedFile = target.appendingPathComponent("Unused.txt")
            do {
                _ = try wait("Finder did not receive exactly the two files") {
                    (try? deliveredNames(in: target)) == ["Guide.txt", "Unused.txt"]
                        && (try? Data(contentsOf: target.appendingPathComponent("Guide.txt"))) == Data("guide bytes\n".utf8)
                        && (try? Data(contentsOf: unusedFile)) == Data("outside the selection\n".utf8) ? true : nil
                }
            } catch {
                throw Failure("\(error). Destination: \((try? deliveredNames(in: target)) ?? [])")
            }
            _ = try wait("A copy written for the file URL stayed after Finder took the promises") {
                recordedCopies().isEmpty ? true : nil
            }
            RunLoop.main.run(until: Date().addingTimeInterval(1))
            try require(try deliveredNames(in: target) == ["Guide.txt", "Unused.txt"], "Finder received a file twice")
            try require(try Data(contentsOf: archive) == source, "The original archive changed")
            _ = finder.activate()
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            try capture(output, "04-finder-received-files-only")
            print("Finder received the two selected files once each, and no copy stayed.")

        }

        try originalGuide.write(to: existingGuide)
        let unusedFile = target.appendingPathComponent("Unused.txt")
        if !bundled { try FileManager.default.removeItem(at: unusedFile) }
        _ = application.activate()
        _ = try wait("ArcForge did not regain focus before the conflict replay") {
            hit(guide, owner: application.processIdentifier) ? true : nil
        }
        try post(.leftMouseDown, guide)
        try post(.leftMouseUp, guide)
        func conflictNode(_ matches: (AXUIElement) -> Bool) -> AXUIElement? {
            var nodes = windows(app)
            for index in 0..<384 {
                guard index < nodes.count else { break }
                let node = nodes[index]
                if matches(node) { return node }
                let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
                nodes += children.prefix(max(0, 384 - nodes.count))
            }
            return nil
        }

        func conflictButton(_ title: String) -> AXUIElement? {
            conflictNode {
                attribute($0, "AXRole") as? String == "AXButton"
                    && attribute($0, "AXTitle") as? String == title
            }
        }

        func conflictNames(_ names: [String], question: (String) -> String) -> String? {
            names.first { name in
                conflictNode { node in
                    ["AXTitle", "AXValue"].contains { attribute(node, $0) as? String == question(name) }
                } != nil
            }
        }

        func answerConflict(_ answer: String, frame: String) throws {
            let button = try wait("ArcForge did not offer \(answer) for the Finder drop") {
                guard conflictButton("Keep Both") != nil, conflictButton("Cancel") != nil else { return nil as AXUIElement? }
                return conflictButton(answer)
            }
            try require(try deliveredNames(in: target) == ["Guide.txt"],
                        "The Finder destination changed while the question was open")
            try require(try Data(contentsOf: existingGuide) == originalGuide, "The existing file changed before confirmation")
            try capture(output, frame)
            try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
                        "ArcForge did not accept \(answer) for the Finder drop")
            _ = try wait("ArcForge did not dismiss the Finder drop question") {
                conflictButton("Keep Both") == nil ? true : nil
            }
        }

        func confirmReplacement(_ action: String, frame: String) throws {
            let button = try wait("ArcForge did not offer to replace the exact Finder file") {
                guard conflictButton("Replace") != nil, conflictButton("Cancel") != nil else {
                    return nil as AXUIElement?
                }
                return conflictButton(action)
            }
            try require(try deliveredNames(in: target) == ["Guide.txt"],
                        "Finder wrote an extra item before replacement was confirmed")
            try require(try Data(contentsOf: existingGuide) == originalGuide,
                        "The existing file changed before replacement was confirmed")
            try capture(output, frame)
            try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
                        "ArcForge did not accept the replacement answer")
            _ = try wait("ArcForge did not dismiss the replacement confirmation") {
                conflictButton("Replace") == nil ? true : nil
            }
        }

        // The sandbox should require an explicit folder grant before any
        // destructive confirmation. Later reviews can use the kept grant.
        func resolveFolderGrant(
            _ action: String,
            requirePanel: Bool,
            frame: String,
            existing: Bool = true,
            alreadyGranted: () -> Bool = { false }
        ) throws {
            let showsPanel = try wait("ArcForge did not ask for access or use the existing grant") {
                if conflictButton("Allow") != nil { return true }
                if conflictButton("Replace") != nil || alreadyGranted() { return false }
                return nil as Bool?
            }
            try require(!requirePanel || showsPanel, "ArcForge skipped the first destination folder grant")
            guard showsPanel else { return }
            let button = try wait("The destination grant has no \(action) button") { conflictButton(action) }
            if existing {
                try require(try Data(contentsOf: existingGuide) == originalGuide,
                            "The existing file changed before the access decision")
            } else {
                try require(try deliveredNames(in: target).isEmpty,
                            "The empty destination changed before the access decision")
            }
            try capture(output, frame)
            try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
                        "The folder panel did not accept \(action)")
            _ = try wait("ArcForge did not dismiss the destination folder panel") {
                conflictButton("Allow") == nil ? true : nil
            }
        }

        let numberedGuide = target.appendingPathComponent("Guide 2.txt")
        let archivedGuideBytes = Data("guide bytes\n".utf8)
        func verifyKeptBoth() throws {
            _ = try wait("Finder did not deliver the promised file under its available name") {
                (try? Data(contentsOf: numberedGuide)) == archivedGuideBytes
                    && recordedCopies().isEmpty ? true : nil
            }
            try require(try deliveredNames(in: target) == ["Guide 2.txt", "Guide.txt"],
                        "Finder wrote an unexpected item")
            try require(try Data(contentsOf: existingGuide) == originalGuide, "Finder changed the preexisting file")
            try require(try Data(contentsOf: archive) == source, "The original archive changed")
            _ = finder.activate()
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            try capture(output, "07-finder-kept-both-files")
            print("Finder preserved Guide.txt and delivered the selected entry as Guide 2.txt. The ZIP is unchanged.")
            try FileManager.default.removeItem(at: numberedGuide)
        }

        // Finder assigns an available name. ArcForge reviews conflicts
        // before writing the promised file or replacing the existing one.
        try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
        do {
            try answerConflict("Cancel", frame: "05-finder-conflict-cancel")
            _ = try wait("Cancel left a written item or a recovery copy") {
                (try? deliveredNames(in: target)) == ["Guide.txt"] && recordedCopies().isEmpty ? true : nil
            }
            try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
            try answerConflict("Keep Both", frame: "06-finder-conflict-keep-both")
            if keepBothOnly {
                try resolveFolderGrant("Allow", requirePanel: true, frame: "06-sandbox-allow-keep-both-access")
                try verifyKeptBoth()
                return
            }
            if bundled {
                try resolveFolderGrant("Cancel", requirePanel: true, frame: "06-sandbox-cancel-keep-both-access")
                RunLoop.main.run(until: Date().addingTimeInterval(0.7))
                try require(try deliveredNames(in: target) == ["Guide.txt"], "Canceling access left a numbered copy")
                try require(try Data(contentsOf: existingGuide) == originalGuide, "Canceling access changed the original")
                print("Canceling the Keep Both folder grant left the existing destination untouched.")
            } else {
                try verifyKeptBoth()
            }
        } catch {
            try? capture(output, "07-finder-conflict-failed")
            throw error
        }

        do {
            if bundled {
                try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
                try answerConflict("Review Replacement…", frame: "08-sandbox-review-before-denying")
                try resolveFolderGrant("Cancel", requirePanel: true, frame: "09-sandbox-cancel-folder")
                RunLoop.main.run(until: Date().addingTimeInterval(0.7))
                try require(conflictButton("Replace") == nil, "Canceling access opened a replacement confirmation")
                try require(try deliveredNames(in: target) == ["Guide.txt"], "Canceling access wrote another file")
                try require(try Data(contentsOf: existingGuide) == originalGuide, "Canceling access replaced the original")
                print("Canceling the native folder grant left the existing destination untouched.")
            }
            try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
            try answerConflict("Review Replacement…", frame: "08-finder-review-replacement")
            if bundled {
                try resolveFolderGrant("Allow", requirePanel: true, frame: "10-sandbox-allow-folder")
            }
            try confirmReplacement("Cancel", frame: "09-finder-replace-cancel")
            // Canceling before a write leaves the status bar hidden. Wait
            // for the modal sheet to release the row and for Finder to own
            // the destination again before starting the next drag.
            _ = try wait("The canceled replacement did not settle") {
                guard (attribute(window, "AXSheets") as? [AXUIElement] ?? []).isEmpty,
                      selected(namedRow(window, "Guide.txt")),
                      hit(guide, owner: application.processIdentifier),
                      hit(goal, owner: finder.processIdentifier),
                      recordedCopies().isEmpty,
                      (try? deliveredNames(in: target)) == ["Guide.txt"]
                else { return nil as Bool? }
                return true
            }
            try require(try Data(contentsOf: existingGuide) == originalGuide, "Cancel replaced the existing file")

            try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
            try answerConflict("Review Replacement…", frame: "10-finder-review-replacement")
            if bundled {
                try resolveFolderGrant("Allow", requirePanel: false, frame: "11-sandbox-allow-folder")
            }
            try confirmReplacement("Replace", frame: "11-finder-replace-confirm")
            _ = try wait("The approved replacement did not reach Finder") {
                (try? Data(contentsOf: existingGuide)) == Data("guide bytes\n".utf8)
                    && recordedCopies().isEmpty ? true : nil
            }
            RunLoop.main.run(until: Date().addingTimeInterval(0.7))
            try require(try deliveredNames(in: target) == ["Guide.txt"], "Finder wrote an extra file after Replace")
            try require(try Data(contentsOf: archive) == source, "The original archive changed")
        } catch {
            try? capture(output, "12-finder-replace-failed")
            throw error
        }
        _ = finder.activate()
        RunLoop.main.run(until: Date().addingTimeInterval(0.7))
        try capture(output, "12-finder-replaced-file")
        print("Finder received the confirmed replacement under Guide.txt. The ZIP is unchanged.")

        if bundled {
            try originalGuide.write(to: existingGuide)
            do {
                try drag(cancel: false, selection: ["Guide.txt"], existing: ["Guide.txt"])
                try answerConflict("Keep Both", frame: "13-sandbox-keep-both-with-grant")
                try resolveFolderGrant("Allow", requirePanel: false, frame: "14-sandbox-allow-keep-both") {
                    (try? Data(contentsOf: numberedGuide)) == archivedGuideBytes
                }
                try verifyKeptBoth()

                try FileManager.default.removeItem(at: existingGuide)
                try drag(cancel: false, selection: ["Guide.txt"], existing: [])
                try resolveFolderGrant("Allow", requirePanel: false, frame: "15-sandbox-allow-new-file",
                                       existing: false) {
                    (try? Data(contentsOf: existingGuide)) == archivedGuideBytes
                }
                _ = try wait("The sandboxed drop without a conflict did not write the file") {
                    (try? Data(contentsOf: existingGuide)) == archivedGuideBytes ? true : nil
                }
                try require(try deliveredNames(in: target) == ["Guide.txt"], "The ordinary drop left other files")
                try require(try Data(contentsOf: archive) == source, "The ordinary drop changed the original archive")
                try capture(output, "16-sandbox-new-file")
                print("The approved folder also accepted a drop without a name conflict.")
            } catch {
                try? capture(output, "17-sandbox-granted-drop-failed")
                throw error
            }
        } else {
            let existingUnused = target.appendingPathComponent("Unused.txt")
            let originalUnused = Data("another existing file\n".utf8)
            let archivedGuide = Data("guide bytes\n".utf8)
            let archivedUnused = Data("outside the selection\n".utf8)
            try originalGuide.write(to: existingGuide)
            try originalUnused.write(to: existingUnused)
            _ = application.activate()
            let unused = try point("Unused.txt")
            try post(.leftMouseDown, unused, flags: .maskCommand)
            try post(.leftMouseUp, unused, flags: .maskCommand)
            let selectedNames = ["Guide.txt", "Unused.txt"]

            func answerBatchReplacement(
                _ action: String,
                frame: String,
                existing: [String] = ["Guide.txt", "Unused.txt"],
                beforeAnswer: (String) throws -> Void = { _ in }
            ) throws -> String {
                let question = try wait("A file in the batch did not have its own Review Replacement action") {
                    conflictButton("Review Replacement…")
                }
                try require(AXUIElementPerformAction(question, kAXPressAction as CFString) == .success,
                            "ArcForge did not start a batch file review")
                let (decision, name) = try wait("ArcForge did not name the reviewed batch file") {
                    guard conflictButton("Replace") != nil, let button = conflictButton(action),
                          let name = conflictNames(selectedNames, question: { "Replace “\($0)”?" })
                    else { return nil as (AXUIElement, String)? }
                    return (button, name)
                }
                try require(try deliveredNames(in: target) == existing, "A batch review wrote an unexpected file")
                try capture(output, frame)
                try beforeAnswer(name)
                try require(AXUIElementPerformAction(decision, kAXPressAction as CFString) == .success,
                            "ArcForge did not accept the batch decision")
                _ = try wait("ArcForge did not dismiss the batch file confirmation") {
                    conflictButton("Replace") == nil ? true : nil
                }
                return name
            }

            func expectedBytes(guide: Data, unused: Data) -> Bool {
                (try? Data(contentsOf: existingGuide)) == guide
                    && (try? Data(contentsOf: existingUnused)) == unused
            }

            func oneReplacement(_ replaced: String) -> Bool {
                expectedBytes(
                    guide: replaced == "Guide.txt" ? archivedGuide : originalGuide,
                    unused: replaced == "Unused.txt" ? archivedUnused : originalUnused
                )
            }

            do {
                try drag(cancel: false, selection: selectedNames, existing: selectedNames)
                let first = try answerBatchReplacement("Replace", frame: "13-finder-first-batch-confirmation")
                _ = try wait("Confirming one file did not replace only the file named in the dialog") {
                    oneReplacement(first) ? true : nil
                }
                let stopped = try answerBatchReplacement("Cancel", frame: "14-finder-stop-remaining-conflict")
                RunLoop.main.run(until: Date().addingTimeInterval(0.7))
                try require(first != stopped && oneReplacement(first), "Cancel changed the unapproved file")

                try originalGuide.write(to: existingGuide)
                try originalUnused.write(to: existingUnused)
                try drag(cancel: false, selection: selectedNames, existing: selectedNames)
                let (keep, kept) = try wait("ArcForge did not offer to keep both copies of a named file") {
                    guard let button = conflictButton("Keep Both"),
                          let name = conflictNames(selectedNames, question: { "Keep both items named “\($0)”?" })
                    else { return nil as (AXUIElement, String)? }
                    return (button, name)
                }
                try require(AXUIElementPerformAction(keep, kAXPressAction as CFString) == .success,
                            "ArcForge did not accept Keep Both")
                let numbered = kept.replacingOccurrences(of: ".txt", with: " 2.txt")
                let numberedFile = target.appendingPathComponent(numbered)
                let numberedBytes = kept == "Guide.txt" ? archivedGuide : archivedUnused
                _ = try wait("Keep Both did not write the numbered copy") {
                    (try? Data(contentsOf: numberedFile)) == numberedBytes ? true : nil
                }
                let replaced = try answerBatchReplacement("Replace", frame: "15-finder-mixed-batch",
                                                          existing: (selectedNames + [numbered]).sorted())
                _ = try wait("Keep Both changed the later replacement choice") {
                    replaced != kept && oneReplacement(replaced) ? true : nil
                }
                try FileManager.default.removeItem(at: numberedFile)

                try FileManager.default.removeItem(at: existingGuide)
                try originalUnused.write(to: existingUnused)
                try drag(cancel: false, selection: selectedNames, existing: ["Unused.txt"])
                let reviewed = try answerBatchReplacement("Replace", frame: "16-finder-later-name-review",
                                                          existing: ["Unused.txt"])
                _ = try wait("The initial review was not used for the correct later file") {
                    reviewed == "Unused.txt" && expectedBytes(guide: archivedGuide, unused: archivedUnused) ? true : nil
                }
                try require(try deliveredNames(in: target) == selectedNames, "The batch left a numbered copy")

                try originalGuide.write(to: existingGuide)
                try originalUnused.write(to: existingUnused)
                try drag(cancel: false, selection: selectedNames, existing: selectedNames)
                let changed = Data("changed after review\n".utf8)
                let stale = try answerBatchReplacement("Replace", frame: "17-finder-stale-destination") { name in
                    try changed.write(to: target.appendingPathComponent(name), options: .atomic)
                }
                RunLoop.main.run(until: Date().addingTimeInterval(2))
                let staleNames = try deliveredNames(in: target)
                try require(
                    expectedBytes(guide: stale == "Guide.txt" ? changed : originalGuide,
                                  unused: stale == "Unused.txt" ? changed : originalUnused)
                        && conflictButton("Review Replacement…") == nil
                        && staleNames == selectedNames,
                    "A stale replacement did not stop the remaining promises"
                )
                try require(try Data(contentsOf: archive) == source, "The batch changed the original ZIP")
                print("Finder handled separate batch choices, reviewed later files before writing and stopped on a stale target.")
            } catch {
                try? capture(output, "18-finder-batch-replace-failed")
                throw error
            }
        }
    }
}

private func nodes(_ root: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var found = [root]
    var index = 0
    while index < found.count && found.count < limit {
        let children = attribute(found[index], "AXChildren") as? [AXUIElement] ?? []
        found += children.prefix(limit - found.count)
        index += 1
    }
    return found
}

/// Texts of the static labels in the window, as AccessKit exposes them.
private func texts(_ window: AXUIElement) -> [String] {
    nodes(window).compactMap { node in
        attribute(node, "AXRole") as? String == "AXStaticText" ? attribute(node, "AXValue") as? String : nil
    }
}

/// "Extracting dropped items · N of M" as (N, M).
private func dropProgress(_ text: String) -> (Int, Int)? {
    let prefix = "Extracting dropped items · "
    guard text.hasPrefix(prefix) else { return nil }
    let counts = text.dropFirst(prefix.count).split(separator: " ")
    guard counts.count == 3, counts[1] == "of", let done = Int(counts[0]), let total = Int(counts[2]),
          total > 0, (0...total).contains(done) else { return nil }
    return (done, total)
}

/// Keep the live controls from one walk. A second walk of the whole AX
/// tree can outlast the remaining part on a release build.
private struct DropRow {
    var stop: AXUIElement?
    var label: AXUIElement?

    init(_ window: AXUIElement) {
        for node in nodes(window) {
            let role = attribute(node, "AXRole") as? String
            if role == "AXButton", attribute(node, "AXTitle") as? String == "Stop" { stop = node }
            if role == "AXStaticText", let text = attribute(node, "AXValue") as? String,
               dropProgress(text) != nil { label = node }
            if stop != nil && label != nil { break }
        }
    }

    var progress: (Int, Int)? {
        guard let label, let text = attribute(label, "AXValue") as? String else { return nil }
        return dropProgress(text)
    }
}

private struct Output: Equatable {
    let path: String
    let size: UInt64
    let zeros: Bool
}

/// Every file and folder under `root`, with the size of each file and
/// whether it holds only zero bytes, as the fixture's parts do.
private func inventory(_ root: URL) throws -> [Output] {
    guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isDirectoryKey])
    else { return [] }
    var found = [Output]()
    let zeroBlock = Data(count: 8 << 20)
    for case let url as URL in walk where url.lastPathComponent != ".DS_Store" {
        let relative = String(url.path.dropFirst(root.path.count + 1))
        if (try url.resourceValues(forKeys: [.isDirectoryKey])).isDirectory == true {
            found.append(Output(path: relative + "/", size: 0, zeros: true))
            continue
        }
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var size: UInt64 = 0
        var zeros = true
        while let chunk = try handle.read(upToCount: 8 << 20), !chunk.isEmpty {
            size += UInt64(chunk.count)
            if zeros && chunk != zeroBlock.prefix(chunk.count) { zeros = false }
        }
        found.append(Output(path: relative, size: size, zeros: zeros))
    }
    return found.sorted { $0.path < $1.path }
}

/// Drop a folder of large parts into Finder and press Stop in ArcForge's
/// status row while the promise is still being written. Record what the
/// destination keeps, then check that a second, small drop still works.
@MainActor private func stopWhileWriting(
    window: AXUIElement, application: NSRunningApplication, finder: NSRunningApplication,
    from: CGPoint, small: CGPoint, goal: CGPoint, heldAt: inout CGPoint?,
    target: URL, archive: URL, source: Data, output: URL,
    authorize: () throws -> Void
) throws {
    guard let partBytes = ProcessInfo.processInfo.environment["ARCFORGE_STOP_PART_BYTES"].flatMap(UInt64.init)
    else { throw Failure("Set ARCFORGE_STOP_PART_BYTES to the size of each fixture part") }
    func drag(_ start: CGPoint) throws {
        try post(.leftMouseDown, start)
        try post(.leftMouseUp, start)
        // Past the double-click interval, so the press starts a drag.
        RunLoop.main.run(until: Date().addingTimeInterval(0.8))
        try post(.mouseMoved, start)
        try post(.leftMouseDown, start)
        heldAt = start
        let first = CGPoint(x: start.x + 12, y: start.y)
        try post(.leftMouseDragged, first)
        for step in 1...14 {
            let fraction = CGFloat(step) / 14
            try post(.leftMouseDragged, CGPoint(x: first.x + (goal.x - first.x) * fraction,
                                                y: first.y + (goal.y - first.y) * fraction))
        }
        heldAt = goal
        try post(.leftMouseUp, goal)
        heldAt = nil
    }
    try drag(from)
    try authorize()
    let found: (Int, Int, CGPoint)
    // Each distinct reading of the status row, to tell a drop that ran
    // past the window from one that never showed its progress.
    var seen = [String]()
    var row = DropRow(window)
    do {
        // Stop once a part is complete and the next one is still written.
        // Find the button in the same poll and press it at once: a release
        // build finishes a part in about a second, less than a capture takes.
        found = try wait("ArcForge did not show the drop writing its second part", timeout: 60) {
            if row.progress == nil || row.stop.flatMap(bounds) == nil { row = DropRow(window) }
            guard let stop = row.stop, let frame = bounds(stop),
                  let (done, total) = row.progress else { return nil as (Int, Int, CGPoint)? }
            if seen.last != "\(done) of \(total)" {
                seen.append("\(done) of \(total)")
            }
            guard total == 4, (1..<total).contains(done) else { return nil }
            let press = CGPoint(x: frame.midX, y: frame.midY)
            return hit(press, owner: application.processIdentifier) ? (done, total, press) : nil
        }
    } catch {
        try? capture(output, "01-stop-not-reached")
        let kept = (try? inventory(target))?.map { "\($0.path) \($0.size)" } ?? []
        throw Failure("\(error). Progress seen: \(seen). Texts: \(texts(window)). Destination: \(kept)")
    }
    let (before, total, press) = found
    try post(.leftMouseDown, press)
    try post(.leftMouseUp, press)
    print("Pressed Stop at \(press) while the status row read \(before) of \(total)")
    try capture(output, "01-arcforge-stop-pressed")
    do {
        _ = try wait("The drop did not end after Stop", timeout: 30) {
            let current = DropRow(window)
            return current.label == nil && current.stop == nil ? true : nil
        }
    } catch {
        try? capture(output, "02-stop-did-not-end")
        throw error
    }
    // Let Finder settle the promise before the destination is read.
    var listing = try inventory(target)
    _ = try wait("The destination kept changing after Stop", timeout: 20) {
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        guard let again = try? inventory(target) else { return nil as Bool? }
        defer { listing = again }
        return again.map(\.path) == listing.map(\.path) && again.map(\.size) == listing.map(\.size) ? true : nil
    }
    // The status bar hides a duplicate label when the live region already
    // announces it. AccessKit exposes both kinds of live region as groups.
    let messages = nodes(window).flatMap { node -> [String] in
        let role = attribute(node, "AXSubrole") as? String
        guard role == "AXApplicationAlert" || role == "AXApplicationStatus" else { return [] }
        return ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
    }
    let status = (texts(window) + messages).filter {
        $0 == "Canceled the drop" || $0.contains("output") || $0.contains("Incomplete file:")
    }
    print("Status after Stop: \(status)")
    let finderWindows = windows(AXUIElementCreateApplication(finder.processIdentifier)).compactMap {
        attribute($0, "AXTitle") as? String
    }
    print("Finder windows after Stop: \(finderWindows)")
    try capture(output, "02-arcforge-after-stop")
    let files = listing.filter { !$0.path.hasSuffix("/") }
    print("Part sizes after Stop: \(files.map(\.size)), progress seen: \(seen)")
    try require(status.contains("Canceled the drop"), "ArcForge did not confirm cancellation")
    let parts = Set((1...total).map { "Large Payload/Part \($0).bin" })
    try require(files.allSatisfy { parts.contains($0.path) }, "Unexpected part name after Stop")
    try require(files.filter { $0.size == partBytes }.count < total, "Stop allowed the whole folder through")
    try require(files.filter { $0.size < partBytes }.count <= 1, "More than one part is incomplete")
    if let partial = files.first(where: { $0.size < partBytes }) {
        try require(status.contains(where: { $0.contains("Incomplete file: \(partial.path)") }),
                    "ArcForge did not name the incomplete file \(partial.path)")
    }
    for item in listing {
        print("Kept \(item.path) \(item.size) bytes\(item.path.hasSuffix("/") ? "" : item.size == partBytes ? " (complete)" : " (partial)")")
        try require(item.path == "Large Payload/" || item.path.hasPrefix("Large Payload/"),
                    "Stop left an item outside the dropped folder: \(item.path)")
        try require(item.zeros && item.size <= partBytes, "Stop left unexpected bytes in \(item.path)")
    }
    try require(try Data(contentsOf: archive) == source, "Stop changed the original archive")
    // The workspace stays usable: a second, small drop still arrives.
    if NSWorkspace.shared.frontmostApplication?.processIdentifier != application.processIdentifier {
        _ = application.activate()
    }
    try drag(small)
    let guide = target.appendingPathComponent("Guide.txt")
    _ = try wait("The small drop after Stop did not arrive") {
        (try? Data(contentsOf: guide)) == Data("guide bytes\n".utf8) ? true : nil
    }
    try require(try Data(contentsOf: archive) == source, "The second drop changed the original archive")
    _ = finder.activate()
    RunLoop.main.run(until: Date().addingTimeInterval(0.7))
    try capture(output, "03-finder-after-second-drop")
    let final = try inventory(target)
    try require(final.filter { $0.path != "Guide.txt" } == listing,
                "The stopped folder changed during the next drop")
    try require(try Data(contentsOf: guide) == Data("guide bytes\n".utf8),
                "The second drop did not keep the expected file")
    let report: [String: Any] = [
        "part_bytes": partBytes, "parts": total, "parts_finished_before_stop": before,
        "status_after_stop": status, "finder_windows": finderWindows,
        "after_second_drop": final.map(\.path),
        "kept": listing.map { ["path": $0.path, "size": $0.size, "complete": $0.size == partBytes] as [String: Any] },
    ]
    try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        .write(to: output.appendingPathComponent("stop-result.json"))
    print("Stop ended the write, the ZIP is unchanged, and a second drop delivered Guide.txt.")
}
