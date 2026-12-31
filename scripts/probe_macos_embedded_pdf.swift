// Verify embedded document previews and the viewer setting on a disposable macOS desktop.
import AppKit
import ApplicationServices
import Darwin
import Foundation

struct ReplayFailure: LocalizedError {
    var errorDescription: String?
    init(_ reason: String) { errorDescription = reason }
}

func attr(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success else { return nil }
    return result
}

func elements(_ root: AXUIElement, named name: String, role: String? = nil, depth: Int = 0) -> [AXUIElement] {
    guard depth < 30 else { return [] }
    let labels = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
        .compactMap { attr(root, $0) as? String }
    var matches: [AXUIElement] = []
    let matchesName = labels.contains { $0 == name || (role == kAXRowRole && $0.hasPrefix(name + ", ")) }
    if matchesName && (role == nil || attr(root, kAXRoleAttribute) as? String == role) {
        matches.append(root)
    }
    for item in attr(root, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        matches.append(contentsOf: elements(item, named: name, role: role, depth: depth + 1))
    }
    return matches
}

func focused(_ app: AXUIElement) -> AXUIElement? {
    guard let value = attr(app, kAXFocusedWindowAttribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return unsafeBitCast(value, to: AXUIElement.self)
}

func title(_ element: AXUIElement) -> String? { attr(element, kAXTitleAttribute) as? String }

func size(_ element: AXUIElement) -> CGSize? {
    guard let value = attr(element, kAXSizeAttribute), CFGetTypeID(value) == AXValueGetTypeID()
    else { return nil }
    var dimensions = CGSize.zero
    guard AXValueGetValue(unsafeBitCast(value, to: AXValue.self), .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return dimensions
}

func center(_ element: AXUIElement) -> CGPoint? {
    guard let pos = attr(element, kAXPositionAttribute), CFGetTypeID(pos) == AXValueGetTypeID(),
          let dimensions = size(element)
    else { return nil }
    var point = CGPoint.zero
    guard AXValueGetValue(unsafeBitCast(pos, to: AXValue.self), .cgPoint, &point) else { return nil }
    return CGPoint(x: point.x + dimensions.width / 2, y: point.y + dimensions.height / 2)
}

func wait<T>(_ label: String, seconds: TimeInterval = 30, _ probe: () -> T?) throws -> T {
    let end = Date().addingTimeInterval(seconds)
    repeat {
        if let value = probe() { return value }
        RunLoop.current.run(until: Date().addingTimeInterval(0.15))
    } while Date() < end
    throw ReplayFailure("timed out waiting for \(label)")
}

func click(_ point: CGPoint, interval: TimeInterval = 0.04) {
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
        if type != .mouseMoved { event?.setIntegerValueField(.mouseEventClickState, value: 1) }
        event?.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: interval)
    }
}

func key(_ code: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
    }
}

func capture(_ window: Int, to path: URL) -> NSBitmapImageRep? {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-o", "-l", String(window), path.path]
    command.standardOutput = FileHandle.nullDevice
    command.standardError = FileHandle.nullDevice
    do {
        try command.run()
        command.waitUntilExit()
    } catch { return nil }
    guard command.terminationStatus == 0, let data = try? Data(contentsOf: path) else { return nil }
    return NSBitmapImageRep(data: data)
}

func showsRedPage(_ image: NSBitmapImageRep) -> Bool {
    // Sample the central page area, excluding the thumbnail column and title bar.
    var red = 0
    var samples = 0
    for y in stride(from: image.pixelsHigh / 4, to: image.pixelsHigh * 3 / 4, by: 16) {
        for x in stride(from: image.pixelsWide / 4, to: image.pixelsWide * 3 / 4, by: 16) {
            samples += 1
            guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
            if color.redComponent > 0.70 && color.greenComponent < 0.25 && color.blueComponent < 0.25 {
                red += 1
            }
        }
    }
    return samples > 0 && red * 3 > samples
}

func visibleWindows() -> [[String: Any]] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    return CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
}

func visible(_ id: Int) -> Bool {
    visibleWindows().contains { ($0[kCGWindowNumber as String] as? NSNumber)?.intValue == id }
}

func windowID(pid: Int32, title: String) -> Int? {
    visibleWindows().first {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && $0[kCGWindowName as String] as? String == title
    }.flatMap { ($0[kCGWindowNumber as String] as? NSNumber)?.intValue }
}

func showsFormattedNote(_ image: NSBitmapImageRep) -> Bool {
    // The rich text fixture paints a large red heading. The source and Hex
    // representations contain its bytes but have no red heading.
    var red = 0
    for y in stride(from: 40, to: image.pixelsHigh, by: 3) {
        for x in stride(from: 8, to: image.pixelsWide, by: 3) {
            guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else { continue }
            if color.redComponent > 0.42 && color.redComponent > color.greenComponent * 1.65
                && color.redComponent > color.blueComponent * 1.4 {
                red += 1
            }
        }
    }
    return red > 100
}

func files(in root: URL, named filename: String) -> [URL] {
    let names = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
    var results: [URL] = []
    while let path = names?.nextObject() as? URL {
        if path.lastPathComponent == filename { results.append(path) }
    }
    return results
}


func quickLookServices() throws -> Set<Int32> {
    let command = Process()
    let output = Pipe()
    command.executableURL = URL(fileURLWithPath: "/usr/bin/pgrep")
    command.arguments = ["-x", "QuickLookUIService"]
    command.standardOutput = output
    try command.run()
    command.waitUntilExit()
    let list = String(data: output.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8) ?? ""
    return Set(list.split(separator: "\n").compactMap { Int32($0) })
}

func replay() throws {
    guard ProcessInfo.processInfo.environment["ARCFORGE_VM_REPLAY"] == "1",
          AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess()
    else { throw ReplayFailure("requires the disposable VM and its input and capture grants") }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    let output = root.appendingPathComponent("out")
    let scratch = root.appendingPathComponent("scratch")
    for folder in [output, scratch] {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
    }
    let display = CGMainDisplayID()
    guard let mode = CGDisplayCopyDisplayMode(display) else { throw ReplayFailure("no display mode") }
    print("Display: \(mode.width) × \(mode.height) pt, \(mode.pixelWidth) × \(mode.pixelHeight) px")
    let arguments = CommandLine.arguments.dropFirst()
    let large = arguments.contains("--large-change") || arguments.contains("--large") || arguments.contains("--large-stop")
        || arguments.contains("--large-stall")
    let richText = arguments.contains("--rtf")
    let changeViewerSetting = arguments.contains("--viewer-setting")
    let expectBuiltIn = arguments.contains("--built-in")
    guard arguments.count <= 1 else { throw ReplayFailure("choose one replay mode") }
    let replaceSource = arguments.contains("--large-change")
    let fixture = root.appendingPathComponent(richText ? "Note.zip" : "Pages.zip")
    let archive = replaceSource ? output.appendingPathComponent("Pages.zip") : fixture
    if replaceSource { try FileManager.default.copyItem(at: fixture, to: archive) }
    let member = richText ? "Note.rtf" : "Pages.pdf"
    let scratchName = richText ? "Preview.rtf" : "Preview.pdf"
    let representation = richText ? "Formatted" : "PDF"
    let renderedFrame = richText ? "01-formatted-note.png" : "01-system-pdf.png"
    let returnFrame = richText ? "03-return-to-note.png" : "03-return-to-pdf.png"
    let showsDocument = richText ? showsFormattedNote : showsRedPage
    let original = try Data(contentsOf: root.appendingPathComponent(member))
    let sourceArchive = try Data(contentsOf: archive)
    let log = output.appendingPathComponent("app.log")
    _ = FileManager.default.createFile(atPath: log.path, contents: nil)
    let stream = try FileHandle(forWritingTo: log)
    let app = Process()
    let application = ProcessInfo.processInfo.environment["ARCFORGE_REPLAY_APPLICATION"]
    app.executableURL = application.map { URL(fileURLWithPath: $0) } ?? root.appendingPathComponent("arcforge")
    app.arguments = [archive.path]
    app.environment = ProcessInfo.processInfo.environment.merging(["TMPDIR": scratch.path + "/"]) { _, new in new }
    app.environment?["ARCFORGE_TRACE_PREVIEW_FRAMES"] = "1"
    app.standardOutput = stream
    app.standardError = stream
    let otherServices = try quickLookServices()
    try app.run()
    defer {
        if app.isRunning { app.terminate(); app.waitUntilExit() }
        try? stream.close()
    }
    let pid = app.processIdentifier
    let desktop = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(desktop, 2)
    _ = NSRunningApplication(processIdentifier: pid)?.activate(options: [.activateAllWindows])
    func openPreview() throws -> Int {
        let (row, archiveWindowID) = try wait("archive row", seconds: 40) { () -> (CGPoint, Int)? in
            guard let window = focused(desktop), let name = title(window),
                  let id = windowID(pid: pid, title: name),
                  let row = elements(window, named: member, role: kAXRowRole).first,
                  let point = elements(row, named: member, role: kAXStaticTextRole).compactMap(center).first ?? center(row)
            else { return nil }
            return (point, id)
        }
        click(row)
        let _: Bool = try wait("selection in the archive list") {
            guard let window = focused(desktop),
                  let selected = elements(window, named: member, role: kAXRowRole).first,
                  (attr(selected, kAXSelectedAttribute) as? NSNumber)?.boolValue == true else { return nil }
            return true
        }
        key(49)
        return archiveWindowID
    }
    func closePreview(_ id: Int, archiveWindowID: Int) throws {
        key(53)
        let _: Bool = try wait("preview close, cleanup, and focus returned to the archive") {
            guard !visible(id), files(in: scratch, named: scratchName).isEmpty,
                  let owner = focused(desktop), let name = title(owner),
                  windowID(pid: pid, title: name) == archiveWindowID else { return nil }
            return true
        }
    }
    func checkBuiltInPDF(archiveWindowID: Int) throws {
        let id: Int
        do {
            id = try wait("built-in PDF in the ArcForge preview window") { () -> Int? in
                guard let window = focused(desktop), let name = title(window), name.contains(member),
                      let id = windowID(pid: pid, title: name), id != archiveWindowID,
                      !elements(window, named: "PDF").isEmpty, !elements(window, named: "Hex").isEmpty,
                      elements(window, named: "Use Built-In Viewer").isEmpty,
                      files(in: scratch, named: scratchName).isEmpty,
                      let bitmap = capture(id, to: output.appendingPathComponent("06-built-in-pdf.png")),
                      showsRedPage(bitmap) else { return nil }
                return id
            }
        } catch {
            for name in visibleWindows().compactMap({ window -> String? in
                guard (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid else { return nil }
                return window[kCGWindowName as String] as? String
            }) {
                if let id = windowID(pid: pid, title: name) {
                    _ = capture(id, to: output.appendingPathComponent("failed-window-\(id).png"))
                }
            }
            let current = focused(desktop)
            print("Built-in preview failure, focused window: \(current.flatMap(title) ?? "none")")
            print("System fallback control present: \(current.map { !elements($0, named: "Use Built-In Viewer").isEmpty } ?? false)")
            print("Private preview file count: \(files(in: scratch, named: scratchName).count)")
            throw error
        }
        try closePreview(id, archiveWindowID: archiveWindowID)
    }

    let archiveWindowID = try openPreview()
    if expectBuiltIn {
        try checkBuiltInPDF(archiveWindowID: archiveWindowID)
        guard try Data(contentsOf: archive) == sourceArchive else { throw ReplayFailure("the source archive changed") }
        print("The next launch used the saved built-in viewer setting.")
        return
    }
    func allViewerEvents() -> [String] {
        let trace = (try? String(contentsOf: log, encoding: .utf8)) ?? ""
        return trace.components(separatedBy: .newlines).compactMap { line in
            let prefix = "ArcForge embedded Quick Look "
            return line.hasPrefix(prefix) ? String(line.dropFirst(prefix.count)) : nil
        }
    }
    // ArcForge replaces a view that never loads. That pair of events is not
    // one of the steps of this replay. Count it, report it and limit it below.
    func viewerEvents() -> [String] {
        var events = allViewerEvents()
        while let index = events.firstIndex(of: "replaced") {
            events.remove(at: index)
            for expected in ["detached", "attached"] where index < events.count && events[index] == expected {
                events.remove(at: index)
            }
        }
        return events
    }
    func replacements() -> Int { allViewerEvents().filter { $0 == "replaced" }.count }
    defer {
        if replacements() > 0 { print("ArcForge replaced a stalled Quick Look view \(replacements()) times.") }
    }
    func checkSecondPage(advance: Bool) throws {
        guard original.count >= 8192 else { throw ReplayFailure("missing the second 4 KiB page") }
        func button(_ name: String) throws -> CGPoint {
            try wait(name) {
                focused(desktop).flatMap { elements($0, named: name).compactMap(center).first }
            }
        }
        if advance {
            click(try button("Next"))
            let _: Bool = try wait("the second byte page") {
                guard let owner = focused(desktop),
                      elements(owner, named: "Previous").contains(where: {
                          (attr($0, kAXEnabledAttribute) as? NSNumber)?.boolValue == true
                      }) else { return nil }
                return true
            }
        }
        let board = NSPasteboard.general
        let initial = board.changeCount
        click(try button("Copy Page"))
        let copied = try wait("copied byte page") { board.changeCount != initial ? board.string(forType: .string) : nil }
        let rows = copied.split(separator: "\n")
        guard rows.count == 256 else { throw ReplayFailure("expected a full 4 KiB page") }
        for (index, row) in rows.enumerated() {
            let offset = 4096 + index * 16
            let bytes = original[offset..<(offset + 16)].map { String(format: "%02x", $0) }.joined(separator: " ")
            guard row.hasPrefix(String(format: "%08x  ", offset) + bytes + "  ") else {
                throw ReplayFailure("the byte page did not preserve the offset or original contents")
            }
        }
    }
    var byteWindowID: Int?
    if large {
        let (pagedID, hex) = try wait("paged preview with Hex") { () -> (Int, CGPoint)? in
            guard let window = focused(desktop), let name = title(window), name.contains(member),
                  let id = windowID(pid: pid, title: name), id != archiveWindowID,
                  let point = elements(window, named: "Hex").compactMap(center).first,
                  !elements(window, named: "Open in Quick Look", role: kAXButtonRole).isEmpty else { return nil }
            return (id, point)
        }
        byteWindowID = pagedID
        click(hex)
        try checkSecondPage(advance: true)
        func onBytePage() throws -> CGPoint {
            try wait("enabled Open in Quick Look in the same paged preview") { () -> CGPoint? in
                guard let window = focused(desktop), let name = title(window),
                      windowID(pid: pid, title: name) == pagedID,
                      elements(window, named: "Stop").isEmpty,
                      files(in: scratch, named: scratchName).isEmpty, viewerEvents().isEmpty else { return nil }
                return elements(window, named: "Open in Quick Look", role: kAXButtonRole)
                    .filter { (attr($0, kAXEnabledAttribute) as? NSNumber)?.boolValue == true }
                    .compactMap(center).first
            }
        }
        _ = try onBytePage()
        guard let bytes = capture(pagedID, to: output.appendingPathComponent("00-before-load.png")),
              !showsDocument(bytes) else { throw ReplayFailure("expected the second Hex page before preparation") }
        print("C24 copied page two before any preview item or private PDF")
        // A fast release build can finish before the first AX read. Keep
        // this timing-sensitive check explicit and fail if either click
        // misses the preparation state. Never delay the application's I/O.
        if arguments.contains("--large-stop") {
            for target in ["Stop", "Hex"] {
                var stop: CGPoint?
                var hexTab: CGPoint?
                func findControls(_ item: AXUIElement, depth: Int = 0) {
                    guard depth < 30, stop == nil || (target == "Hex" && hexTab == nil) else { return }
                    for key in [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute] {
                        switch attr(item, key) as? String {
                        case "Stop": stop = center(item)
                        case "Hex": hexTab = center(item)
                        default: continue
                        }
                        return
                    }
                    for child in attr(item, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
                        findControls(child, depth: depth + 1)
                    }
                }
                let load = try onBytePage()
                click(load, interval: 0.01)
                let started = Date()
                var observed: CGPoint?
                while Date().timeIntervalSince(started) < 5 && viewerEvents().isEmpty {
                    if let window = focused(desktop), let name = title(window),
                       windowID(pid: pid, title: name) == pagedID {
                        stop = nil
                        hexTab = nil
                        findControls(window)
                        if let stop, let point = (target == "Stop" ? stop : hexTab) {
                            observed = point
                            break
                        }
                    }
                    RunLoop.current.run(until: Date().addingTimeInterval(0.01))
                }
                guard let control = observed else {
                    _ = capture(pagedID, to: output.appendingPathComponent("failed-\(target).png"))
                    throw ReplayFailure("Could not observe \(target) during preparation")
                }
                click(control, interval: 0.01)
                guard viewerEvents().isEmpty else {
                    throw ReplayFailure("Quick Look attached before the \(target) cancellation completed")
                }
                _ = try onBytePage()
                try checkSecondPage(advance: false)
                guard let page = capture(pagedID, to: output.appendingPathComponent("00-after-\(target).png")),
                      !showsDocument(page) else { throw ReplayFailure("missing Hex after \(target)") }
                print("C25 \(target) kept every byte and offset without attaching Quick Look")
            }
        }
        click(try onBytePage())
    }
    let id = try wait("detached preview with the system control") { () -> Int? in
        let control = large || richText ? representation : "Use Built-In Viewer"
        guard let window = focused(desktop), let name = title(window), name.contains(member),
              !elements(window, named: control).isEmpty
        else { return nil }
        return windowID(pid: pid, title: name)
    }
    if let byteWindowID, id != byteWindowID { throw ReplayFailure("preparation replaced the preview window") }
    let path: URL
    do {
        // Avoid rereading a growing 120 MiB spool on each poll. The system
        // viewer must receive a complete read-only file matching every byte.
        path = try wait("private copy of the complete verified document") {
            files(in: scratch, named: scratchName).first { candidate in
                guard let attributes = try? FileManager.default.attributesOfItem(atPath: candidate.path),
                      (attributes[.size] as? NSNumber)?.intValue == original.count,
                      (attributes[.posixPermissions] as? NSNumber)?.intValue == 0o400
                else { return false }
                return (try? Data(contentsOf: candidate)) == original
            }
        }
    } catch {
        _ = capture(id, to: output.appendingPathComponent("failed-private-document.png"))
        let candidates = files(in: scratch, named: scratchName)
        print("Expected \(original.count) document bytes. Found \(candidates.count) private copies.")
        for candidate in candidates {
            let attributes = try? FileManager.default.attributesOfItem(atPath: candidate.path)
            print("Bytes \((attributes?[.size] as? NSNumber)?.intValue ?? -1), mode \((attributes?[.posixPermissions] as? NSNumber)?.intValue ?? -1)")
        }
        throw error
    }
    let permissions = try FileManager.default.attributesOfItem(atPath: path.path)[.posixPermissions] as? NSNumber
    guard permissions?.intValue == 0o400 else { throw ReplayFailure("document copy is writable") }
    // A cold paged preview can still show the system spinner after the
    // private copy is verified. Measure through the first painted page.
    let startRendering = Date()
    func checkPage(_ frame: String) throws {
        let _: Bool = try wait("document rendered inside the ArcForge preview", seconds: richText ? 30 : 60) {
            guard let bitmap = capture(id, to: output.appendingPathComponent(frame)),
                  showsDocument(bitmap) else { return nil }
            return true
        }
    }
    var stalled = false
    var reloadFailure: Error?
    do {
        try checkPage(renderedFrame)
        print("First rendered page after verifying the copy in \(Date().timeIntervalSince(startRendering)) s")
    } catch {
        // Report only the view lifetime. Keep the application log private.
        print("Quick Look events before the first page timed out: \(viewerEvents())")
        guard large else { throw error }
        stalled = true
        print("The initial page did not render in time. Checking manual recovery separately.")
    }
    if large {
        let attributes = try FileManager.default.attributesOfItem(atPath: path.path)
        guard let number = attributes[.systemFileNumber] as? NSNumber else { throw ReplayFailure("no PDF identity") }
        let reload = try wait("enabled Reload Quick Look in the PDF tab") { () -> AXUIElement? in
            guard let window = focused(desktop), let name = title(window), windowID(pid: pid, title: name) == id
            else { return nil }
            return elements(window, named: "Reload Quick Look", role: kAXButtonRole)
                .first { (attr($0, kAXEnabledAttribute) as? NSNumber)?.boolValue == true }
        }
        guard viewerEvents() == ["attached"] else { throw ReplayFailure("unexpected initial viewer lifetime") }
        // Suspend the system service, so that the new view keeps its spinner
        // as it does when the service loses the request to open the file.
        var service: Int32?
        if arguments.contains("--large-stall") {
            // macOS runs one service for each application with a preview.
            let started = try quickLookServices().subtracting(otherServices)
            guard started.count == 1 else { throw ReplayFailure("expected one Quick Look service, found \(started.count)") }
            service = started.first
        }
        if let service { guard kill(service, SIGSTOP) == 0 else { throw ReplayFailure("could not suspend Quick Look") } }
        defer { if let service { kill(service, SIGCONT) } }
        guard AXUIElementPerformAction(reload, kAXPressAction as CFString) == .success
        else { throw ReplayFailure("could not reload the embedded preview") }
        let _: Bool = try wait("replacement Quick Look view") {
            viewerEvents() == ["attached", "detached", "attached"] ? true : nil
        }
        if let service {
            // The first view gets 5 seconds and the second 15. The third
            // stays, so that a slow document is not started over forever.
            var waits: [TimeInterval] = []
            for (count, limit) in [(1, 15.0), (2, 35.0)] {
                let stalledAt = Date()
                let _: Bool = try wait("ArcForge to replace the stalled view on its own (\(count))", seconds: limit) {
                    replacements() == count && allViewerEvents().suffix(3) == ["replaced", "detached", "attached"]
                        ? true : nil
                }
                waits.append(Date().timeIntervalSince(stalledAt))
            }
            print("ArcForge replaced the stalled view after \(waits[0]) s and again after \(waits[1]) s")
            guard waits[1] >= 12 else { throw ReplayFailure("the second view did not get more time than the first") }
            RunLoop.current.run(until: Date().addingTimeInterval(20))
            guard replacements() == 2 else { throw ReplayFailure("ArcForge kept replacing the stalled view") }
            guard kill(service, SIGCONT) == 0 else { throw ReplayFailure("could not resume Quick Look") }
        }
        let reloadStart = Date()
        do {
            try checkPage("05-reloaded-pdf.png")
            print("Reloaded page rendered in \(Date().timeIntervalSince(reloadStart)) s")
        } catch {
            print("Quick Look events before the reloaded page timed out: \(viewerEvents())")
            // Still exercise the user's way back to verified bytes. A
            // working Hex tab cannot turn a renderer timeout into a pass.
            reloadFailure = error
        }
        let current = try FileManager.default.attributesOfItem(atPath: path.path)
        guard files(in: scratch, named: scratchName) == [path],
              (current[.systemFileNumber] as? NSNumber) == number,
              (current[.posixPermissions] as? NSNumber)?.intValue == 0o400,
              try Data(contentsOf: path) == original else { throw ReplayFailure("reload replaced the PDF") }
        print("Reload Quick Look kept the same verified file.")
    }
    for pass in 1...3 {
        let hex = try wait("Hex representation") {
            focused(desktop).flatMap { elements($0, named: "Hex").compactMap(center).first }
        }
        click(hex)
        // Wait for the outgoing native document to finish fading out.
        RunLoop.current.run(until: Date().addingTimeInterval(0.45))
        if large { try checkSecondPage(advance: false) }
        let _: Bool = try wait("Hex in the same window on pass \(pass)") {
            guard let owner = focused(desktop), let name = title(owner), windowID(pid: pid, title: name) == id,
                  elements(owner, named: "Use Built-In Viewer").isEmpty,
                  !large || !elements(owner, named: "Open in Quick Look", role: kAXButtonRole).isEmpty,
                  let bitmap = capture(id, to: output.appendingPathComponent("02-hex.png")),
                  !showsDocument(bitmap) else { return nil }
            return true
        }
        guard try Data(contentsOf: path) == original else { throw ReplayFailure("the verified copy changed") }
        if let reloadFailure {
            try closePreview(id, archiveWindowID: archiveWindowID)
            guard viewerEvents() == ["attached", "detached", "attached", "detached"],
                  try Data(contentsOf: archive) == sourceArchive else {
                throw ReplayFailure("closing after a stalled reload left a viewer or changed the source")
            }
            print("After failed reload, verified Hex page two, the original ZIP, cleanup and archive focus.")
            throw reloadFailure
        }
        if replaceSource && pass == 3 {
            guard !stalled, viewerEvents() == ["attached", "detached", "attached"],
                  try Data(contentsOf: archive) == sourceArchive else {
                throw ReplayFailure("expected the original ZIP and a live, prepared PDF")
            }
            let alternate = root.deletingLastPathComponent().appendingPathComponent("rtf/Note.zip")
            let replacement = try Data(contentsOf: alternate)
            guard replacement != sourceArchive else { throw ReplayFailure("missing the RTF archive") }
            let next = try wait("Next in the byte viewer") {
                focused(desktop).flatMap { elements($0, named: "Next", role: kAXButtonRole)
                    .first { (attr($0, kAXEnabledAttribute) as? NSNumber)?.boolValue == true }.flatMap(center) }
            }
            try replacement.write(to: archive, options: .atomic)
            click(next)
            do {
                let _: Bool = try wait("source change to dismiss the preview and remove its copy", seconds: 15) {
                    guard !visible(id), visible(archiveWindowID), files(in: scratch, named: scratchName).isEmpty,
                          viewerEvents() == ["attached", "detached", "attached", "detached"] else { return nil }
                    return true
                }
            } catch {
                print("After change, preview visible \(visible(id)), original window visible \(visible(archiveWindowID)), private copies \(files(in: scratch, named: scratchName).count), viewer events \(viewerEvents())")
                _ = capture(id, to: output.appendingPathComponent("changed-preview.png"))
                _ = capture(archiveWindowID, to: output.appendingPathComponent("changed-archive.png"))
                throw error
            }
            let prompt = "Reopen the archive to preview this file."
            let reopen = try wait("Reopen in the original document") { () -> CGPoint? in
                guard let owner = focused(desktop), let name = title(owner),
                      windowID(pid: pid, title: name) == archiveWindowID,
                      !elements(owner, named: prompt).isEmpty,
                      !elements(owner, named: member, role: kAXRowRole).isEmpty,
                      elements(owner, named: "Note.rtf", role: kAXRowRole).isEmpty
                else { return nil }
                return elements(owner, named: "Reopen", role: kAXButtonRole)
                    .first { (attr($0, kAXEnabledAttribute) as? NSNumber)?.boolValue == true }.flatMap(center)
            }
            guard capture(archiveWindowID, to: output.appendingPathComponent("08-changed-archive.png")) != nil
            else { throw ReplayFailure("could not capture the changed source") }
            click(reopen)
            let _: Bool = try wait("the replacement entry in the same archive window") {
                guard let owner = focused(desktop), let name = title(owner),
                      windowID(pid: pid, title: name) == archiveWindowID,
                      elements(owner, named: prompt).isEmpty, elements(owner, named: "Reopen").isEmpty,
                      elements(owner, named: member, role: kAXRowRole).isEmpty,
                      elements(owner, named: "Note.rtf", role: kAXRowRole).count == 1
                else { return nil }
                return true
            }
            guard !visible(id), files(in: scratch, named: scratchName).isEmpty,
                  viewerEvents() == ["attached", "detached", "attached", "detached"],
                  try Data(contentsOf: archive) == replacement, try Data(contentsOf: alternate) == replacement,
                  try Data(contentsOf: fixture) == sourceArchive,
                  capture(archiveWindowID, to: output.appendingPathComponent("09-reopened-archive.png")) != nil
            else { throw ReplayFailure("reopening changed a ZIP or retained the old PDF") }
            print("C26 retired the prepared PDF on the next read. Reopen showed Note.rtf in the original window.")
            return
        }
        let documentControl = try wait("\(representation) representation") {
            focused(desktop).flatMap { elements($0, named: representation).compactMap(center).first }
        }
        click(documentControl)
        let _: Bool = try wait("return to \(representation) in the same window on pass \(pass)") {
            guard let bitmap = capture(id, to: output.appendingPathComponent(returnFrame)),
                  showsDocument(bitmap) else { return nil }
            return true
        }
    }

    guard let preview = focused(desktop), let normalSize = size(preview) else {
        throw ReplayFailure("could not measure the detached preview window")
    }
    var compactSize = CGSize(width: normalSize.width - 128, height: normalSize.height - 96)
    guard let value = AXValueCreate(.cgSize, &compactSize),
          AXUIElementSetAttributeValue(preview, kAXSizeAttribute as CFString, value) == .success else {
        throw ReplayFailure("could not resize the detached preview window")
    }
    let resized = try wait("embedded \(representation) and shared controls after resize") { () -> CGSize? in
        guard let window = focused(desktop), let name = title(window), windowID(pid: pid, title: name) == id,
              let actualSize = size(window), actualSize.width <= normalSize.width - 80,
              actualSize.height <= normalSize.height - 48,
              !elements(window, named: representation).compactMap(center).isEmpty,
              !elements(window, named: "Hex").compactMap(center).isEmpty,
              let bitmap = capture(id, to: output.appendingPathComponent("04-after-resize.png")),
              showsDocument(bitmap) else { return nil }
        return actualSize
    }
    print("Resized the same preview from \(normalSize) to \(resized) points.")
    if changeViewerSetting {
        let fallback = try wait("Use Built-In Viewer in the active preview") {
            focused(desktop).flatMap { elements($0, named: "Use Built-In Viewer").compactMap(center).first }
        }
        click(fallback)
        let _: Bool = try wait("built-in PDF in the same window and release of the private copy") {
            guard let window = focused(desktop), let name = title(window), windowID(pid: pid, title: name) == id,
                  elements(window, named: "Use Built-In Viewer").isEmpty,
                  !elements(window, named: "PDF").isEmpty, !elements(window, named: "Hex").isEmpty,
                  files(in: scratch, named: scratchName).isEmpty,
                  let bitmap = capture(id, to: output.appendingPathComponent("07-manual-built-in.png")),
                  showsRedPage(bitmap) else { return nil }
            return true
        }
        print("Use Built-In Viewer kept the preview window and released the system copy.")
    }
    try closePreview(id, archiveWindowID: archiveWindowID)
    if large && viewerEvents() != ["attached", "detached", "attached", "detached"] {
        throw ReplayFailure("Hex replaced the viewer or closing left it attached")
    }
    // Quick Look loses a document now and then. More than two in one run
    // means that ArcForge also replaces views that work.
    let forced = arguments.contains("--large-stall") ? 2 : 0
    guard replacements() - forced <= 2 else {
        throw ReplayFailure("ArcForge replaced \(replacements()) views in one run")
    }
    guard try Data(contentsOf: archive) == sourceArchive else { throw ReplayFailure("the source archive changed") }
    print("Verified read-only original \(member) bytes, embedded rendering, Hex round trip, resize, cleanup, and restored archive focus.")
    if stalled { throw ReplayFailure("manual reload succeeded but the initial PDF timed out") }

    if changeViewerSetting {
        let viewerLabel = "Use system viewer for previews"
        func viewerSwitch(in window: AXUIElement) -> AXUIElement? {
            elements(window, named: viewerLabel).first { (attr($0, kAXValueAttribute) as? NSNumber) != nil }
        }
        key(43, flags: .maskCommand)
        let toggle = try wait("the enabled native system viewer switch") { () -> AXUIElement? in
            guard let window = focused(desktop), let control = viewerSwitch(in: window),
                  (attr(control, kAXValueAttribute) as? NSNumber)?.intValue == 1 else { return nil }
            return control
        }
        guard let point = center(toggle) else { throw ReplayFailure("the viewer switch was not visible") }
        click(point)
        let settingsWindowID = try wait("the disabled native system viewer switch") { () -> Int? in
            guard let window = focused(desktop), let name = title(window),
                  let id = windowID(pid: pid, title: name), let control = viewerSwitch(in: window),
                  (attr(control, kAXValueAttribute) as? NSNumber)?.intValue == 0 else { return nil }
            return id
        }
        // Let the switch finish its AppKit animation before saving the frame.
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        guard capture(settingsWindowID, to: output.appendingPathComponent("05-viewer-setting.png")) != nil else {
            throw ReplayFailure("could not capture the viewer setting")
        }
        key(13, flags: .maskCommand)
        let _: Bool = try wait("Settings closed and returned to the selected archive entry") {
            guard let owner = focused(desktop), let name = title(owner),
                  windowID(pid: pid, title: name) == archiveWindowID,
                  let selected = elements(owner, named: member, role: kAXRowRole).first,
                  (attr(selected, kAXSelectedAttribute) as? NSNumber)?.boolValue == true else { return nil }
            return true
        }
        key(16, flags: .maskCommand) // File > Quick Look.
        try checkBuiltInPDF(archiveWindowID: archiveWindowID)
        guard try Data(contentsOf: archive) == sourceArchive else { throw ReplayFailure("the source archive changed") }
        print("Disabling the native switch changed the next preview in the same process.")
        key(12, flags: .maskCommand)
        let _: Bool = try wait("ArcForge quit after saving the setting") { app.isRunning ? nil : true }
        guard app.terminationStatus == 0 else { throw ReplayFailure("ArcForge did not exit cleanly") }
    }
}

do {
    try replay()
} catch {
    fputs("\(error.localizedDescription)\n", stderr)
    exit(1)
}
